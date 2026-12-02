use crate::{
    detector::{self, Config},
    storage::{Context, audit, error, now, put},
};
use biliguard_contract::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub(crate) fn stored(db: &Connection, id: i64) -> Result<DetectionSample> {
    db.query_row("SELECT c.body,u.name,p.signature,c.mid,v.bvid,c.posted,c.root<>0,d.level,d.verify,d.vip,v.mid=c.mid
        FROM comments c JOIN users u USING(mid) JOIN videos v USING(aid) LEFT JOIN user_profiles p USING(mid)
        LEFT JOIN detection_profiles d USING(mid) WHERE rpid=?1",[id],|r|Ok(DetectionSample{
            text:r.get(0)?,nickname:r.get(1)?,signature:r.get(2)?,mid:r.get(3)?,comment_id:Some(id),video:r.get(4)?,posted:r.get(5)?,
            history:Vec::new(),level:r.get(7)?,verify:r.get(8)?,vip:r.get(9)?,avatar_blue:None,is_reply:r.get(6)?,is_up:r.get(10)?
        })).optional().storage()?.ok_or_else(||error(ErrorKind::NotFound,"评论不存在"))
}
fn page_callouts(db: &Connection, aid: i64) -> Result<BTreeMap<Mid, i32>> {
    let mut st = db
        .prepare(
            "WITH targets AS (
     SELECT c.mid author,CASE WHEN x.target_name='' THEN root.mid ELSE (
     SELECT named.mid FROM users u JOIN comments named ON named.mid=u.mid AND named.aid=x.aid
     WHERE u.name=x.target_name ORDER BY named.rpid DESC LIMIT 1) END AS target
     FROM cleaner_callout_replies x JOIN comments c ON c.rpid=x.rpid
     LEFT JOIN comments root ON root.rpid=c.root AND root.aid=c.aid WHERE x.aid=?1
     ) SELECT target,count(DISTINCT author) FROM targets WHERE target<>author GROUP BY target",
        )
        .storage()?;
    st.query_map([aid], |r| Ok((r.get(0)?, r.get(1)?)))
        .storage()?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()
        .storage()
}
fn fingerprint(text: &str) -> (i64, i64, i64) {
    let norm = detector::normalize(text);
    let chars: Vec<_> = norm
        .chars()
        .filter(|c| c.is_alphanumeric())
        .filter_map(|c| c.to_lowercase().next())
        .collect();
    if !(24..=4096).contains(&chars.len()) {
        return (0, 0, 0);
    }
    fn hash(s: &str) -> u64 {
        s.bytes().fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
    }
    let mut votes = [0i32; 64];
    let mut seen = HashSet::new();
    for triple in chars.windows(3) {
        if !seen.insert(triple) {
            continue;
        }
        let h = hash(&triple.iter().collect::<String>());
        for (i, v) in votes.iter_mut().enumerate() {
            *v += if h & (1 << i) == 0 { -1 } else { 1 };
        }
    }
    if seen.len() < 12 {
        return (0, 0, 0);
    }
    let sim = votes
        .iter()
        .enumerate()
        .fold(0u64, |h, (i, v)| h | (u64::from(*v > 0) << i));
    (
        hash(text) as i64,
        hash(&chars.iter().collect::<String>()) as i64,
        sim as i64,
    )
}
fn copies(db: &Connection, mid: i64) -> Result<HashSet<i64>> {
    let mut statement=db.prepare("SELECT c.rpid,c.aid,f.exact,f.normalized,f.simhash,CASE WHEN f.rpid IS NULL THEN c.body ELSE '' END
        FROM comments c LEFT JOIN detection_fingerprints f USING(rpid) WHERE c.mid=?1 ORDER BY c.posted DESC,c.rpid DESC LIMIT 192").storage()?;
    let rows = statement
        .query_map([mid], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .storage()?
        .collect::<rusqlite::Result<Vec<_>>>()
        .storage()?;
    let mut entries = Vec::new();
    let mut found = HashSet::new();
    for (id, aid, exact, norm, sim, body) in rows {
        let (norm, sim) = if let Some(_) = exact {
            (norm.unwrap_or(0), sim.unwrap_or(0))
        } else {
            let (exact, norm, sim) = fingerprint(&body);
            db.execute(
                "INSERT OR IGNORE INTO detection_fingerprints VALUES(?1,?2,?3,?4)",
                params![id, exact, norm, sim],
            )
            .storage()?;
            (norm, sim)
        };
        if norm == 0 {
            continue;
        }
        for &(other, on, os) in &entries {
            let distance: i64 = sim ^ os;
            if aid != other && (norm == on || distance.count_ones() <= 4) {
                found.extend([aid, other]);
            }
        }
        entries.push((aid, norm, sim));
    }
    Ok(found)
}
fn score_all(
    db: &Connection,
    cfg: &Config,
    mut input: DetectionSample,
) -> Result<(i64, BTreeMap<i64, OfflineScore>)> {
    let mut pages: BTreeMap<i64, (bool, Vec<(Option<i64>, DetectionHistory)>)> = BTreeMap::new();
    let mut target = 0;
    let mut duplicates = HashSet::new();
    if let Some(video) = &input.video {
        target = video
            .strip_prefix("动态 ")
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| -v)
            .or_else(|| video.trim_start_matches("av").parse::<i64>().ok())
            .unwrap_or(0);
        if target == 0 {
            target = db
                .query_row("SELECT aid FROM videos WHERE bvid=?1", [video], |r| {
                    r.get(0)
                })
                .optional()
                .storage()?
                .unwrap_or(0);
        }
    }
    if let Some(mid) = input.mid {
        if let Some((name, sign, level, verify, vip, avatar)) = db
            .query_row(
                "SELECT u.name,p.signature,d.level,d.verify,d.vip,a.blue FROM users u
            LEFT JOIN user_profiles p USING(mid) LEFT JOIN detection_profiles d USING(mid)
            LEFT JOIN detection_avatars a ON a.mid=u.mid AND a.face=u.face WHERE u.mid=?1",
                [mid],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<i32>>(2)?,
                        r.get::<_, Option<i32>>(3)?,
                        r.get::<_, Option<i32>>(4)?,
                        r.get::<_, Option<f64>>(5)?,
                    ))
                },
            )
            .optional()
            .storage()?
        {
            input.nickname = input.nickname.or(name);
            input.signature = input.signature.or(sign);
            input.level = input.level.or(level);
            input.verify = input.verify.or(verify);
            input.vip = input.vip.or(vip);
            if cfg.raw.avatar {
                input.avatar_blue = input.avatar_blue.or(avatar);
            }
        }
        let mut st=db.prepare("SELECT c.aid,c.rpid,c.body,c.root<>0,v.mid=c.mid FROM comments c JOIN videos v USING(aid) WHERE c.mid=?1 ORDER BY c.aid,c.rpid").storage()?;
        let mut rows = st.query([mid]).storage()?;
        while let Some(r) = rows.next().storage()? {
            let aid = r.get(0).storage()?;
            let is_up = r.get(4).storage()?;
            pages
                .entry(aid)
                .or_insert_with(|| (is_up, Vec::new()))
                .1
                .push((
                    r.get(1).storage()?,
                    DetectionHistory {
                        video: String::new(),
                        text: r.get(2).storage()?,
                        posted: None,
                        is_reply: r.get(3).storage()?,
                    },
                ));
        }
        if cfg.raw.fingerprints {
            duplicates = copies(db, mid)?;
        }
    }
    let active = &mut pages
        .entry(target)
        .or_insert_with(|| (input.is_up, Vec::new()))
        .1;
    let detail = DetectionHistory {
        video: input.video.clone().unwrap_or_default(),
        text: input.text.clone(),
        posted: input.posted,
        is_reply: input.is_reply,
    };
    if let Some((_, old)) = active
        .iter_mut()
        .find(|(id, _)| id.is_some() && *id == input.comment_id)
    {
        *old = detail;
    } else {
        active.push((input.comment_id, detail));
    }
    for item in &input.history {
        let aid = if item.video.is_empty() || input.video.as_deref() == Some(&item.video) {
            target
        } else if let Ok(id) = item.video.parse::<i64>() {
            id
        } else {
            continue;
        };
        pages.entry(aid).or_default().1.push((None, item.clone()));
    }
    let mut raw = BTreeMap::new();
    for (aid, (is_up, rows)) in &pages {
        let mut s = input.clone();
        s.text = rows[0].1.text.clone();
        s.is_reply = rows[0].1.is_reply;
        s.is_up = *is_up;
        let history: Vec<_> = rows[1..].iter().map(|(_, item)| item.clone()).collect();
        let top = rows.iter().filter(|(_, v)| !v.is_reply).count() as i32;
        let calls = if *aid != 0 {
            input
                .mid
                .map(|mid| {
                    page_callouts(db, *aid).map(|counts| counts.get(&mid).copied().unwrap_or(0))
                })
                .transpose()?
                .unwrap_or(0)
        } else {
            0
        };
        raw.insert(
            *aid,
            (
                detector::evaluate(&s, &history, top, 0, calls, cfg, false),
                s,
                history,
                top,
                calls,
            ),
        );
    }
    let raw_hits = raw
        .values()
        .filter(|(score, ..)| score.raw >= cfg.raw.threshold)
        .count() as i32;
    let scores = raw
        .into_iter()
        .map(|(aid, (base, s, history, top, calls))| {
            let prior = raw_hits - i32::from(base.raw >= cfg.raw.threshold);
            let fingerprint = duplicates.contains(&aid);
            let score = if prior == 0 && !fingerprint {
                base
            } else {
                detector::evaluate(&s, &history, top, prior, calls, cfg, fingerprint)
            };
            (aid, score)
        })
        .collect();
    Ok((target, scores))
}

