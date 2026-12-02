use crate::{
    detector,
    storage::{Context, atomic_file, check_cancel, error, now, number},
};
use biliguard_contract::*;
use rusqlite::{
    Connection, Row, params, params_from_iter,
    types::{Value as Sql, ValueRef},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::Write, path::PathBuf};

const PENDING: &str = r#"c.active=1 AND c.mid<>? AND NOT EXISTS(
 SELECT 1 FROM remote_blacklist b WHERE b.owner=? AND b.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM follow_whitelist f WHERE f.owner=? AND f.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM manual_whitelist m WHERE m.owner=? AND m.mid=c.mid)
 AND NOT EXISTS(SELECT 1 FROM unblock_protection p WHERE p.owner=? AND p.mid=c.mid AND p.until>?)
 AND NOT EXISTS(SELECT 1 FROM candidate_reviews r WHERE r.owner=? AND r.mid=c.mid)"#;

const BLACK: &str = r#"SELECT CAST(b.mid AS TEXT) mid,b.name,b.face,b.since,v.bvid,c.body,d.reason,CAST(c.rpid AS TEXT) rpid,r.mid IS NOT NULL retained
 FROM remote_blacklist b LEFT JOIN comments c ON c.rpid=(SELECT cc.rpid FROM comments cc JOIN detection_results dd USING(rpid) WHERE cc.mid=b.mid AND dd.class IN ('AI_CONFIRMED','AI_LIKELY') ORDER BY dd.detected DESC,cc.rpid DESC LIMIT 1)
 LEFT JOIN detection_results d ON d.rpid=c.rpid LEFT JOIN videos v ON v.aid=c.aid
 LEFT JOIN blacklist_retention r ON r.owner=b.owner AND r.mid=b.mid
 WHERE b.owner=? AND (?=0 OR r.mid IS NOT NULL)"#;

const PROTECTION: &str = r#"SELECT CAST(p.mid AS TEXT) mid,
 coalesce(nullif(trim(u.name),''),nullif(trim(f.name),''),nullif(trim(b.name),''),'') name,p.kind,p.until
 FROM unblock_protection p LEFT JOIN users u USING(mid)
 LEFT JOIN follow_whitelist f ON f.owner=p.owner AND f.mid=p.mid
 LEFT JOIN remote_blacklist b ON b.owner=p.owner AND b.mid=p.mid
 WHERE p.owner=? AND p.until>?"#;

const CANDIDATES: &str = r#"SELECT CAST(c.mid AS TEXT) mid,u.name,u.face,c.detected,
 (SELECT count(*) FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND d.class='AI_LIKELY' AND m.version=(SELECT max(id) FROM detection_versions)) hits,
 (SELECT count(DISTINCT co.aid) FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND d.class='AI_LIKELY' AND m.version=(SELECT max(id) FROM detection_versions)) videos,
 (SELECT max(m.score) FROM comments co JOIN detection_meta m USING(rpid) WHERE co.mid=c.mid AND m.version=(SELECT max(id) FROM detection_versions)) score,
 (SELECT CAST(co.rpid AS TEXT) FROM comments co JOIN detection_meta m USING(rpid)
 JOIN detection_results d USING(rpid) WHERE co.mid=c.mid AND m.version=(SELECT max(id) FROM detection_versions)
 AND d.class IN ('AI_LIKELY','AI_CONFIRMED') ORDER BY m.score DESC,d.detected DESC,co.rpid DESC LIMIT 1) review_rpid,
 p.signature,dp.level,dp.verify,dp.vip,coalesce(review.kind,'') review
 FROM blacklist_candidates c JOIN users u USING(mid) LEFT JOIN user_profiles p USING(mid)
 LEFT JOIN detection_profiles dp USING(mid) LEFT JOIN candidate_reviews review ON review.owner=? AND review.mid=c.mid WHERE "#;

