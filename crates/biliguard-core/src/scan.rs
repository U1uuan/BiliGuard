use crate::{
    Core,
    bili::{self, Query},
    detection_store, detector, lists,
    storage::{self, Context, audit, check_cancel, error, get, now, number, put},
};
use biliguard_contract::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};
use url::Url;

static BV: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^BV[0-9a-zA-Z]{10}$").unwrap());
static AV: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)^(?:av)?([0-9]{1,18})$").unwrap());
static SHARE_LINK: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"https?://[^\s\x{3000}<>，。！？；、【】（）]+").unwrap());
static SHARE_ID: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?-u:\b)(?:BV[0-9a-zA-Z]{10}|[aA][vV][0-9]{1,18})(?-u:\b)").unwrap()
});

pub(crate) fn video_key(input: &str) -> Option<Query> {
    let parsed;
    let value = if input.contains("://") {
        parsed = Url::parse(input).ok()?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !matches!(
                parsed.host_str(),
                Some("www.bilibili.com" | "bilibili.com" | "m.bilibili.com")
            )
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return None;
        }
        parsed.path().strip_prefix("/video/")?.trim_end_matches('/')
    } else {
        input
    };
    if BV.is_match(value) {
        return Some(Query::from([("bvid", value.into())]));
    }
    AV.captures(value)
        .map(|c| Query::from([("aid", c[1].into())]))
}
fn uploader(input: &str) -> Result<Mid> {
    match lists::parse_ids(input)?.as_slice() {
        [uid] => Ok(*uid),
        _ => Err(error(
            ErrorKind::InvalidInput,
            "请输入一个 UP 主 UID 或主页地址",
        )),
    }
}
pub(crate) fn parse_video(v: &Value) -> Option<MediaTarget> {
    let aid = bili::id(&v["aid"]).filter(|i| *i > 0)?;
    let bvid = v["bvid"].as_str().filter(|s| BV.is_match(s))?;
    let title = bili::string(&v["title"])
        .replace("<em class=\"keyword\">", "")
        .replace("</em>", "");
    let mid = bili::id(&v["owner"]["mid"])
        .or_else(|| bili::id(&v["mid"]))
        .unwrap_or(0);
    let uploader = v["owner"]["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| v["author"].as_str())
        .map(str::to_owned);
    Some(MediaTarget {
        aid,
        bvid_or_dynamic_label: bvid.into(),
        title,
        mid,
        published: bili::id(&v["pubdate"])
            .or_else(|| bili::id(&v["created"]))
            .unwrap_or(0),
        expected: bili::id(&v["stat"]["reply"]).unwrap_or(0).max(0) as u64,
        uploader,
        scanned: false,
        dynamic: None,
    })
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(crate) fn media_json(t: &MediaTarget) -> Value {
    json!({"aid":t.aid.to_string(),"bvid":t.bvid_or_dynamic_label,"title":t.title,"mid":t.mid.to_string(),"published":t.published,
        "expected":t.expected,"uploader":t.uploader,"comment_oid":t.dynamic.as_ref().map(|d|d.comment_oid.to_string()).unwrap_or_default(),
        "comment_type":t.dynamic.as_ref().map(|d|d.comment_type).unwrap_or(0)})
}
fn load_media(v: &Value) -> Option<MediaTarget> {
    let aid = bili::id(&v["aid"])?;
    let dynamic = if aid < 0 {
        Some(DynamicTarget {
            comment_oid: bili::id(&v["comment_oid"])?,
            comment_type: bili::id(&v["comment_type"])? as i32,
        })
    } else {
        None
    };
    Some(MediaTarget {
        aid,
        bvid_or_dynamic_label: bili::string(&v["bvid"]),
        title: bili::string(&v["title"]),
        mid: bili::id(&v["mid"])?,
        published: bili::id(&v["published"]).unwrap_or(0),
        expected: v["expected"].as_u64().unwrap_or(0),
        uploader: v["uploader"].as_str().map(str::to_owned),
        scanned: false,
        dynamic,
    })
}
fn status(value: &str) -> ScanStatus {
    match value {
        "queued" => ScanStatus::Queued,
        "running" => ScanStatus::Running,
        "paused" => ScanStatus::Paused,
        "done" => ScanStatus::Done,
        "removed" => ScanStatus::Removed,
        _ => ScanStatus::Failed,
    }
}
const SCAN_ROWS: &str =
    "SELECT t.id,t.aid,v.bvid,v.title,t.status,t.error,t.updated,t.primary_done,t.origin,
 (SELECT count(*) FROM comments c WHERE c.aid=t.aid AND root=0),
 (SELECT count(*) FROM comments c WHERE c.aid=t.aid AND root<>0),
 (SELECT count(*) FROM scan_threads s WHERE s.task=t.id AND done=1),
 (SELECT count(*) FROM scan_threads s WHERE s.task=t.id),
 (SELECT coalesce(sum(missing),0) FROM scan_threads s WHERE s.task=t.id AND s.done=1),
 max(t.expected,v.expected) FROM scan_tasks t JOIN videos v USING(aid)";
pub(crate) fn rows(db: &Connection, completed: Option<u32>) -> Result<Page<ScanRow>> {
    let (sql, index) = if let Some(page) = completed {
        let n = page.min(100000);
        (
            format!(
                "{SCAN_ROWS} WHERE t.status='done' ORDER BY t.updated DESC,t.id DESC LIMIT 50 OFFSET {}",
                n * 50
            ),
            n,
        )
    } else {
        (
            format!(
                "{SCAN_ROWS} WHERE t.status IN ('queued','running','paused','failed') ORDER BY t.id DESC LIMIT 200"
            ),
            0,
        )
    };
    let mut st = db.prepare(&sql).storage()?;
    let items: Vec<_> = st
        .query_map([], |r| {
            Ok(ScanRow {
                id: r.get(0)?,
                aid: r.get(1)?,
                bvid_or_dynamic_label: r.get(2)?,
                title: r.get(3)?,
                status: status(&r.get::<_, String>(4)?),
                error: Some(r.get::<_, String>(5)?).filter(|s| !s.is_empty()),
                updated: r.get(6)?,
                primary_done: r.get(7)?,
                origin: match r.get::<_, String>(8)?.as_str() {
                    "ranking" => ScanOrigin::Ranking,
                    "tracking" => ScanOrigin::Tracking,
                    _ => ScanOrigin::Manual,
                },
                primary_count: r.get(9)?,
                secondary_count: r.get(10)?,
                threads_done: r.get(11)?,
                threads: r.get(12)?,
                missing_replies: r.get(13)?,
                expected: r.get(14)?,
            })
        })
        .storage()?
        .collect::<rusqlite::Result<_>>()
        .storage()?;
    let total = if completed.is_some() {
        db.query_row(
            "SELECT count(*) FROM scan_tasks WHERE status='done'",
            [],
            |r| r.get(0),
        )
        .storage()?
    } else {
        items.len() as u64
    };
    Ok(Page {
        items,
        total,
        index,
    })
}
fn clear(db: &Connection, id: i64) -> Result<()> {
    for q in [
        "DELETE FROM scan_threads WHERE task=?1",
        "DELETE FROM scan_cursors WHERE task=?1",
        "UPDATE scan_tasks SET cursor='',primary_done=0,expected=0 WHERE id=?1",
    ] {
        db.execute(q, [id]).storage()?;
    }
    Ok(())
}
pub(crate) fn queue(db: &Connection, targets: Vec<MediaTarget>, origin: &str) -> Result<u64> {
    if origin == "manual" && !(1..=50).contains(&targets.len()) {
        return Err(error(ErrorKind::InvalidInput, "每次可入队 1 至 50 项"));
    }
    let mut n = 0;
    for t in targets {
        let valid = if let Some(d) = &t.dynamic {
            t.aid < 0
                && t.aid != i64::MIN
                && t.bvid_or_dynamic_label == format!("动态 {}", -t.aid)
                && d.comment_oid > 0
                && matches!(d.comment_type, 11 | 17)
        } else {
            t.aid > 0 && BV.is_match(&t.bvid_or_dynamic_label)
        };
        if !valid || t.title.len() > 1000 || t.expected > i64::MAX as u64 {
            return Err(error(ErrorKind::InvalidInput, "待扫描条目参数无效"));
        }
        db.execute("INSERT INTO videos VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(aid) DO UPDATE SET bvid=excluded.bvid,title=excluded.title,mid=excluded.mid,published=excluded.published,expected=excluded.expected",
            params![t.aid,t.bvid_or_dynamic_label,t.title,t.mid,t.published,t.expected]).storage()?;
        if let Some(d) = t.dynamic {
            db.execute("INSERT INTO dynamic_targets VALUES(?1,?2,?3) ON CONFLICT(aid) DO UPDATE SET oid=excluded.oid,comment_type=excluded.comment_type
                WHERE NOT EXISTS(SELECT 1 FROM scan_tasks WHERE aid=excluded.aid AND status='running')",params![t.aid,d.comment_oid,d.comment_type]).storage()?;
        }
        if origin == "manual"
            && let Some(id) = db
                .query_row(
                    "SELECT id FROM scan_tasks WHERE aid=?1 AND status='done'",
                    [t.aid],
                    |r| r.get(0),
                )
                .optional()
                .storage()?
        {
            clear(db, id)?;
        }
        n+=db.execute("INSERT INTO scan_tasks(aid,status,updated,origin) VALUES(?1,'queued',?2,?3)
            ON CONFLICT(aid) DO UPDATE SET status='queued',error='',updated=excluded.updated,origin=excluded.origin
            WHERE scan_tasks.status IN ('removed','done') AND excluded.origin='manual'",params![t.aid,now(),origin]).storage()?;
    }
    if n > 0 {
        audit(db, "加入扫描队列", &format!("{origin} {n}"))?;
    }
    Ok(n as u64)
}
pub(crate) fn change(db: &mut Connection, id: i64, op: ScanOp) -> Result<()> {
    let tx = db.transaction().storage()?;
    let current: String = tx
        .query_row("SELECT status FROM scan_tasks WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()
        .storage()?
        .ok_or_else(|| error(ErrorKind::NotFound, "任务不存在"))?;
    let next = match op {
        ScanOp::Pause if matches!(current.as_str(), "running" | "queued") => "paused",
        ScanOp::Resume if matches!(current.as_str(), "paused" | "failed") => "queued",
        ScanOp::Rescan if current == "done" => {
            clear(&tx, id)?;
            "queued"
        }
        ScanOp::Remove if current != "removed" => {
            if current == "done" {
                clear(&tx, id)?;
            }
            "removed"
        }
        _ => return Err(error(ErrorKind::Conflict, "当前任务状态无法执行该操作")),
    };
    tx.execute("UPDATE scan_tasks SET status=?1,updated=?2,error='',origin=CASE WHEN ?1='queued' AND (coalesce((SELECT value FROM settings WHERE key='rank_scan'),'0')='0' OR ?4) THEN 'manual' ELSE origin END WHERE id=?3",
        params![next,now(),id,matches!(op,ScanOp::Rescan)]).storage()?;
    if matches!(op, ScanOp::Resume) {
        tx.execute("DELETE FROM settings WHERE key='scan_alert'", [])
            .storage()?;
    }
    audit(&tx, "更新扫描任务", &format!("{id} {next}"))?;
    tx.commit().storage()
}
pub(crate) fn bulk(db: &mut Connection, op: BulkScanOp) -> Result<Count> {
    let (next, states) = match op {
        BulkScanOp::Pause => ("paused", "('queued','running')"),
        BulkScanOp::Resume => ("queued", "('paused','failed')"),
        BulkScanOp::Clean => ("removed", "('queued','running','paused','failed')"),
    };
    let tx = db.transaction().storage()?;
    let n=tx.execute(&format!("UPDATE scan_tasks SET status=?1,updated=?2,error='',origin=CASE WHEN ?1='queued' THEN 'manual' ELSE origin END WHERE status IN {states}"),params![next,now()]).storage()?;
    if matches!(op, BulkScanOp::Resume) {
        tx.execute("DELETE FROM settings WHERE key='scan_alert'", [])
            .storage()?;
    }
    if !matches!(op, BulkScanOp::Clean) {
        put(&tx, "scan_hold", i64::from(matches!(op, BulkScanOp::Pause)))?;
    }
    audit(&tx, "批量更新扫描任务", &format!("{next} {n}"))?;
    tx.commit().storage()?;
    Ok(n as u64)
}
fn record(
    db: &Connection,
    aid: i64,
    root: i64,
    item: &Value,
    authors: &mut HashSet<i64>,
) -> Result<i64> {
    let member = &item["member"];
    let rid = matching_id(&[&item["rpid"], &item["rpid_str"]])?;
    let mid = matching_id(&[&item["mid"], &item["mid_str"], &member["mid"]])?;
    let claimed = matching_id(&[&item["root"], &item["root_str"]])?;
    if rid == 0 || mid == 0 || claimed != root {
        return Err(error(ErrorKind::Upstream, "评论 ID 或所属楼层异常"));
    }
    db.execute("INSERT INTO users VALUES(?1,?2,?3) ON CONFLICT(mid) DO UPDATE SET name=coalesce(nullif(excluded.name,''),users.name),face=coalesce(nullif(excluded.face,''),users.face)",
        params![mid,bili::string(&member["uname"]),bili::string(&member["avatar"])]).storage()?;
    db.execute("INSERT INTO user_profiles VALUES(?1,?2,?3) ON CONFLICT(mid) DO UPDATE SET signature=excluded.signature,updated=excluded.updated WHERE excluded.signature<>''",
        params![mid,bili::string(&member["sign"]),now()]).storage()?;
    let profile = [
        bili::id(&member["level_info"]["current_level"]),
        bili::id(&member["official_verify"]["type"]),
        bili::id(&member["vip"]["vipStatus"]),
    ];
    if profile.iter().any(Option::is_some) {
        db.execute("INSERT INTO detection_profiles VALUES(?1,?2,?3,?4) ON CONFLICT(mid) DO UPDATE SET level=coalesce(excluded.level,level),verify=coalesce(excluded.verify,verify),vip=coalesce(excluded.vip,vip)",params![mid,profile[0],profile[1],profile[2]]).storage()?;
    }
    let body = bili::string(&item["content"]["message"]);
    if db
        .execute(
            "INSERT OR IGNORE INTO comments VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                rid,
                aid,
                mid,
                root,
                body,
                detector::normalize(&body),
                bili::id(&item["ctime"]).unwrap_or(0)
            ],
        )
        .storage()?
        > 0
    {
        authors.insert(mid);
        if root != 0 {
            detector::index_callout(db, rid, aid, &body)?;
        }
    }
    Ok(rid)
}
fn matching_id(fields: &[&Value]) -> Result<i64> {
    let mut result = 0;
    for field in fields {
        if field.is_null() || field.as_str() == Some("") {
            continue;
        }
        let value = bili::id(field)
            .filter(|v| *v >= 0)
            .ok_or_else(bili::invalid_response)?;
        if value == 0 {
            continue;
        }
        if result != 0 && result != value {
            return Err(bili::invalid_response());
        }
        result = value;
    }
    Ok(result)
}

fn replies(v: Option<&Value>) -> Result<&[Value]> {
    match v {
        Some(Value::Array(rows)) => Ok(rows),
        Some(Value::Null) => Ok(&[]),
        _ => Err(error(ErrorKind::Upstream, "评论列表响应缺失或无效")),
    }
}
fn ensure_running(db: &Connection, id: i64, cancel: &Cancel) -> Result<()> {
    check_cancel(cancel)?;
    if !db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM scan_tasks WHERE id=?1 AND status='running')",
            [id],
            |r| r.get::<_, bool>(0),
        )
        .storage()?
    {
        return Err(bili::cancelled());
    }
    Ok(())
}

impl Core {
    async fn short_link(&self, mut url: Url, cancel: &Cancel) -> Result<Query> {
        if url.host_str() != Some("b23.tv")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(error(ErrorKind::InvalidInput, "短链格式无效"));
        }
        url.set_scheme("https")
            .map_err(|_| bili::invalid_response())?;
        url.set_query(None);
        url.set_fragment(None);
        let request = self.bili.client.get(url);
        let r = tokio::select! {biased; _=cancel.cancelled()=>return Err(bili::cancelled()),r=request.send()=>r.map_err(bili::network)?};
        if r.status().is_redirection()
            && let Some(link) = r
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .filter(|s| s.starts_with("https://"))
            && let Some(key) = video_key(link)
        {
            return Ok(key);
        }
        Err(error(ErrorKind::InvalidInput, "短链未直接指向 B 站视频"))
    }
    pub(crate) async fn videos(&self, query: VideoSearch, cancel: &Cancel) -> Result<VideoPage> {
        let text = query.query.trim();
        if text.chars().count() > 1000 {
            return Err(error(ErrorKind::InvalidInput, "搜索词过长"));
        }
        let page = query.page.clamp(1, 1000);
        let (c, wait) = self.client_state().await?;
        let mut direct = video_key(text);
        if direct.is_none() && query.uploader.is_none() {
            for hit in SHARE_LINK.find_iter(text).take(8) {
                let s = hit
                    .as_str()
                    .trim_end_matches([')', ']', '}', '"', ',', '.', '!', '?']);
                direct = video_key(s);
                if direct.is_none()
                    && let Ok(u) = Url::parse(s)
                    && u.host_str() == Some("b23.tv")
                {
                    direct = Some(self.short_link(u, cancel).await?);
                }
                if direct.is_some() {
                    break;
                }
            }
            if direct.is_none() {
                direct = SHARE_ID.find(text).and_then(|x| video_key(x.as_str()));
            }
        }
        let (mut items, pages) =
            if let Some(input) = query.uploader.as_deref().filter(|s| !s.trim().is_empty()) {
                let mut q = Query::from([
                    ("mid", uploader(input)?.to_string()),
                    ("pn", page.to_string()),
                    ("ps", "20".into()),
                    ("order", "pubdate".into()),
                ]);
                bili::sign(&mut q, &self.bili.identity(&c, wait, cancel).await?)?;
                let r = self
                    .bili
                    .read("/x/space/wbi/arc/search", q, &c, wait, cancel)
                    .await?;
                (
                    arr(&r["list"]["vlist"])
                        .iter()
                        .filter_map(parse_video)
                        .collect::<Vec<_>>(),
                    ((r["page"]["count"].as_u64().unwrap_or(0) + 19) / 20).max(1),
                )
            } else if let Some(q) = direct {
                let v = self
                    .bili
                    .read("/x/web-interface/view", q, &c, wait, cancel)
                    .await?;
                (parse_video(&v).into_iter().collect(), 1)
            } else if text.is_empty() {
                let r = self
                    .bili
                    .read(
                        "/x/web-interface/popular",
                        Query::from([("pn", page.to_string()), ("ps", "20".into())]),
                        &c,
                        wait,
                        cancel,
                    )
                    .await?;
                let v: Vec<_> = arr(&r["list"]).iter().filter_map(parse_video).collect();
                let pages = u64::from(page)
                    + u64::from(!v.is_empty() && r["no_more"].as_bool() != Some(true));
                (v, pages)
            } else {
                if text.contains("://") {
                    return Err(error(
                        ErrorKind::InvalidInput,
                        "请输入 B 站视频链接、分享文案、BV 号或 AV 号",
                    ));
                }
                let mut q = Query::from([
                    ("search_type", "video".into()),
                    ("keyword", text.into()),
                    ("page", page.to_string()),
                ]);
                bili::sign(&mut q, &self.bili.identity(&c, wait, cancel).await?)?;
                let r = self
                    .bili
                    .read("/x/web-interface/wbi/search/type", q, &c, wait, cancel)
                    .await?;
                (
                    arr(&r["result"]).iter().filter_map(parse_video).collect(),
                    r["numPages"].as_u64().unwrap_or(1).max(1),
                )
            };
        items = self.mark_scanned(items).await?;
        Ok(VideoPage {
            items,
            page,
            total_pages: pages.min(1000) as u32,
        })
    }
    pub(crate) async fn dynamics(
        &self,
        input: &str,
        cursor: Option<String>,
        cancel: &Cancel,
    ) -> Result<DynamicPage> {
        let mid = uploader(input)?;
        let offset = cursor.unwrap_or_default();
        if offset.len() > 150 {
            return Err(error(ErrorKind::InvalidInput, "动态游标过长"));
        }
        let (c, wait) = self.client_state().await?;
        let r = self
            .bili
            .read(
                "/x/polymer/web-dynamic/v1/feed/space",
                Query::from([
                    ("host_mid", mid.to_string()),
                    ("offset", offset.clone()),
                    ("platform", "web".into()),
                ]),
                &c,
                wait,
                cancel,
            )
            .await?;
        let items = arr(&r["items"])
            .iter()
            .filter_map(|item| {
                let modules = &item["modules"];
                let author = &modules["module_author"];
                if bili::id(&author["mid"]) != Some(mid) {
                    return None;
                }
                let id = bili::id(&item["id_str"]).filter(|v| *v > 0)?;
                let basic = &item["basic"];
                let oid = bili::id(&basic["rid_str"])
                    .filter(|v| *v > 0)
                    .or_else(|| bili::id(&basic["comment_id_str"]).filter(|v| *v > 0))?;
                let kind =
                    bili::id(&basic["comment_type"]).filter(|v| matches!(*v, 11 | 17))? as i32;
                let label = format!("动态 {id}");
                let raw = bili::string(&modules["module_dynamic"]["desc"]["text"]);
                let mut title = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                if title.is_empty() {
                    title = label.clone();
                }
                if title.chars().count() > 160 {
                    title = title.chars().take(160).collect::<String>() + "…";
                }
                Some(MediaTarget {
                    aid: -id,
                    bvid_or_dynamic_label: label,
                    title,
                    mid,
                    published: bili::id(&author["pub_ts"]).unwrap_or(0),
                    expected: modules["module_stat"]["comment"]["count"]
                        .as_u64()
                        .unwrap_or(0),
                    uploader: author["name"].as_str().map(str::to_owned),
                    scanned: false,
                    dynamic: Some(DynamicTarget {
                        comment_oid: oid,
                        comment_type: kind,
                    }),
                })
            })
            .collect();
        let next = r["offset"]
            .as_str()
            .filter(|s| {
                r["has_more"].as_bool() == Some(true)
                    && !s.is_empty()
                    && s.len() <= 150
                    && *s != offset
            })
            .map(str::to_owned);
        Ok(DynamicPage {
            items: self.mark_scanned(items).await?,
            next,
        })
    }
    async fn mark_scanned(&self, mut items: Vec<MediaTarget>) -> Result<Vec<MediaTarget>> {
        storage::db(&self.store,move|s|{
            let mut q=s.db.prepare("SELECT EXISTS(SELECT 1 FROM scan_tasks WHERE aid=?1 AND (status='done' OR primary_done=1 OR EXISTS(SELECT 1 FROM comments WHERE aid=?1)))").storage()?;
            for item in &mut items{item.scanned=q.query_row([item.aid],|r|r.get(0)).storage()?;}
            Ok(items)
        }).await
    }
    pub(crate) async fn scan(&self, id: i64, aid: i64, cancel: &Cancel) -> Result<()> {
        let (oid, kind, mut cursor, mut done) = storage::db(&self.store, move |s| {
            let (oid, kind) = if aid < 0 {
                s.db.query_row(
                    "SELECT oid,comment_type FROM dynamic_targets WHERE aid=?1",
                    [aid],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?)),
                )
                .storage()?
            } else {
                (aid, 1)
            };
            s.db.query_row(
                "SELECT cursor,primary_done FROM scan_tasks WHERE id=?1",
                [id],
                |r| Ok((oid, kind, r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
            )
            .storage()
        })
        .await?;
        let start_epoch = self.epoch.load(std::sync::atomic::Ordering::Acquire);
        let mut identity = None;
        while !done {
            check_cancel(cancel)?;
            let (c, wait) = self.client_state().await?;
            if start_epoch != self.epoch.load(std::sync::atomic::Ordering::Acquire) {
                return Err(error(
                    ErrorKind::AccountChanged,
                    "登录账号已变更，请继续扫描以刷新会话",
                ));
            }
            if identity
                .as_ref()
                .is_none_or(|(_, at): &(Value, tokio::time::Instant)| at.elapsed().as_secs() > 600)
            {
                identity = Some((
                    self.bili.identity(&c, wait, cancel).await?,
                    tokio::time::Instant::now(),
                ));
            }
            let mut q = Query::from([
                ("oid", oid.to_string()),
                ("type", kind.to_string()),
                ("mode", "2".into()),
                ("pagination_str", json!({"offset":cursor}).to_string()),
            ]);
            bili::sign(&mut q, &identity.as_ref().unwrap().0)?;
            let page = self
                .bili
                .read("/x/v2/reply/wbi/main", q, &c, wait, cancel)
                .await?;
            done = page["cursor"]["is_end"]
                .as_bool()
                .ok_or_else(bili::invalid_response)?;
            let next = bili::string(&page["cursor"]["pagination_reply"]["next_offset"]);
            let primary = replies(page.get("replies"))?;
            if !done && (next.is_empty() || next == cursor || primary.is_empty()) {
                return Err(error(ErrorKind::Upstream, "一级评论分页没有推进"));
            }
            let mut rows = primary.to_vec();
            rows.extend(arr(&page["top_replies"]).iter().cloned());
            rows.extend(
                ["upper", "admin", "vote"]
                    .iter()
                    .filter_map(|k| page["top"].get(k).filter(|v| v.is_object()).cloned()),
            );
            let total = page["cursor"]["all_count"].as_i64().unwrap_or(0).max(0);
            let old = std::mem::replace(&mut cursor, next.clone());
            let cancel = cancel.clone();
            storage::db(&self.store,move|s|{
                let tx=s.db.transaction().storage()?;
                ensure_running(&tx,id,&cancel)?;
                tx.execute("INSERT INTO scan_cursors VALUES(?1,?2)",params![id,old]).storage()?;
                let mut authors=HashSet::new();
                for item in &rows{
                    let root=record(&tx,aid,0,item,&mut authors)?;
                    let inline=if item.get("replies").is_some(){replies(item.get("replies"))?}else{&[]};
                    for reply in inline{record(&tx,aid,root,reply,&mut authors)?;}
                    let n=bili::id(&item["rcount"]).unwrap_or(0);
                    if n<0{return Err(bili::invalid_response());}
                    if n>0 || !inline.is_empty(){
                        tx.execute("INSERT INTO scan_threads(task,root,expected) VALUES(?1,?2,?3) ON CONFLICT(task,root) DO UPDATE SET expected=max(expected,excluded.expected)",params![id,root,n]).storage()?;
                    }
                }
                detection_store::rescore_scan_page(&tx,aid,authors)?;
                tx.execute("UPDATE scan_tasks SET cursor=?1,primary_done=?2,expected=max(expected,?3),updated=?4 WHERE id=?5",params![next,done,total,now(),id]).storage()?;
                audit(&tx,"保存一级评论断点",&format!("任务 {id}，本页 {} 条",rows.len()))?;
                check_cancel(&cancel)?;
                tx.commit().storage()
            }).await?;
        }
        loop {
            check_cancel(cancel)?;
            let thread=storage::db(&self.store,move|s|s.db.query_row("SELECT root,next_page FROM scan_threads WHERE task=?1 AND done=0 ORDER BY root LIMIT 1",[id],
                |r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional().storage()).await?;
            let Some((root, pn)) = thread else {
                return Ok(());
            };
            let (c, wait) = self.client_state().await?;
            if start_epoch != self.epoch.load(std::sync::atomic::Ordering::Acquire) {
                return Err(error(
                    ErrorKind::AccountChanged,
                    "登录账号已变更，请继续扫描",
                ));
            }
            let q = Query::from([
                ("oid", oid.to_string()),
                ("type", kind.to_string()),
                ("root", root.to_string()),
                ("pn", pn.to_string()),
                ("ps", "20".into()),
            ]);
            let page = self
                .bili
                .read("/x/v2/reply/reply", q, &c, wait, cancel)
                .await?;
            let replies = replies(page.get("replies"))?.to_vec();
            let count = bili::id(&page["page"]["count"])
                .filter(|v| *v >= 0)
                .ok_or_else(bili::invalid_response)?;
            let size = bili::id(&page["page"]["size"])
                .filter(|v| (1..=50).contains(v))
                .ok_or_else(bili::invalid_response)?;
            if bili::id(&page["page"]["num"]) != Some(pn) || replies.len() > size as usize {
                return Err(bili::invalid_response());
            }
            let complete = pn.saturating_mul(size) >= count;
            let cancel = cancel.clone();
            storage::db(&self.store,move|s|{
                let tx=s.db.transaction().storage()?;
                ensure_running(&tx,id,&cancel)?;
                let mut authors=HashSet::new();
                for v in &replies{record(&tx,aid,root,v,&mut authors)?;}
                detection_store::rescore_scan_page(&tx,aid,authors)?;
                let actual:i64=if complete{tx.query_row("SELECT count(*) FROM comments WHERE aid=?1 AND root=?2",params![aid,root],|r|r.get(0)).storage()?}else{count};
                tx.execute("UPDATE scan_threads SET next_page=?1,done=?2,expected=?3,missing=?4 WHERE task=?5 AND root=?6",params![pn+1,complete,count,(count-actual).max(0),id,root]).storage()?;
                audit(&tx,"保存二级评论断点",&format!("任务 {id}，楼层 {root}，第 {pn} 页"))?;
                check_cancel(&cancel)?;
                tx.commit().storage()
            }).await?;
        }
    }

    pub(crate) async fn poll_sources(&self) -> Result<()> {
        let (track, ranks, room) = storage::db(&self.store, |s| {
            Ok((tracking(&s.db)?, ranking(&s.db)?, slots(&s.db)?))
        })
        .await?;
        if room == 0 {
            return Ok(());
        }
        if let Some(mid) = track.uploader {
            let should_fetch = track.next.is_none_or(|v| v <= now());
            let items = if should_fetch {
                let mut items = Vec::new();
                let cancel = &self.stop;
                let result = async {
                    if matches!(track.mode, Some(TrackingMode::Videos | TrackingMode::Both)) {
                        items.extend(
                            self.videos(
                                VideoSearch {
                                    query: String::new(),
                                    page: 1,
                                    uploader: Some(mid.to_string()),
                                },
                                cancel,
                            )
                            .await?
                            .items,
                        );
                    }
                    if matches!(track.mode, Some(TrackingMode::Dynamic | TrackingMode::Both)) {
                        items.extend(self.dynamics(&mid.to_string(), None, cancel).await?.items);
                    }
                    Ok::<_, ServiceError>(items)
                }
                .await;
                Some(result)
            } else {
                None
            };
            self.enqueue_source("tracking", mid, items).await?;
        }
        if ranks.enabled && storage::db(&self.store, |s| slots(&s.db)).await? > 0 {
            let result = if ranks.next.is_none_or(|v| v <= now()) {
                let (c, wait) = self.client_state().await?;
                Some(
                    self.bili
                        .read(
                            "/x/web-interface/ranking/v2",
                            Query::from([
                                ("rid", ranks.region.to_string()),
                                ("type", "all".into()),
                            ]),
                            &c,
                            wait,
                            &self.stop,
                        )
                        .await
                        .map(|r| arr(&r["list"]).iter().filter_map(parse_video).collect()),
                )
            } else {
                None
            };
            self.enqueue_source("ranking", i64::from(ranks.region), result)
                .await?;
        }
        Ok(())
    }
    async fn enqueue_source(
        &self,
        origin: &'static str,
        source: i64,
        fetched: Option<Result<Vec<MediaTarget>>>,
    ) -> Result<()> {
        if let Some(Err(e)) = &fetched
            && e.kind == ErrorKind::PlatformLimited
        {
            self.pause_risk(e.message.clone()).await?;
        }
        storage::db(&self.store, move |s| {
            let tx = s.db.transaction().storage()?;
            let (prefix, active) = if origin == "tracking" {
                (
                    "track",
                    !get(&tx, "track_mode")?.unwrap_or_default().is_empty()
                        && number(&tx, "track_uid", 0)? == source,
                )
            } else {
                (
                    "rank",
                    number(&tx, "rank_scan", 0)? == 1 && number(&tx, "rank_region", 0)? == source,
                )
            };
            let room = slots(&tx)?;
            if !active || room == 0 {
                return Ok(());
            }
            let cache = format!("{prefix}_cache");
            let message = format!("{prefix}_message");
            let items = match fetched {
                Some(result) => {
                    put(&tx, &format!("{prefix}_next"), now() + 900)?;
                    match result {
                        Ok(v) => v,
                        Err(e) => {
                            put(&tx, &message, format!("获取失败：{}", e.message))?;
                            tx.commit().storage()?;
                            return Ok(());
                        }
                    }
                }
                None => match get(&tx, &cache)?.filter(|s| !s.is_empty()) {
                    None => return Ok(()),
                    Some(v) => serde_json::from_str::<Vec<Value>>(&v)
                        .storage()?
                        .iter()
                        .filter_map(load_media)
                        .collect(),
                },
            };
            let mut selected = Vec::new();
            let mut remainder = Vec::new();
            let mut seen = HashSet::new();
            for item in items {
                if !seen.insert(item.aid)
                    || tx
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM scan_tasks WHERE aid=?1)",
                            [item.aid],
                            |r| r.get::<_, bool>(0),
                        )
                        .storage()?
                {
                    continue;
                }
                if selected.len() < room as usize {
                    selected.push(item);
                } else {
                    remainder.push(media_json(&item));
                }
            }
            let added = queue(&tx, selected, origin)?;
            put(
                &tx,
                &message,
                if added > 0 {
                    format!("已加入 {added} 个扫描任务")
                } else {
                    "没有新的待扫描条目".into()
                },
            )?;
            put(
                &tx,
                &cache,
                if remainder.is_empty() {
                    String::new()
                } else {
                    json!(remainder).to_string()
                },
            )?;
            tx.commit().storage()
        })
        .await
    }
}