pub(crate) fn score(
    db: &Connection,
    version: i64,
    cfg: &Config,
    input: DetectionSample,
) -> Result<Evidence> {
    let text = input.text.clone();
    let (target, mut scores) = score_all(db, cfg, input)?;
    let value = scores
        .remove(&target)
        .ok_or_else(|| error(ErrorKind::Internal, "评论评分结果缺失"))?;
    Ok(detector::evidence(version, &text, value, cfg))
}

pub(crate) fn rescore_scan_page(
    db: &Connection,
    aid: i64,
    mut authors: HashSet<Mid>,
) -> Result<()> {
    if authors.is_empty() {
        return Ok(());
    }
    authors.extend(page_callouts(db, aid)?.into_keys());
    rescore(db, &authors)
}

pub(crate) fn save(db: &Connection, rpid: i64, e: &Evidence) -> Result<()> {
    db.execute("INSERT INTO detection_results VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(rpid) DO UPDATE SET
        class=excluded.class,rules=excluded.rules,keywords=excluded.keywords,reason=excluded.reason,detected=excluded.detected
        WHERE detection_results.class<>excluded.class OR detection_results.reason<>excluded.reason",
        params![rpid,detector::tag(e.class),serde_json::to_string(&e.rules).storage()?,serde_json::to_string(&e.keywords).storage()?,e.reason,now()]).storage()?;
    db.execute(
        "INSERT INTO detection_meta VALUES(?1,?2,'cleaner',?3,'') ON CONFLICT(rpid) DO UPDATE SET
        version=excluded.version,mode=excluded.mode,score=excluded.score,filter_hit=''",
        params![rpid, e.version, e.offline.score],
    )
    .storage()?;
    Ok(())
}
pub(crate) fn reconsider(db: &Connection, mid: i64, version: i64) -> Result<()> {
    db.execute("INSERT INTO blacklist_candidates(mid,detected,active)
        SELECT ?1,?3,1 WHERE EXISTS(SELECT 1 FROM comments c JOIN detection_results r USING(rpid) JOIN detection_meta m USING(rpid)
        WHERE c.mid=?1 AND m.version=?2 AND r.class='AI_LIKELY')
        ON CONFLICT(mid) DO UPDATE SET active=1 WHERE active=0",params![mid,version,now()]).storage()?;
    db.execute("UPDATE blacklist_candidates SET active=0 WHERE mid=?1 AND NOT EXISTS(
        SELECT 1 FROM comments c JOIN detection_results r USING(rpid) JOIN detection_meta m USING(rpid) WHERE c.mid=?1 AND m.version=?2 AND r.class='AI_LIKELY')",params![mid,version]).storage()?;
    Ok(())
}
pub(crate) fn rescore(db: &Connection, mids: &HashSet<i64>) -> Result<()> {
    let (version, cfg) = detector::settings(db)?;
    let mut select = db
        .prepare("SELECT rpid,aid,body FROM comments WHERE mid=?1 ORDER BY rpid")
        .storage()?;
    for &mid in mids {
        let comments = select
            .query_map([mid], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .storage()?
            .collect::<rusqlite::Result<Vec<_>>>()
            .storage()?;
        if let Some((first, ..)) = comments.first() {
            let (_, scores) = score_all(db, &cfg, stored(db, *first)?)?;
            for (rpid, aid, body) in comments {
                let value = scores
                    .get(&aid)
                    .ok_or_else(|| error(ErrorKind::Internal, "评论评分结果缺失"))?;
                save(
                    db,
                    rpid,
                    &detector::evidence(version, &body, value.clone(), &cfg),
                )?;
            }
        }
        reconsider(db, mid, version)?;
    }
    Ok(())
}

pub(crate) fn engine(db: &Connection) -> Result<EngineSettings> {
    let (version, c) = detector::settings(db)?;
    Ok(EngineSettings {
        version,
        source: detector::SOURCE.into(),
        commit: detector::REVISION.into(),
        threshold: c.raw.threshold,
        config: c.raw,
        rules: detector::catalog(),
    })
}
pub(crate) fn set_engine(db: &mut Connection, config: RuleConfig) -> Result<EngineSettings> {
    let prepared = Config::new(config)?;
    let tx = db.transaction().storage()?;
    if detector::settings(&tx)?.1.json() != prepared.json() {
        tx.execute(
            "INSERT INTO detection_versions(config,created) VALUES(?1,?2)",
            params![prepared.json().to_string(), now()],
        )
        .storage()?;
        tx.execute_batch("UPDATE blacklist_candidates SET active=0;UPDATE detection_runs SET status='superseded' WHERE status IN ('running','ready');").storage()?;
        put(&tx, "automatic", 0)?;
        audit(&tx, "更新检测规则", "历史判定保留，自动拉黑已关闭")?;
    }
    tx.commit().storage()?;
    engine(db)
}
pub(crate) fn label_name(label: Label) -> &'static str {
    match label {
        Label::Ai => "ai",
        Label::Human => "human",
        Label::Unknown => "unknown",
    }
}
fn validate(s: &DetectionSample) -> Result<()> {
    if s.text.trim().is_empty()
        || s.text.chars().count() > 4096
        || s.level.is_some_and(|x| !(0..=6).contains(&x))
        || s.history.len() > 60
        || s.mid.is_some_and(|x| x <= 0)
        || s.comment_id.is_some_and(|x| x <= 0)
    {
        return Err(error(ErrorKind::InvalidInput, "评论样本不符合限制"));
    }
    Ok(())
}
pub(crate) fn debug(db: &Connection, input: DebugInput, owner: i64) -> Result<Vec<DebugResult>> {
    let (version, cfg) = detector::settings(db)?;
    let samples = match input {
        DebugInput::Sample(s) => vec![s],
        DebugInput::Jsonl(data) => {
            if data.len() > 110 << 10 {
                return Err(error(ErrorKind::InvalidInput, "样本文件过大"));
            }
            data.lines()
                .filter(|s| !s.trim().is_empty())
                .map(|s| serde_json::from_str::<Value>(s).map(|v| detector::sample(&v)))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| error(ErrorKind::InvalidInput, "JSONL 样本格式无效"))?
        }
        DebugInput::Csv(data) => {
            if data.len() > 110 << 10 {
                return Err(error(ErrorKind::InvalidInput, "样本文件过大"));
            }
            let mut reader = csv::Reader::from_reader(data.as_bytes());
            let keys = reader.headers().storage()?.clone();
            reader
                .records()
                .map(|row| {
                    let row = row.storage()?;
                    let object = keys
                        .iter()
                        .zip(row.iter())
                        .map(|(k, v)| {
                            (
                                k.trim_start_matches('\u{feff}').into(),
                                if matches!(k, "is_reply" | "is_up") {
                                    json!(matches!(v, "true" | "1"))
                                } else {
                                    json!(v)
                                },
                            )
                        })
                        .collect();
                    Ok(detector::sample(&Value::Object(object)))
                })
                .collect::<Result<Vec<_>>>()?
        }
    };
    if samples.is_empty() || samples.len() > 100 {
        return Err(error(ErrorKind::InvalidInput, "每次可调试 1 至 100 条样本"));
    }
    samples
        .into_iter()
        .map(|input| {
            validate(&input)?;
            let evidence = score(db, version, &cfg, input.clone())?;
            let protection = input
                .mid
                .map(|mid| crate::lists::protection(db, owner, mid))
                .transpose()?
                .flatten()
                .map(|p| {
                    match p.as_str() {
                        "self" => "自己的账号",
                        "follow" => "已关注",
                        "manual" => "手动白名单",
                        _ => "保护期",
                    }
                    .to_owned()
                });
            let eligible = evidence.class == DetectionClass::AiLikely && protection.is_none();
            Ok(DebugResult {
                input,
                evidence,
                protection,
                eligible,
            })
        })
        .collect()
}
pub(crate) fn annotate(db: &Connection, s: DetectionSample, label: Label) -> Result<()> {
    validate(&s)?;
    let value = json!({"text":s.text,"nickname":s.nickname,"signature":s.signature,"mid":s.mid.map(|v|v.to_string()),"comment_id":s.comment_id.map(|v|v.to_string()),"video":s.video,
        "posted":s.posted,"history":s.history.into_iter().map(|h|json!({"video":h.video,"text":h.text,"posted":h.posted,"is_reply":h.is_reply})).collect::<Vec<_>>(),
        "level":s.level,"verify":s.verify,"vip":s.vip,"avatar_blue":s.avatar_blue,"is_reply":s.is_reply,"is_up":s.is_up});
    db.execute(
        "INSERT INTO detection_annotations(sample,label,annotated) VALUES(?1,?2,?3)",
        params![value.to_string(), label_name(label), now()],
    )
    .storage()?;
    Ok(())
}