const DETECTIONS: &str = r#"WITH detected AS (
 SELECT CAST(c.rpid AS TEXT) rpid,CAST(c.mid AS TEXT) mid,u.name,v.bvid,v.title,c.body,c.posted,d.class,
 d.rules,d.keywords,d.reason,d.detected,d.rpid AS comment_id,
 coalesce(meta.version,0) rule_version, coalesce(meta.version,0)<>(SELECT max(id) FROM detection_versions) stale,
 meta.score,coalesce(meta.filter_hit,'') filter_hit,
 CASE WHEN EXISTS(SELECT 1 FROM account_actions ac WHERE ac.owner=? AND ac.mid=c.mid
  AND ac.status IN ('pending','unknown') AND ac.time>=?) THEN 'unknown'
 WHEN b.mid IS NOT NULL THEN 'blocked' WHEN ?>0 OR EXISTS(
  SELECT 1 FROM account_actions ac WHERE ac.owner=? AND ac.mid=c.mid AND ac.action='unblock' AND ac.status='verified'
 ) THEN 'unblocked' ELSE 'unknown' END AS block_state,
 CASE WHEN ?>0 AND c.mid=? THEN 'self'
  WHEN EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=? AND mid=c.mid) THEN 'follow'
  WHEN EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=? AND mid=c.mid) THEN 'manual'
  WHEN EXISTS(SELECT 1 FROM unblock_protection WHERE owner=? AND mid=c.mid AND until>?) THEN 'protected'
  ELSE '' END AS protection
 FROM detection_results d JOIN comments c USING(rpid) JOIN videos v USING(aid) JOIN users u USING(mid)
 LEFT JOIN detection_meta meta ON meta.rpid=d.rpid
 LEFT JOIN remote_blacklist b ON b.owner=? AND b.mid=c.mid
 WHERE (?=0 OR c.mid=?) AND (?='' OR d.class=?)
 )
 SELECT rpid,mid,name,bvid,title,body,posted,class,rules,keywords,reason,detected,block_state,protection,rule_version,stale,score,filter_hit,comment_id
 FROM detected d WHERE stale=? AND (?='' OR block_state=?)
 AND (?=0 OR EXISTS(SELECT 1 FROM json_each(?) picked
  WHERE (json_array_length(d.rules)=0 AND picked.value='none:'||d.class)
  OR EXISTS(SELECT 1 FROM json_each(d.rules) rule WHERE picked.value='rule:'||rule.value)))"#;

const REASONS: &str = r#"WITH reasons AS (
 SELECT d.rpid, 'rule:' || rule.value AS key, rule.value AS label
 FROM detection_results d JOIN comments c USING(rpid) LEFT JOIN detection_meta m ON m.rpid=d.rpid, json_each(d.rules) rule
 WHERE (?=0 OR c.mid=?) AND rule.type='text' AND (coalesce(m.version,0)<>(SELECT max(id) FROM detection_versions))=?
 UNION ALL
 SELECT d.rpid,'none:' || d.class AS key,
 CASE d.class WHEN 'UNCERTAIN' THEN '待判定 · 无命中理由'
 WHEN 'HUMAN_ORIGINAL' THEN '未发现足够线索' ELSE '无规则记录' END AS label
 FROM detection_results d JOIN comments c USING(rpid) LEFT JOIN detection_meta m ON m.rpid=d.rpid
 WHERE (?=0 OR c.mid=?) AND json_array_length(d.rules)=0 AND (coalesce(m.version,0)<>(SELECT max(id) FROM detection_versions))=?
 )
 SELECT key,label,count(DISTINCT rpid) count FROM reasons GROUP BY key,label ORDER BY count DESC,label"#;