fn slots(db: &Connection) -> Result<i64> {
    if number(db, "scan_hold", 0)? != 0 || get(db, "scan_alert")?.is_some_and(|s| !s.is_empty()) {
        return Ok(0);
    }
    let (pending,automatic):(i64,bool)=db.query_row("SELECT count(*),coalesce(max(origin IN ('ranking','tracking')),0) FROM scan_tasks WHERE status IN ('queued','running')",[],|r|Ok((r.get(0)?,r.get(1)?))).storage()?;
    Ok(if automatic {
        0
    } else {
        (number(db, "workers", 2)?.clamp(1, 4) - pending).max(0)
    })
}
pub(crate) fn tracking(db: &Connection) -> Result<TrackingState> {
    let mode = match get(db, "track_mode")?.as_deref() {
        Some("videos") => Some(TrackingMode::Videos),
        Some("dynamic") => Some(TrackingMode::Dynamic),
        Some("both") => Some(TrackingMode::Both),
        _ => None,
    };
    Ok(TrackingState {
        uploader: Some(number(db, "track_uid", 0)?).filter(|n| *n > 0),
        mode,
        next: Some(number(db, "track_next", 0)?).filter(|n| *n > 0),
        message: get(db, "track_message")?.unwrap_or_default(),
    })
}
pub(crate) fn set_tracking(db: &mut Connection, change: TrackingChange) -> Result<TrackingState> {
    let (uid, mode) = match change {
        TrackingChange::Off => (String::new(), ""),
        TrackingChange::Track {
            uploader: input,
            mode,
        } => (
            uploader(&input)?.to_string(),
            match mode {
                TrackingMode::Videos => "videos",
                TrackingMode::Dynamic => "dynamic",
                TrackingMode::Both => "both",
            },
        ),
    };
    let tx = db.transaction().storage()?;
    tx.execute("UPDATE scan_tasks SET status='paused',updated=?1,error='' WHERE status='queued' AND origin='tracking'",[now()]).storage()?;
    for (k, v) in [
        ("track_uid", uid.as_str()),
        ("track_mode", mode),
        ("track_next", "0"),
        ("track_message", ""),
        ("track_cache", ""),
    ] {
        put(&tx, k, v)?;
    }
    audit(&tx, "设置 UP 主追扫", &format!("{uid} {mode}"))?;
    tx.commit().storage()?;
    tracking(db)
}
pub(crate) fn ranking(db: &Connection) -> Result<RankingState> {
    Ok(RankingState {
        enabled: number(db, "rank_scan", 0)? == 1,
        region: number(db, "rank_region", 0)?.clamp(0, 999) as u16,
        next: Some(number(db, "rank_next", 0)?).filter(|n| *n > 0),
        message: get(db, "rank_message")?.unwrap_or_default(),
    })
}
pub(crate) fn set_ranking(db: &mut Connection, change: RankingChange) -> Result<()> {
    if change.region.is_some_and(|r| r > 999) {
        return Err(error(ErrorKind::InvalidInput, "分区编号无效"));
    }
    let tx = db.transaction().storage()?;
    put(&tx, "rank_scan", i64::from(change.enabled))?;
    put(&tx, "rank_next", 0)?;
    put(
        &tx,
        "rank_message",
        if change.enabled {
            "等待获取排行榜"
        } else {
            "热门榜自动扫描已关闭"
        },
    )?;
    if let Some(r) = change.region {
        put(&tx, "rank_region", r)?;
        put(&tx, "rank_cache", "")?;
    }
    audit(&tx, "设置热门榜自动扫描", &change.enabled.to_string())?;
    tx.commit().storage()
}