pub(crate) fn current(db: &Connection) -> Result<Option<i64>> {
    db.query_row(
        "SELECT max(id) FROM detection_runs WHERE version=(SELECT max(id) FROM detection_versions)",
        [],
        |r| r.get(0),
    )
    .storage()
}
pub(crate) fn view(db: &Connection, id: i64, offset: u64) -> Result<RecheckView> {
    let run = db
        .query_row(
            "SELECT id,version,processed,changed,status FROM detection_runs WHERE id=?1",
            [id],
            |r| {
                Ok(RecheckRun {
                    id: r.get(0)?,
                    version: r.get(1)?,
                    processed: r.get(2)?,
                    changed: r.get(3)?,
                    status: match r.get::<_, String>(4)?.as_str() {
                        "running" => RecheckStatus::Running,
                        "ready" => RecheckStatus::Ready,
                        "applied" => RecheckStatus::Applied,
                        "failed" => RecheckStatus::Failed,
                        _ => RecheckStatus::Superseded,
                    },
                })
            },
        )
        .optional()
        .storage()?
        .ok_or_else(|| error(ErrorKind::NotFound, "复查编号不存在"))?;
    let mut st=db.prepare("SELECT p.rpid,c.mid,p.previous,p.class,p.score,p.reason FROM detection_preview p JOIN comments c USING(rpid)
        WHERE run=?1 AND previous<>class ORDER BY p.rpid LIMIT 50 OFFSET ?2").storage()?;
    let changes = st
        .query_map(params![id, offset.min(i64::MAX as u64)], |r| {
            Ok(RecheckDiff {
                rpid: r.get(0)?,
                mid: r.get(1)?,
                previous: Some(r.get::<_, String>(2)?)
                    .filter(|v| !v.is_empty())
                    .map(|v| detector::from_tag(&v)),
                class: detector::from_tag(&r.get::<_, String>(3)?),
                score: r.get(4)?,
                reason: r.get(5)?,
            })
        })
        .storage()?
        .collect::<rusqlite::Result<Vec<_>>>()
        .storage()?;
    let (added,removed)=db.query_row("SELECT coalesce(sum(previous NOT IN ('AI_CONFIRMED','AI_LIKELY') AND class IN ('AI_CONFIRMED','AI_LIKELY')),0),
        coalesce(sum(previous IN ('AI_CONFIRMED','AI_LIKELY') AND class NOT IN ('AI_CONFIRMED','AI_LIKELY')),0) FROM detection_preview WHERE run=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).storage()?;
    Ok(RecheckView {
        total_differences: run.changed,
        run,
        changes,
        offset,
        added,
        removed,
    })
}
pub(crate) fn begin(db: &mut Connection, filter: RecheckFilter) -> Result<RecheckView> {
    if filter.mid.is_some_and(|id| id <= 0) {
        return Err(error(ErrorKind::InvalidInput, "账号 MID 无效"));
    }
    let input = filter.video.unwrap_or_default();
    let video = if input.is_empty() {
        input
    } else if let Some(id) = input
        .strip_prefix("动态 ")
        .and_then(|id| id.parse::<i64>().ok())
        .filter(|id| *id > 0)
    {
        format!("动态 {id}")
    } else {
        let q = crate::scan::video_key(&input)
            .ok_or_else(|| error(ErrorKind::InvalidInput, "请输入 BV、AV 号或动态编号"))?;
        q.get("bvid")
            .or_else(|| q.get("aid"))
            .cloned()
            .unwrap_or_default()
    };
    let mode = match filter.mode {
        RecheckMode::All => "",
        RecheckMode::Missed => "missed",
        RecheckMode::Uncertain => "uncertain",
    };
    let tx = db.transaction().storage()?;
    tx.execute_batch("UPDATE detection_runs SET status='superseded' WHERE status IN ('running','ready');DELETE FROM detection_preview;").storage()?;
    put(&tx, "automatic", 0)?;
    tx.execute("INSERT INTO detection_runs(version,video,mid,filter,last_rpid,created) SELECT (SELECT max(id) FROM detection_versions),?1,?2,?3,coalesce(max(rpid),0),?4 FROM comments",
        params![video,filter.mid.unwrap_or(0),mode,now()]).storage()?;
    let id = tx.last_insert_rowid();
    audit(&tx, "创建本地复查", &id.to_string())?;
    tx.commit().storage()?;
    view(db, id, 0)
}
pub(crate) fn step(db: &mut Connection, id: i64) -> Result<RecheckView> {
    let tx = db.transaction().storage()?;
    let (version, cfg) = detector::settings(&tx)?;
    let row=tx.query_row("SELECT version,video,mid,filter,last_rpid,cursor,status FROM detection_runs WHERE id=?1",[id],|r|
        Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(6)?))).optional().storage()?
        .ok_or_else(||error(ErrorKind::NotFound,"复查编号不存在"))?;
    let (run_version, video, mid, filter, limit, cursor, status) = row;
    if status == "running" && version == run_version {
        let items = {
            let mut q=tx.prepare("SELECT c.rpid,coalesce(d.class,'') FROM comments c JOIN videos v USING(aid) LEFT JOIN detection_results d USING(rpid)
                WHERE c.rpid>?1 AND c.rpid<=?2 AND (?3=0 OR c.mid=?3) AND (?4='' OR v.bvid=?4 OR CAST(v.aid AS TEXT)=?4)
                AND (?5='' OR ?5='missed' AND (d.class IS NULL OR d.class IN ('HUMAN_ORIGINAL','NO_EVIDENCE','WEAK_MATCH')) OR ?5='uncertain' AND d.class='UNCERTAIN')
                ORDER BY c.rpid LIMIT 100").storage()?;
            q.query_map(params![cursor, limit, mid, video, filter], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .storage()?
            .collect::<rusqlite::Result<Vec<_>>>()
            .storage()?
        };
        let mut changed = 0;
        for (rpid, prev) in &items {
            let e = score(&tx, version, &cfg, stored(&tx, *rpid)?)?;
            let tag = detector::tag(e.class);
            changed += i64::from(tag != prev);
            tx.execute(
                "INSERT OR REPLACE INTO detection_preview VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'')",
                params![
                    id,
                    rpid,
                    prev,
                    tag,
                    serde_json::to_string(&e.rules).storage()?,
                    serde_json::to_string(&e.keywords).storage()?,
                    e.reason,
                    e.offline.score
                ],
            )
            .storage()?;
        }
        tx.execute("UPDATE detection_runs SET cursor=?1,processed=processed+?2,changed=changed+?3,status=?4 WHERE id=?5",
            params![items.last().map(|i|i.0).unwrap_or(limit),items.len(),changed,if items.len()<100 {"ready"}else{"running"},id]).storage()?;
    }
    tx.commit().storage()?;
    view(db, id, 0)
}
pub(crate) fn apply(db: &mut Connection, id: i64) -> Result<RecheckView> {
    let tx = db.transaction().storage()?;
    let existing = view(&tx, id, 0)?;
    if existing.run.status != RecheckStatus::Applied {
        let (version, _) = detector::settings(&tx)?;
        if existing.run.status != RecheckStatus::Ready || existing.run.version != version {
            return Err(error(
                ErrorKind::StaleRuleVersion,
                "请先完成当前规则版本的预览",
            ));
        }
        put(&tx, "automatic", 0)?;
        tx.execute("INSERT INTO detection_results SELECT rpid,class,rules,keywords,reason,?2 FROM detection_preview WHERE run=?1
            ON CONFLICT(rpid) DO UPDATE SET class=excluded.class,rules=excluded.rules,keywords=excluded.keywords,reason=excluded.reason,detected=excluded.detected",params![id,now()]).storage()?;
        tx.execute("INSERT INTO detection_meta SELECT rpid,?2,'cleaner',score,filter_hit FROM detection_preview WHERE run=?1
            ON CONFLICT(rpid) DO UPDATE SET version=excluded.version,mode=excluded.mode,score=excluded.score,filter_hit=excluded.filter_hit",params![id,version]).storage()?;
        let mids = {
            let mut st=tx.prepare("SELECT DISTINCT c.mid FROM comments c JOIN detection_preview USING(rpid) WHERE run=?1").storage()?;
            st.query_map([id], |r| r.get(0))
                .storage()?
                .collect::<rusqlite::Result<Vec<i64>>>()
                .storage()?
        };
        for mid in mids {
            reconsider(&tx, mid, version)?;
        }
        tx.execute(
            "UPDATE detection_runs SET status='applied' WHERE id=?1",
            [id],
        )
        .storage()?;
        audit(&tx, "应用本地复查结果", &id.to_string())?;
    }
    tx.commit().storage()?;
    view(db, id, 0)
}