fn pending(owner: i64) -> Vec<Sql> {
    vec![
        owner.into(),
        owner.into(),
        owner.into(),
        owner.into(),
        owner.into(),
        now().into(),
        owner.into(),
    ]
}
pub(crate) fn candidate_count(db: &Connection, owner: i64) -> Result<u64> {
    db.query_row(
        &format!("SELECT count(*) FROM blacklist_candidates c WHERE {PENDING}"),
        params_from_iter(pending(owner)),
        |r| r.get(0),
    )
    .storage()
}
pub(crate) fn protection(db: &Connection, owner: i64, mid: i64) -> Result<Option<String>> {
    let kind:String=db.query_row("SELECT CASE WHEN ?1>0 AND ?1=?2 THEN 'self'
        WHEN EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=?1 AND mid=?2) THEN 'follow'
        WHEN EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=?1 AND mid=?2) THEN 'manual'
        WHEN EXISTS(SELECT 1 FROM unblock_protection WHERE owner=?1 AND mid=?2 AND until>?3) THEN 'protected' ELSE '' END",params![owner,mid,now()],|r|r.get(0)).storage()?;
    Ok(Some(kind).filter(|s| !s.is_empty()))
}
fn reason_key(key: &ReasonKey) -> String {
    match key {
        ReasonKey::Rule(s) => format!("rule:{s}"),
        ReasonKey::NoRule(c) => format!("none:{}", detector::tag(*c)),
    }
}
pub(crate) fn reasons(db: &Connection, mid: Option<i64>, legacy: bool) -> Result<Vec<ReasonCount>> {
    let mid = mid.unwrap_or(0);
    let mut st = db.prepare(REASONS).storage()?;
    st.query_map(params![mid, mid, legacy, mid, mid, legacy], |r| {
        let key: String = r.get(0)?;
        Ok(ReasonCount {
            key: if let Some(tag) = key.strip_prefix("none:") {
                ReasonKey::NoRule(detector::from_tag(tag))
            } else {
                ReasonKey::Rule(key.trim_start_matches("rule:").into())
            },
            label: r.get(1)?,
            count: r.get(2)?,
        })
    })
    .storage()?
    .collect::<rusqlite::Result<_>>()
    .storage()
}

