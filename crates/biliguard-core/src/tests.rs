use super::*;
use crate::storage;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "biliguard-core-test-{}",
            hex::encode(storage::random::<12>().unwrap())
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn at(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Remote {
    requests: Vec<String>,
    writes: Vec<(i64, i64)>,
    relations: BTreeMap<i64, i64>,
    login_polls: u32,
    refresh_error: bool,
    fail_page_once: bool,
    rank_limited: bool,
    full: bool,
}
struct Upstream {
    base: String,
    data: Arc<Mutex<Remote>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
#[derive(Default)]
struct Request {
    path: String,
    query: HashMap<String, String>,
    form: HashMap<String, String>,
}
struct Response {
    code: u16,
    headers: Vec<&'static str>,
    body: String,
}
impl Response {
    fn data(v: Value) -> Self {
        Self {
            code: 200,
            headers: Vec::new(),
            body: json!({"code":0,"data":v}).to_string(),
        }
    }
    fn error(code: i32) -> Self {
        Self {
            code: 200,
            headers: Vec::new(),
            body: json!({"code":code}).to_string(),
        }
    }
    fn cookie(v: Value, cookies: Vec<&'static str>) -> Self {
        Self {
            headers: cookies,
            ..Self::data(v)
        }
    }
}
impl Upstream {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let data = Arc::new(Mutex::new(Remote::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let state = data.clone();
        let quit = stop.clone();
        let thread = thread::spawn(move || {
            while !quit.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        if let Some(r) = read_request(&mut stream) {
                            let reply = route(&mut state.lock().unwrap(), r);
                            let headers = reply.headers.join("\r\n");
                            let output = format!(
                                "HTTP/1.1 {} Test\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}{}\r\n{}",
                                reply.code,
                                reply.body.len(),
                                if headers.is_empty() { "" } else { "\r\n" },
                                reply.body
                            );
                            let _ = stream.write_all(output.as_bytes());
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(e) => panic!("{e}"),
                }
            }
        });
        Self {
            base,
            data,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Upstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.take().unwrap().join().unwrap();
    }
}
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut raw = Vec::new();
    let mut buf = [0; 2048];
    let (start, len) = loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 || raw.len() > 30_000 {
            return None;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(i) = raw.windows(4).position(|v| v == b"\r\n\r\n") {
            let header = std::str::from_utf8(&raw[..i]).ok()?;
            let len = header
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            break (i + 4, len);
        }
    };
    while raw.len() < start + len {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let first = std::str::from_utf8(&raw[..start]).ok()?.lines().next()?;
    let path = first.split_ascii_whitespace().nth(1)?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    Some(Request {
        path: path.into(),
        query: url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect(),
        form: url::form_urlencoded::parse(&raw[start..start + len])
            .into_owned()
            .collect(),
    })
}
const ROOT: i64 = 9_007_199_254_741_123;
const INLINE: i64 = 9_007_199_254_741_124;
fn video(aid: i64) -> Value {
    let bvid = format!("BV{aid:010}");
    json!({"aid":aid,"bvid":bvid,"title":"节目","owner":{"mid":71,"name":"UP"},"stat":{"reply":3}})
}
fn comment(rpid: i64, root: i64, reply: i64) -> Value {
    json!({"rpid_str":rpid.to_string(),"root_str":root.to_string(),"mid_str":"100","rcount":reply,
        "member":{"mid":"100","uname":"大肥鱼","level_info":{"current_level":2}},"content":{"message":"本鲸给主人汇报"}})
}
fn route(remote: &mut Remote, r: Request) -> Response {
    remote.requests.push(r.path.clone());
    match r.path.as_str(){
        "/x/passport-login/web/qrcode/generate"=>Response::data(json!({"url":"https://passport.bilibili.com/synthetic","qrcode_key":"test-key"})),
        "/x/passport-login/web/qrcode/poll"=>{
            remote.login_polls+=1;
            match remote.login_polls{
                1=>Response::data(json!({"code":86101})),2=>Response::data(json!({"code":86090})),
                _=>Response::cookie(json!({"code":0,"refresh_token":"old-token"}),vec![
                    "Set-Cookie: SESSDATA=fake-session; Path=/","Set-Cookie: bili_jct=fake-csrf","Set-Cookie: DedeUserID=42"]),
            }
        }
        "/x/web-interface/nav"=>Response::data(json!({"isLogin":true,"mid":42,"uname":"测试账号","face":"https://i0.hdslb.com/a.png",
            "wbi_img":{"img_url":"https://i0.hdslb.com/abcdefghijklmnopqrstuvwxyz123456.png",
            "sub_url":"https://i0.hdslb.com/0123456789abcdefghijklmnopqrstuv.png"}})),
        "/x/passport-login/web/cookie/info"=>Response::data(json!({"refresh":true,"timestamp":123456789})),
        x if x.starts_with("/correspond/1/")=>Response{body:r#"<div id="1-name">abcdef1234567890</div>"#.into(),..Response::data(Value::Null)},
        "/x/passport-login/web/cookie/refresh"=>{
            assert_eq!(r.form["refresh_csrf"],"abcdef1234567890");
            assert_eq!(r.form["refresh_token"],"old-token");
            Response::cookie(json!({"status":0,"refresh_token":"new-token"}),vec![
                "Set-Cookie: SESSDATA=new-session","Set-Cookie: bili_jct=new-csrf","Set-Cookie: DedeUserID=42"])
        }
        "/x/passport-login/web/confirm/refresh"=>{
            assert_eq!(r.form["refresh_token"],"old-token");
            if std::mem::take(&mut remote.refresh_error){Response::error(-503)}else{Response::data(Value::Null)}
        }
        "/x/relation/stat"=>Response::data(json!({"following":1})),
        "/x/relation/followings"=>Response::data(json!({"total":1,"list":[{"mid":103,"uname":"关注对象"}]})),
        "/x/relation/blacks"=>{
            let list:Vec<_>=remote.relations.iter().filter(|(_,v)|**v==128).map(|(&k,_)|json!({"mid":k,"uname":format!("用户{k}"),"mtime":k})).collect();
            Response::data(json!({"total":list.len(),"list":list}))
        }
        "/x/relation"=>{
            let mid=r.query["fid"].parse::<i64>().unwrap();
            Response::data(json!({"mid":mid,"attribute":remote.relations.get(&mid).copied().unwrap_or(0),"mtime":0}))
        }
        "/x/relation/modify"=>{
            let mid=r.form["fid"].parse::<i64>().unwrap();
            let target=if r.form["act"]=="5"{128}else{0};
            remote.writes.push((mid,target));
            if mid==300 && target==128 && remote.full{return Response::error(22008);}
            if target==0 {remote.full=false;}
            remote.relations.insert(mid,target);
            Response::data(Value::Null)
        }
        "/x/web-interface/view"=>Response::data(video(71)),
        "/x/web-interface/ranking/v2" if remote.rank_limited=>Response::error(-412),
        "/x/web-interface/ranking/v2"=>Response::data(json!({"list":[video(71)]})),
        "/x/space/wbi/arc/search"=>Response::data(json!({"list":{"vlist":[video(72)]},"page":{"count":1}})),
        "/x/polymer/web-dynamic/v1/feed/space"=>Response::data(json!({"items":[{
            "id_str":"88321122","basic":{"rid_str":"12790","comment_type":17},"modules":{"module_author":{"mid":"71","name":"UP"},"module_dynamic":{"desc":{"text":"新动态"}}}
        }],"has_more":true,"offset":"dynamic-next"})),
        "/x/v2/reply/wbi/main"=>{
            let cursor:Value=serde_json::from_str(&r.query["pagination_str"]).unwrap();
            assert!(r.query.contains_key("w_rid"));
            if cursor["offset"]=="checkpoint" && std::mem::take(&mut remote.fail_page_once){
                return Response::error(500);
            }
            if cursor["offset"]=="checkpoint"{
                Response::data(json!({"cursor":{"is_end":true,"all_count":3},"replies":[]}))
            }else{
                let mut root=comment(ROOT,0,2);
                root["replies"]=json!([comment(INLINE,ROOT,0)]);
                Response::data(json!({"cursor":{"is_end":false,"all_count":3,"pagination_reply":{"next_offset":"checkpoint"}},
                    "replies":[root],"top":{"upper":comment(ROOT,0,2)}}))
            }
        }
        "/x/v2/reply/reply"=>Response::data(json!({"page":{"num":1,"count":2,"size":20},"replies":[comment(INLINE,ROOT,0)]})),
        "/api/tags"=>Response{body:json!({"models":[{"name":"local:latest"},{"name":"remote:cloud","remote_host":"external"}]}).to_string(),..Response::data(Value::Null)},
        "/api/chat"=>Response{body:json!({"message":{"content":"{\"verdict\":\"human\",\"reason\":\"仅为示例\"}"}}).to_string(),..Response::data(Value::Null)},
        "/v1/models"=>Response{body:json!({"data":[{"id":"local"}]}).to_string(),..Response::data(Value::Null)},
        "/v1/chat/completions"=>Response{body:json!({"choices":[{"message":{"content":"{\"verdict\":\"unknown\",\"reason\":\"上下文不足\"}"}}]}).to_string(),..Response::data(Value::Null)},
        _=>Response{code:404,headers:Vec::new(),body:format!("unknown path: {}",r.path)},
    }
}
fn make_service(root: &Temp, remote: &Upstream) -> Service {
    let store = Store::open(root.at("data")).unwrap();
    put(&store.db, "interval_ms", 5).unwrap();
    let mut bili = Bili::new().unwrap();
    bili.test_origin = Some(remote.base.clone());
    bili.client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    Service::start_with(store, bili).unwrap()
}
async fn login(h: &Handle) -> AccountRef {
    let q = h.begin_login(Cancel::new()).await.unwrap();
    assert!(q.url.starts_with("https://passport.bilibili.com/"));
    let png = image::load_from_memory(&q.png).unwrap();
    assert_eq!((png.width(), png.height()), (256, 256));
    assert!((178..=180).contains(&(q.expires - now())));
    assert_eq!(
        h.poll_login(q.id, Cancel::new()).await.unwrap(),
        LoginStatus::Waiting
    );
    assert_eq!(
        h.poll_login(q.id, Cancel::new()).await.unwrap(),
        LoginStatus::Scanned
    );
    match h.poll_login(q.id, Cancel::new()).await.unwrap() {
        LoginStatus::Logged(owner) => owner,
        x => panic!("unexpected {x:?}"),
    }
}
async fn wait_until<T>(mut query: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = query().await {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for service state"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn state(core: &Core, id: i64) -> (String, String, bool) {
    db(&core.store, move |s| {
        s.db.query_row(
            "SELECT status,cursor,primary_done FROM scan_tasks WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .storage()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn qr_refresh_pending_confirm_and_graceful_shutdown() {
    let root = Temp::new();
    let remote = Upstream::start();
    let service = make_service(&root, &remote);
    let h = service.handle();
    let q = h.begin_login(Cancel::new()).await.unwrap();
    h.cancel_login(q.id).await.unwrap();
    assert_eq!(
        h.poll_login(q.id, Cancel::new()).await.unwrap(),
        LoginStatus::Expired
    );
    let owner = login(&h).await;
    h.sync(owner, SyncKind::Follow, Cancel::new())
        .await
        .unwrap();
    assert!(h.dashboard().await.unwrap().follow.complete);
    remote.data.lock().unwrap().refresh_error = true;
    assert!(service.core.renew().await.is_err());
    let next = service.core.session().await.unwrap().unwrap();
    assert_eq!(next.credential.session, "new-session");
    assert_eq!(next.credential.pending_confirm, "old-token");
    service.core.renew().await.unwrap();
    assert_eq!(
        remote
            .data
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|s| s.as_str() == "/x/passport-login/web/cookie/refresh")
            .count(),
        1
    );
    assert!(
        service
            .core
            .session()
            .await
            .unwrap()
            .unwrap()
            .credential
            .pending_confirm
            .is_empty()
    );
    assert_eq!(h.dashboard().await.unwrap().account.current, Some(owner));
    let mut events = h.subscribe_events();
    h.request_shutdown().await.unwrap();
    service.shutdown_requested().await;
    service.shutdown().await.unwrap();
    let mut stages = Vec::new();
    while let Ok(v) = events.try_recv() {
        if let BackendEvent::Lifecycle(v) = v.event {
            stages.push(v);
        }
    }
    assert_eq!(stages, [Lifecycle::Stopping, Lifecycle::Stopped]);
    assert_eq!(
        h.dashboard().await.unwrap_err().kind,
        ErrorKind::ShuttingDown
    );
    assert!(Store::open(root.at("data")).is_ok());
}

#[tokio::test]
async fn scans_resume_long_id_threads_and_rescan_from_start() {
    let root = Temp::new();
    let remote = Upstream::start();
    remote.data.lock().unwrap().fail_page_once = true;
    let service = make_service(&root, &remote);
    let h = service.handle();
    let selected = h
        .search_videos(
            VideoSearch {
                query: "av71".into(),
                page: 1,
                uploader: None,
            },
            Cancel::new(),
        )
        .await
        .unwrap()
        .items;
    h.queue_scans(selected).await.unwrap();
    wait_until(async || {
        let (status, cur, done) = state(&service.core, 1).await;
        (status == "failed").then(|| {
            assert_eq!(cur, "checkpoint");
            assert!(!done);
        })
    })
    .await;
    h.update_scan(1, ScanOp::Resume).await.unwrap();
    let completed =
        wait_until(async || h.completed_scans(0).await.unwrap().items.into_iter().next()).await;
    assert_eq!(
        (
            completed.primary_count,
            completed.secondary_count,
            completed.missing_replies
        ),
        (1, 1, 1)
    );
    assert_eq!(h.stored_comment(ROOT).await.unwrap().comment_id, Some(ROOT));
    assert_eq!(h.stored_comment(INLINE).await.unwrap().mid, Some(100));
    let detections = h
        .list(
            ListQuery {
                owner: None,
                filter: ListFilter::Detections(DetectionFilter::default()),
            },
            0,
        )
        .await
        .unwrap();
    assert_eq!(detections.total, 2);
    assert!(
        !h.detection_reasons(Some(100), false)
            .await
            .unwrap()
            .is_empty()
    );
    let run = h
        .begin_recheck(RecheckFilter {
            video: Some("av71".into()),
            mid: Some(100),
            mode: RecheckMode::All,
        })
        .await
        .unwrap();
    let preview = h.step_recheck(run.run.id).await.unwrap();
    assert_eq!(preview.run.processed, 2);
    assert_eq!(
        h.apply_recheck(run.run.id).await.unwrap().run.status,
        RecheckStatus::Applied
    );
    h.update_scan(1, ScanOp::Rescan).await.unwrap();
    let fresh = state(&service.core, 1).await;
    assert_eq!(fresh.0, "queued");
    assert!(fresh.1.is_empty() && !fresh.2);
    let completed =
        wait_until(async || h.completed_scans(0).await.unwrap().items.into_iter().next()).await;
    assert_eq!((completed.primary_count, completed.secondary_count), (1, 1));
    service.shutdown().await.unwrap();
}

#[tokio::test]
async fn scheduled_sources_prioritize_tracking_then_ranking() {
    let root = Temp::new();
    let remote = Upstream::start();
    let service = make_service(&root, &remote);
    let h = service.handle();
    h.set_tracking(TrackingChange::Track {
        uploader: "71".into(),
        mode: TrackingMode::Both,
    })
    .await
    .unwrap();
    h.set_ranking(RankingChange {
        enabled: true,
        region: Some(3),
    })
    .await
    .unwrap();
    service.core.poll_sources().await.unwrap();
    let origins = db(&service.core.store, |s| {
        let mut q =
            s.db.prepare("SELECT aid,origin FROM scan_tasks ORDER BY aid")
                .storage()?;
        q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .storage()?
            .collect::<rusqlite::Result<Vec<_>>>()
            .storage()
    })
    .await
    .unwrap();
    assert_eq!(
        origins,
        [
            (-88321122, "tracking".to_owned()),
            (72, "tracking".to_owned())
        ]
    );
    assert!(h.tracking().await.unwrap().next.unwrap() >= now() + 895);
    assert!(
        !remote
            .data
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|s| s == "/x/web-interface/ranking/v2")
    );
    h.bulk_scans(BulkScanOp::Clean).await.unwrap();
    h.set_tracking(TrackingChange::Off).await.unwrap();
    service.core.poll_sources().await.unwrap();
    assert!(h.dashboard().await.unwrap().ranking.next.unwrap() >= now() + 895);
    assert!(
        remote
            .data
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|s| s == "/x/web-interface/ranking/v2")
    );
    service.shutdown().await.unwrap();
}

#[tokio::test]
async fn relations_protect_rotate_and_cancel_with_progress() {
    let root = Temp::new();
    let remote = Upstream::start();
    let service = make_service(&root, &remote);
    let h = service.handle();
    let owner = login(&h).await;
    h.sync(owner, SyncKind::Follow, Cancel::new())
        .await
        .unwrap();
    h.set_protection(
        owner,
        104,
        ProtectionChange::AddManual {
            note: "保留".into(),
        },
    )
    .await
    .unwrap();
    let request = |mids| RelationshipRequest {
        batch_id: next_batch_id(),
        owner,
        mids,
        op: RelationshipOp::Block,
        confirmed: true,
        protect_after_unblock: false,
    };
    let guarded = h
        .relationships(request(vec![103, 104]), Cancel::new())
        .await
        .unwrap();
    assert_eq!(
        guarded.results.iter().map(|v| v.status).collect::<Vec<_>>(),
        [ActionStatus::Rejected; 2]
    );
    assert!(remote.data.lock().unwrap().writes.is_empty());
    {
        let mut upstream = remote.data.lock().unwrap();
        upstream.full = true;
        upstream.relations.extend([(199, 128), (200, 128)]);
    }
    h.sync(owner, SyncKind::Black, Cancel::new()).await.unwrap();
    h.set_retention(owner, vec![199], true).await.unwrap();
    db(&service.core.store, |s| put(&s.db, "black_rotation_42", 1))
        .await
        .unwrap();
    let mut events = h.subscribe_events();
    let result = h
        .relationships(request(vec![300]), Cancel::new())
        .await
        .unwrap();
    assert_eq!(result.results[0].status, ActionStatus::Verified);
    assert_eq!(
        remote.data.lock().unwrap().writes,
        [(300, 128), (200, 0), (300, 128)]
    );
    let seen = std::iter::from_fn(|| events.try_recv().ok()).any(
        |e| matches!(e.event,BackendEvent::BatchRelationFinished(r) if r.batch_id==result.batch_id),
    );
    assert!(seen);
    let mids: Vec<_> = (400..475).collect();
    let request = request(mids);
    let batch_id = request.batch_id;
    let cancel = Cancel::new();
    let token = cancel.clone();
    let other = h.clone();
    let runner = tokio::spawn(async move { other.relationships(request, token).await.unwrap() });
    loop {
        let e = tokio::time::timeout(Duration::from_secs(3), events.recv())
            .await
            .unwrap()
            .unwrap();
        if let BackendEvent::BatchRelationProgress(p) = e.event
            && p.batch_id == batch_id
        {
            assert_eq!(p.total, 75);
            assert_eq!(p.latest.status, ActionStatus::Verified);
            cancel.cancel();
            break;
        }
    }
    let r = runner.await.unwrap();
    assert_eq!(r.stop, Some(BatchStop::Cancelled));
    assert!(!r.remaining.is_empty());
    assert_eq!(
        remote
            .data
            .lock()
            .unwrap()
            .writes
            .iter()
            .filter(|(m, _)| *m >= 400)
            .count(),
        1
    );
    service.shutdown().await.unwrap();
}

#[tokio::test]
async fn exports_replace_atomically_and_model_config_survives_restart() {
    let root = Temp::new();
    let remote = Upstream::start();
    let service = make_service(&root, &remote);
    let h = service.handle();
    let owner = login(&h).await;
    h.import_manual(owner, "123 124".into(), " =SUM(4)".into())
        .await
        .unwrap();
    let query = || ExportQuery {
        owner: Some(owner),
        filter: ExportFilter::Manual { q: String::new() },
    };
    let csv = root.at("result.csv");
    fs::write(&csv, b"previous").unwrap();
    let cancelled = Cancel::new();
    cancelled.cancel();
    assert_eq!(
        h.export_list_to_file(query(), ExportFormat::Csv, csv.clone(), cancelled)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Cancelled
    );
    assert_eq!(fs::read(&csv).unwrap(), b"previous");
    assert_eq!(
        h.export_list_to_file(query(), ExportFormat::Csv, csv.clone(), Cancel::new())
            .await
            .unwrap()
            .rows,
        2
    );
    let body = fs::read(&csv).unwrap();
    assert!(body.starts_with(b"\xef\xbb\xbf"));
    assert!(String::from_utf8_lossy(&body).contains("' =SUM(4)"));
    let json = root.at("result.json");
    h.export_list_to_file(query(), ExportFormat::Json, json.clone(), Cancel::new())
        .await
        .unwrap();
    let entries: Value = serde_json::from_slice(&fs::read(json).unwrap()).unwrap();
    assert_eq!(entries[0]["mid"], "123");
    let uid = root.at("result.txt");
    h.export_list_to_file(query(), ExportFormat::Uid, uid.clone(), Cancel::new())
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(uid).unwrap(), "123\n124\n");
    h.annotate(detector::sample(&json!({"text":"普通评论"})), Label::Human)
        .await
        .unwrap();
    let annotations = root.at("annotations.jsonl");
    h.export_annotations_to_file(annotations.clone(), Cancel::new())
        .await
        .unwrap();
    let v: Value = serde_json::from_str(fs::read_to_string(annotations).unwrap().trim()).unwrap();
    assert_eq!(v["label"], "human");
    assert_eq!(v["source"], "local-review");
    let backup = h.create_backup().await.unwrap();
    let exported = root.at("export.sqlite");
    h.export_backup_to_file(backup.name, exported.clone())
        .await
        .unwrap();
    let file =
        Connection::open_with_flags(exported, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        file.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        h.export_backup_to_file("../biliguard.db".into(), root.at("invalid.sqlite"))
            .await
            .unwrap_err()
            .kind,
        ErrorKind::InvalidInput
    );
    let endpoint = ModelEndpoint {
        address: remote.base.clone(),
        provider: ModelProvider::Ollama,
    };
    assert_eq!(
        h.local_models(endpoint.clone(), Cancel::new())
            .await
            .unwrap(),
        ["local:latest"]
    );
    let offline = h
        .check_model(
            endpoint.clone(),
            "local".into(),
            "测试".into(),
            Cancel::new(),
        )
        .await
        .unwrap();
    assert!(matches!(offline.verdict, Label::Human));
    let openai = ModelEndpoint {
        provider: ModelProvider::OpenAiCompatible,
        ..endpoint.clone()
    };
    assert!(matches!(
        h.check_model(openai, "local".into(), "测试".into(), Cancel::new())
            .await
            .unwrap()
            .verdict,
        Label::Unknown
    ));
    h.set_local_model_config(LocalModelConfig {
        endpoint,
        model: "local".into(),
    })
    .await
    .unwrap();
    service.shutdown().await.unwrap();
    let opened = Store::open(root.at("data")).unwrap();
    assert_eq!(
        get(&opened.db, "local_model_name").unwrap().as_deref(),
        Some("local")
    );
}

#[test]
fn sqlite_v1_through_v7_migrate_recover_and_lock() {
    let root = Temp::new();
    for version in 1..=7 {
        let dir = root.at(&format!("v{version}"));
        fs::create_dir(&dir).unwrap();
        {
            let old = Connection::open(dir.join("biliguard.db")).unwrap();
            old.execute_batch(include_str!("../../../schema.sql"))
                .unwrap();
            if version >= 2 {
                old.execute_batch(
                    "ALTER TABLE scan_tasks ADD COLUMN origin TEXT NOT NULL DEFAULT 'manual';
                    ALTER TABLE scan_threads ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;",
                )
                .unwrap();
            }
            if version >= 3 {
                old.execute_batch("ALTER TABLE blacklist_candidates ADD COLUMN active INTEGER NOT NULL DEFAULT 1;").unwrap();
            }
            if version >= 5 {
                old.execute(
                    "INSERT INTO detection_versions(config,created) VALUES('{\"threshold\":60}',1)",
                    [],
                )
                .unwrap();
            }
            old.execute_batch("INSERT INTO videos VALUES(71,'BV0000000071','历史视频',42,1,3);
                INSERT INTO scan_tasks(id,aid,status,updated) VALUES(1,71,'running',1);
                INSERT INTO follow_sync_runs(owner,status,started) VALUES(42,'running',1);
                INSERT INTO account_actions(owner,mid,action,status,detail,time) VALUES(42,71,'block','pending','',1);
                INSERT INTO settings VALUES('automatic','1');").unwrap();
            old.pragma_update(None, "user_version", version).unwrap();
        }
        let migrated = Store::open(dir.clone()).unwrap();
        assert_eq!(
            migrated
                .db
                .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            7
        );
        assert_eq!(
            migrated
                .db
                .pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))
                .unwrap(),
            "wal"
        );
        for (pragma, want) in [
            ("synchronous", 2),
            ("foreign_keys", 1),
            ("busy_timeout", 5000),
        ] {
            assert_eq!(
                migrated
                    .db
                    .pragma_query_value(None, pragma, |r| r.get::<_, i64>(0))
                    .unwrap(),
                want
            );
        }
        let status=migrated.db.query_row("SELECT (SELECT status FROM scan_tasks),(SELECT status FROM follow_sync_runs),(SELECT status FROM account_actions)",[],|r|
            Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).unwrap();
        assert_eq!(status, ("queued".into(), "failed".into(), "unknown".into()));
        assert_eq!(number(&migrated.db, "automatic", -1).unwrap(), 0);
        let backups = storage::backups(&migrated).unwrap();
        assert_eq!(backups.len(), usize::from(version < 7));
        if let Some(b) = backups.first() {
            let backup = Connection::open_with_flags(
                dir.join("backups").join(&b.name),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            assert_eq!(
                backup
                    .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                    .unwrap(),
                version
            );
        }
        assert_eq!(
            Store::open(dir.clone()).err().unwrap().kind,
            ErrorKind::DataDirectoryInUse
        );
        drop(migrated);
        drop(Store::open(dir).unwrap());
    }
    let newer = root.at("v8");
    fs::create_dir(&newer).unwrap();
    let db = Connection::open(newer.join("biliguard.db")).unwrap();
    db.pragma_update(None, "user_version", 8).unwrap();
    drop(db);
    assert_eq!(
        Store::open(newer).err().unwrap().kind,
        ErrorKind::UnsupportedSchema
    );
}

#[test]
fn legacy_aes_gcm_vector_uses_decimal_uid_aad() {
    use aes_gcm::{
        Aes256Gcm, KeyInit, Nonce,
        aead::{Aead, Payload},
    };
    let data = Temp::new();
    let bytes: Vec<u8> = (0..32).collect();
    fs::write(data.at("session.key"), &bytes).unwrap();
    let mut store = Store::open(data.0.clone()).unwrap();
    // Independent AES-GCM vector for Go's offset-zero Seal(nonce, nonce, json, decimalMID).
    let golden=hex::decode("000102030405060708090a0b3c20857eb696ab74e363ada9dd8c1f0ce0afaa4795082c155709c7a93f2a53e0473294dec3a475f917dd528efbf54e1ac27b35c41ef499f80ba508353ab190888259b51287be4d047276904c9dea608d4fa8e54026063d0c9493f98f179edfe4b9957bdc862ea47ebc61bd3d3ebcef5b81559ded23adaf8dbe70").unwrap();
    store
        .db
        .execute(
            "INSERT INTO account_sessions VALUES(1,42,'旧会话','',?1)",
            [golden],
        )
        .unwrap();
    let session = store.session().unwrap().unwrap();
    assert_eq!(session.credential.session, "legacy-session");
    assert_eq!(session.credential.csrf, "legacy-csrf");
    assert_eq!(session.credential.refresh_token, "renew");
    assert_eq!(session.credential.pending_confirm, "old");
    store.save_session(&session, false).unwrap();
    let formatted: Vec<u8> = store
        .db
        .query_row("SELECT encrypted FROM account_sessions", [], |r| r.get(0))
        .unwrap();
    let vault = Aes256Gcm::new_from_slice(&bytes).unwrap();
    let clear = vault
        .decrypt(
            Nonce::from_slice(&formatted[..12]),
            Payload {
                msg: &formatted[12..],
                aad: b"42",
            },
        )
        .unwrap();
    assert_eq!(clear,br#"{"Session":"legacy-session","CSRF":"legacy-csrf","UID":"42","RefreshToken":"renew","PendingConfirm":"old"}"#);
    store
        .db
        .execute("UPDATE account_sessions SET owner=43", [])
        .unwrap();
    assert_eq!(
        store.session().err().unwrap().kind,
        ErrorKind::CorruptSession
    );
}

#[test]
fn maintenance_keeps_seven_automatic_backups_and_prunes_only_checkpoint_logs() {
    let root = Temp::new();
    let store = Store::open(root.0.clone()).unwrap();
    let dir = root.at("backups");
    fs::create_dir(&dir).unwrap();
    for i in 0..8 {
        let file = fs::File::create(dir.join(format!("automatic-20260101-00000{i}.123456789.db")))
            .unwrap();
        file.set_times(
            fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(90000 + i)),
        )
        .unwrap();
    }
    let manual = storage::backup(&store, false).unwrap();
    store.db.execute("WITH RECURSIVE rows(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM rows WHERE i<10001)
        INSERT INTO operation_logs(action,detail,time) SELECT '保存一级评论断点','合成',unixepoch() FROM rows",[]).unwrap();
    store.db.execute("INSERT INTO operation_logs(action,detail,time) VALUES('保存二级评论断点','过期',unixepoch()-31*86400),('必须保留','过期',unixepoch()-31*86400)",[]).unwrap();
    assert!(storage::maintain(&store).unwrap().is_some());
    let files = storage::backups(&store).unwrap();
    assert_eq!(
        files
            .iter()
            .filter(|f| matches!(f.kind, BackupKind::Automatic))
            .count(),
        7
    );
    assert!(files.iter().any(|f| f.name == manual.name));
    assert!(storage::maintain(&store).unwrap().is_none());
    assert_eq!(
        store
            .db
            .query_row(
                "SELECT count(*) FROM operation_logs WHERE action='保存一级评论断点'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        9999
    );
    assert_eq!(
        store
            .db
            .query_row(
                "SELECT count(*) FROM operation_logs WHERE action='必须保留'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn ranking_platform_limit_pauses_queue_and_emits_warning() {
    let root = Temp::new();
    let remote = Upstream::start();
    remote.data.lock().unwrap().rank_limited = true;
    let service = make_service(&root, &remote);
    let h = service.handle();
    let mut events = h.subscribe_events();
    h.set_ranking(RankingChange {
        enabled: true,
        region: Some(3),
    })
    .await
    .unwrap();
    service.core.poll_sources().await.unwrap();
    let snapshot = h.dashboard().await.unwrap();
    assert!(!snapshot.ranking.enabled);
    assert!(
        snapshot
            .scan_alert
            .as_deref()
            .is_some_and(|s| s.contains("-412"))
    );
    assert!(
        std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(
            e.event,
            BackendEvent::WarningChanged {
                kind: WarningKind::ScanPlatformLimit,
                current: Some(_)
            }
        ))
    );
    assert_eq!(
        h.fetch_avatar(
            "https://i0.hdslb.com.example.com/a.png".into(),
            Cancel::new()
        )
        .await
        .unwrap_err()
        .kind,
        ErrorKind::InvalidInput
    );
    service.shutdown().await.unwrap();
}

#[test]
#[ignore = "需要通过 BILIGUARD_LEGACY_CHECK_DB 指定仅供读取的旧数据库"]
fn actual_legacy_database_copy_migrates() {
    let source =
        PathBuf::from(std::env::var_os("BILIGUARD_LEGACY_CHECK_DB").expect("legacy database path"));
    let root = Temp::new();
    fs::copy(source, root.at("biliguard.db")).unwrap();
    let store = Store::open(root.0.clone()).unwrap();
    assert_eq!(
        store
            .db
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        7
    );
    assert_eq!(
        store
            .db
            .query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(detections::engine(&store.db).unwrap().rules.len(), 53);
}