#[derive(Clone, Copy)]
enum View {
    Detection,
    Candidate,
    Black,
    Follow,
    Manual,
    Protection,
    Logs,
    Actions,
}
struct Listing {
    view: View,
    select: String,
    order: &'static str,
    args: Vec<Sql>,
}
impl Listing {
    fn new(db: &Connection, owner: i64, filter: ListFilter) -> Result<Self> {
        let (view,base,mut args,order,cols,q)=match filter{
            ListFilter::Detections(f)=>{
                let mid=f.mid.unwrap_or(0);
                let verdict=f.verdict.map(detector::tag).unwrap_or_default().to_owned();
                let block=match f.block {Some(BlockState::Blocked)=>"blocked",Some(BlockState::Unblocked)=>"unblocked",Some(BlockState::Unknown)=>"unknown",None=>""}.to_owned();
                let last=number(db,&format!("black_sync_{owner}"),0)?;
                let keys:Vec<_>=f.reasons.iter().map(reason_key).collect();
                if keys.len()>50 || keys.iter().any(|k|k.len()>500){return Err(error(ErrorKind::InvalidInput,"判定理由超出范围"));}
                let args=vec![owner.into(),last.into(),last.into(),owner.into(),owner.into(),owner.into(),owner.into(),owner.into(),owner.into(),now().into(),owner.into(),mid.into(),mid.into(),
                    verdict.clone().into(),verdict.into(),i64::from(f.legacy).into(),block.clone().into(),block.into(),(keys.len() as i64).into(),serde_json::to_string(&keys).storage()?.into()];
                (View::Detection,DETECTIONS.to_owned(),args,if f.sort_by_score{"score DESC,detected DESC,comment_id DESC"}else{"detected DESC,comment_id DESC"},"mid name bvid rpid body title reason",f.q)
            }
            ListFilter::Candidates{q,reviewed,sort_by_score}=>{
                let mut args=vec![owner.into()];
                if !reviewed{args.extend(pending(owner));}
                (View::Candidate,format!("{CANDIDATES}{}",if reviewed{"review.mid IS NOT NULL"}else{PENDING}),args,
                    if sort_by_score{"score DESC,detected DESC,mid"}else{"detected DESC,mid"},"mid name signature review",q)
            }
            ListFilter::Black{q,retained,oldest_first}=>(View::Black,BLACK.to_owned(),vec![owner.into(),i64::from(retained).into()],
                if oldest_first{"since<=0,since,mid"}else{"since DESC,mid"},"mid name bvid body reason",q),
            ListFilter::Protection{q}=>(View::Protection,PROTECTION.to_owned(),vec![owner.into(),now().into()],"until,mid","mid name kind",q),
            ListFilter::Follow{q}=>(View::Follow,"SELECT CAST(mid AS TEXT) mid,name,face,followed,synced FROM follow_whitelist WHERE owner=?".into(),vec![owner.into()],"followed DESC,mid","mid name",q),
            ListFilter::Manual{q}=>(View::Manual,"SELECT CAST(m.mid AS TEXT) mid,coalesce(u.name,'') name,m.note,m.created FROM manual_whitelist m LEFT JOIN users u USING(mid) WHERE m.owner=?".into(),vec![owner.into()],"created DESC,mid","mid name note",q),
            ListFilter::Logs{q}=>(View::Logs,"SELECT id,action,detail,time FROM operation_logs".into(),vec![],"id DESC","action detail",q),
            ListFilter::Actions{q}=>(View::Actions,"SELECT a.id,CAST(a.mid AS TEXT) mid,coalesce(u.name,'') name,a.action,a.status,a.detail,a.time,a.auto FROM account_actions a LEFT JOIN users u USING(mid) WHERE a.owner=?".into(),vec![owner.into()],"id DESC","mid name action status detail",q),
        };
        let mut select = format!("SELECT * FROM ({base})");
        let q = q.trim();
        if !q.is_empty() {
            let conditions: Vec<_> = cols
                .split_ascii_whitespace()
                .map(|col| {
                    args.push(q.to_owned().into());
                    format!("instr(lower(coalesce({col},'')),lower(?))>0")
                })
                .collect();
            select.push_str(" WHERE ");
            select.push_str(&conditions.join(" OR "));
        }
        Ok(Self {
            view,
            select,
            order,
            args,
        })
    }
}
fn textual_id(r: &Row<'_>, i: usize) -> rusqlite::Result<i64> {
    r.get::<_, String>(i)?
        .parse()
        .map_err(|_| rusqlite::Error::InvalidQuery)
}
fn optional_id(r: &Row<'_>, i: usize) -> rusqlite::Result<Option<i64>> {
    r.get::<_, Option<String>>(i)?
        .map(|s| s.parse().map_err(|_| rusqlite::Error::InvalidQuery))
        .transpose()
}
fn json_list(r: &Row<'_>, i: usize) -> rusqlite::Result<Vec<String>> {
    let v: Option<Vec<String>> = serde_json::from_str(&r.get::<_, String>(i)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(v.unwrap_or_default())
}
pub(crate) fn action_status(s: &str) -> ActionStatus {
    match s {
        "pending" => ActionStatus::Pending,
        "verified" => ActionStatus::Verified,
        "failed" => ActionStatus::Failed,
        "unknown" => ActionStatus::Unknown,
        "resolved" => ActionStatus::Resolved,
        _ => ActionStatus::Rejected,
    }
}
fn row(v: View, r: &Row<'_>) -> rusqlite::Result<ListRow> {
    Ok(match v {
        View::Detection => ListRow::Detection(DetectionRow {
            rpid: textual_id(r, 0)?,
            mid: textual_id(r, 1)?,
            name: r.get(2)?,
            video: r.get(3)?,
            title: r.get(4)?,
            body: r.get(5)?,
            posted: r.get(6)?,
            class: detector::from_tag(&r.get::<_, String>(7)?),
            rules: json_list(r, 8)?,
            keywords: json_list(r, 9)?,
            reason: r.get(10)?,
            detected: r.get(11)?,
            block_state: match r.get::<_, String>(12)?.as_str() {
                "blocked" => BlockState::Blocked,
                "unblocked" => BlockState::Unblocked,
                _ => BlockState::Unknown,
            },
            protection: match r.get::<_, String>(13)?.as_str() {
                "self" => Some(ProtectionState::SelfAccount),
                "follow" => Some(ProtectionState::Follow),
                "manual" => Some(ProtectionState::Manual),
                "protected" => Some(ProtectionState::Protected),
                _ => None,
            },
            rule_version: r.get(14)?,
            stale: r.get(15)?,
            score: r.get(16)?,
            filter_hit: r.get(17)?,
        }),
        View::Candidate => ListRow::Candidate(CandidateRow {
            mid: textual_id(r, 0)?,
            name: r.get(1)?,
            face: r.get(2)?,
            detected: r.get(3)?,
            hits: r.get(4)?,
            videos: r.get(5)?,
            score: r.get(6)?,
            review_rpid: optional_id(r, 7)?,
            signature: r.get(8)?,
            level: r.get(9)?,
            verify: r.get(10)?,
            vip: r.get(11)?,
            review: match r.get::<_, String>(12)?.as_str() {
                "false_positive" => Some(ReviewKind::FalsePositive),
                "ignore" => Some(ReviewKind::Ignore),
                _ => None,
            },
        }),
        View::Black => ListRow::Black(BlackRow {
            mid: textual_id(r, 0)?,
            name: r.get(1)?,
            face: r.get(2)?,
            since: Some(r.get::<_, i64>(3)?).filter(|x| *x > 0),
            video: r.get(4)?,
            body: r.get(5)?,
            reason: r.get(6)?,
            rpid: optional_id(r, 7)?,
            retained: r.get(8)?,
        }),
        View::Follow => ListRow::Follow(FollowRow {
            mid: textual_id(r, 0)?,
            name: r.get(1)?,
            face: r.get(2)?,
            followed: r.get(3)?,
            synced: r.get(4)?,
        }),
        View::Manual => ListRow::Manual(ManualRow {
            mid: textual_id(r, 0)?,
            name: r.get(1)?,
            note: r.get(2)?,
            created: r.get(3)?,
        }),
        View::Protection => ListRow::Protection(ProtectionRow {
            mid: textual_id(r, 0)?,
            name: r.get(1)?,
            kind: if r.get::<_, String>(2)? == "unfollow" {
                ProtectionKind::Unfollow
            } else {
                ProtectionKind::Unblock
            },
            until: r.get(3)?,
        }),
        View::Logs => ListRow::Log(OperationLog {
            id: r.get(0)?,
            action: r.get(1)?,
            detail: r.get(2)?,
            time: r.get(3)?,
        }),
        View::Actions => ListRow::Action(AccountAction {
            id: r.get(0)?,
            mid: textual_id(r, 1)?,
            name: r.get(2)?,
            action: if r.get::<_, String>(3)? == "block" {
                RelationshipOp::Block
            } else {
                RelationshipOp::Unblock
            },
            status: action_status(&r.get::<_, String>(4)?),
            detail: r.get(5)?,
            time: r.get(6)?,
            automatic: r.get(7)?,
        }),
    })
}
pub(crate) fn list(
    db: &Connection,
    owner: i64,
    query: ListFilter,
    page: u32,
) -> Result<Page<ListRow>> {
    let q = Listing::new(db, owner, query)?;
    let total = db
        .query_row(
            &format!("SELECT count(*) FROM ({})", q.select),
            params_from_iter(q.args.iter()),
            |r| r.get(0),
        )
        .storage()?;
    let page = page.min(100000);
    let mut st = db
        .prepare(&format!(
            "{} ORDER BY {} LIMIT 50 OFFSET {}",
            q.select,
            q.order,
            u64::from(page) * 50
        ))
        .storage()?;
    let items = st
        .query_map(params_from_iter(q.args.iter()), |r| row(q.view, r))
        .storage()?
        .collect::<rusqlite::Result<_>>()
        .storage()?;
    Ok(Page {
        items,
        total,
        index: page,
    })
}
pub(crate) fn select(db: &Connection, owner: i64, filter: ListFilter) -> Result<Vec<Mid>> {
    let q = Listing::new(db, owner, filter)?;
    let condition = match q.view {
        View::Detection => "WHERE stale=0 AND protection='' AND block_state<>'blocked'",
        View::Protection => "WHERE kind='unblock'",
        _ => "",
    };
    let order = match q.view {
        View::Candidate => "detected DESC,CAST(mid AS INTEGER)",
        View::Black => "since DESC,CAST(mid AS INTEGER)",
        View::Detection => "mid",
        _ => "CAST(mid AS INTEGER)",
    };
    let mut st = db
        .prepare(&format!(
            "SELECT DISTINCT mid FROM ({}) {condition} ORDER BY {order}",
            q.select
        ))
        .storage()?;
    st.query_map(params_from_iter(q.args.iter()), |r| textual_id(r, 0))
        .storage()?
        .collect::<rusqlite::Result<_>>()
        .storage()
}
pub(crate) fn parse_ids(input: &str) -> Result<Vec<Mid>> {
    let input = input.trim().trim_start_matches('\u{feff}').trim();
    if input.len() > 128 << 10 {
        return Err(error(ErrorKind::InvalidInput, "导入文本过大"));
    }
    let parse = |v: &str| -> Option<i64> {
        let v = v.trim();
        let candidate = if v.contains("space.bilibili.com/") {
            let url = url::Url::parse(&if v.contains("://") {
                v.to_owned()
            } else {
                format!("https://{v}")
            })
            .ok()?;
            if url.host_str() != Some("space.bilibili.com") {
                return None;
            }
            return url
                .path_segments()?
                .next()?
                .parse::<i64>()
                .ok()
                .filter(|x| *x > 0);
        } else {
            v
        };
        candidate.parse::<i64>().ok().filter(|x| *x > 0)
    };
    let mut ids = BTreeSet::new();
    let invalid = || error(ErrorKind::InvalidInput, "请输入有效 UID 或 B 站主页地址");
    if input.starts_with('[') {
        let entries: Vec<Value> = serde_json::from_str(input).map_err(|_| invalid())?;
        for entry in &entries {
            let v = if entry.is_object() {
                entry
                    .get("mid")
                    .or_else(|| entry.get("uid"))
                    .ok_or_else(invalid)?
            } else {
                entry
            };
            ids.insert(
                v.as_i64()
                    .filter(|x| *x > 0)
                    .or_else(|| parse(v.as_str()?))
                    .ok_or_else(invalid)?,
            );
        }
    } else {
        let mut csv = csv::Reader::from_reader(input.as_bytes());
        let column = csv.headers().ok().and_then(|h| {
            h.iter()
                .position(|k| matches!(k.trim().to_ascii_lowercase().as_str(), "mid" | "uid"))
        });
        if let Some(column) = column {
            for record in csv.records() {
                let record = record.map_err(|_| invalid())?;
                ids.insert(parse(record.get(column).ok_or_else(invalid)?).ok_or_else(invalid)?);
            }
        } else {
            for word in input
                .split(|c: char| c.is_whitespace() || ",，;；".contains(c))
                .filter(|s| !s.is_empty())
            {
                ids.insert(parse(word).ok_or_else(invalid)?);
            }
        }
    }
    if ids.is_empty() || ids.len() > 2000 {
        return Err(error(ErrorKind::InvalidInput, "可导入 1 至 2000 个账号"));
    }
    Ok(ids.into_iter().collect())
}
pub(crate) fn import_selection(
    db: &Connection,
    owner: i64,
    view: ImportView,
    input: &str,
) -> Result<Vec<Mid>> {
    let ids = parse_ids(input)?;
    match view {
        ImportView::Black => Ok(ids.into_iter().filter(|id| *id != owner).collect()),
        ImportView::Candidates => {
            let mut args = pending(owner);
            args.push(serde_json::to_string(&ids).storage()?.into());
            let mut st=db.prepare(&format!("SELECT mid FROM blacklist_candidates c WHERE {PENDING} AND mid IN (SELECT value FROM json_each(?)) ORDER BY mid")).storage()?;
            st.query_map(params_from_iter(args), |r| r.get(0))
                .storage()?
                .collect::<rusqlite::Result<_>>()
                .storage()
        }
        ImportView::Detections => {
            let mut st=db.prepare("SELECT DISTINCT c.mid FROM comments c JOIN detection_meta d USING(rpid) WHERE d.version=(SELECT max(id) FROM detection_versions) AND c.mid IN (SELECT value FROM json_each(?1)) AND c.mid<>?2
            AND NOT EXISTS(SELECT 1 FROM remote_blacklist WHERE owner=?2 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=?2 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=?2 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM unblock_protection WHERE owner=?2 AND mid=c.mid AND until>?3) ORDER BY c.mid").storage()?;
            st.query_map(
                params![serde_json::to_string(&ids).storage()?, owner, now()],
                |r| r.get(0),
            )
            .storage()?
            .collect::<rusqlite::Result<_>>()
            .storage()
        }
    }
}
pub(crate) fn export(
    db: &Connection,
    owner: i64,
    query: ExportFilter,
    format: ExportFormat,
    path: PathBuf,
    cancel: &Cancel,
) -> Result<ExportSummary> {
    let (filter, columns) = match query {
        ExportFilter::Candidates {
            q,
            reviewed,
            sort_by_score,
        } => (
            ListFilter::Candidates {
                q,
                reviewed,
                sort_by_score,
            },
            "mid,name,score,hits,videos,signature,level,verify,vip,detected,review",
        ),
        ExportFilter::Black {
            q,
            retained,
            oldest_first,
        } => (
            ListFilter::Black {
                q,
                retained,
                oldest_first,
            },
            "mid,name,since,retained,bvid,rpid,body,reason",
        ),
        ExportFilter::Manual { q } => (ListFilter::Manual { q }, "mid,name,note,created"),
        ExportFilter::Detections(q) => (
            ListFilter::Detections(q),
            "mid,name,bvid,rpid,body,posted,class,score,rules,keywords,reason,block_state,protection,rule_version,detected",
        ),
    };
    let query = Listing::new(db, owner, filter)?;
    let sql = if format == ExportFormat::Uid {
        format!("SELECT DISTINCT mid FROM ({}) ORDER BY mid", query.select)
    } else {
        format!(
            "SELECT {columns} FROM ({}) ORDER BY {}",
            query.select, query.order
        )
    };
    let mut statement = db.prepare(&sql).storage()?;
    let mut rows = statement.query(params_from_iter(query.args)).storage()?;
    let cols: Vec<_> = columns.split(',').collect();
    let count = atomic_file(&path, cancel, |writer| {
        let mut count = 0;
        match format {
            ExportFormat::Uid => {
                while let Some(row) = rows.next().storage()? {
                    check_cancel(cancel)?;
                    writeln!(writer, "{}", row.get::<_, String>(0).storage()?).io()?;
                    count += 1;
                }
            }
            ExportFormat::Json => {
                write!(writer, "[").io()?;
                while let Some(row) = rows.next().storage()? {
                    check_cancel(cancel)?;
                    if count > 0 {
                        write!(writer, ",").io()?;
                    }
                    let mut object = serde_json::Map::new();
                    for (i, col) in cols.iter().enumerate() {
                        let v = match row.get_ref(i).storage()? {
                            ValueRef::Null => Value::Null,
                            ValueRef::Integer(v) => json!(v),
                            ValueRef::Real(v) => json!(v),
                            ValueRef::Text(v) => json!(String::from_utf8_lossy(v)),
                            ValueRef::Blob(_) => Value::Null,
                        };
                        object.insert((*col).into(), v);
                    }
                    serde_json::to_writer(&mut *writer, &object).io()?;
                    count += 1;
                }
                writeln!(writer, "]").io()?;
            }
            ExportFormat::Csv => {
                writer.write_all(b"\xef\xbb\xbf").io()?;
                let mut csv = csv::Writer::from_writer(writer);
                csv.write_record(&cols).io()?;
                while let Some(row) = rows.next().storage()? {
                    check_cancel(cancel)?;
                    let mut fields = Vec::with_capacity(cols.len());
                    for i in 0..cols.len() {
                        fields.push(match row.get_ref(i).storage()? {
                            ValueRef::Null | ValueRef::Blob(_) => String::new(),
                            ValueRef::Integer(v) => v.to_string(),
                            ValueRef::Real(v) => v.to_string(),
                            ValueRef::Text(v) => {
                                let s = String::from_utf8_lossy(v);
                                if s.starts_with(['\t', '\r', '\n'])
                                    || s.trim_start().starts_with(['=', '+', '-', '@'])
                                {
                                    format!("'{s}")
                                } else {
                                    s.into_owned()
                                }
                            }
                        });
                    }
                    csv.write_record(fields).io()?;
                    count += 1;
                }
                csv.flush().io()?;
            }
        }
        Ok(count)
    })?;
    Ok(ExportSummary { rows: count, path })
}
pub(crate) fn annotations(
    db: &Connection,
    path: PathBuf,
    cancel: &Cancel,
) -> Result<ExportSummary> {
    let mut st = db
        .prepare("SELECT sample,label,annotated FROM detection_annotations ORDER BY id")
        .storage()?;
    let mut rows = st.query([]).storage()?;
    let count = atomic_file(&path, cancel, |w| {
        let mut count = 0;
        while let Some(r) = rows.next().storage()? {
            check_cancel(cancel)?;
            let mut value: Value =
                serde_json::from_str(&r.get::<_, String>(0).storage()?).storage()?;
            value["label"] = json!(r.get::<_, String>(1).storage()?);
            value["source"] = json!("local-review");
            value["annotated"] = json!(r.get::<_, i64>(2).storage()?);
            serde_json::to_writer(&mut *w, &value).io()?;
            writeln!(w).io()?;
            count += 1;
        }
        Ok(count)
    })?;
    Ok(ExportSummary { rows: count, path })
}
