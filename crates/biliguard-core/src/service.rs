use crate::{
    bili::Bili,
    detection_store as detections, detector, lists, models, relations, scan,
    session::Challenge,
    storage::{
        self, Context, Credential, Session, SharedStore, Store, audit, db, error, get, now, number,
        put,
    },
};
use biliguard_contract::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::ops::Deref;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex as StdMutex, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Mutex, Notify, broadcast, watch},
    task::{JoinHandle, JoinSet},
    time::{self, Instant},
};

pub struct StartOptions {
    pub data_dir: PathBuf,
}

pub struct Service {
    core: Arc<Core>,
    worker: Option<JoinHandle<()>>,
}

pub(crate) struct Core {
    self_ref: Weak<Core>,
    stopping: AtomicBool,
    pub store: SharedStore,
    pub bili: Bili,
    pub stop: Cancel,
    pub accounts: Mutex<()>,
    pub challenge: Mutex<Option<Challenge>>,
    pub epoch: AtomicU64,
    pub expired: AtomicBool,
    pub cookie_error: StdMutex<Option<String>>,
    pub follow_error: StdMutex<Option<String>>,
    pub follow_next: StdMutex<Instant>,
    pub follow_failures: AtomicU32,
    pub follow_wake: Notify,
    events: broadcast::Sender<EventEnvelope>,
    sequence: StdMutex<u64>,
    audit_cursor: std::sync::atomic::AtomicI64,
    dashboard: watch::Sender<Arc<Dashboard>>,
    active: watch::Sender<Arc<Vec<ScanRow>>>,
    tasks: Mutex<HashMap<i64, Cancel>>,
    model_gate: Mutex<()>,
    cpu: StdMutex<Option<(Instant, u64)>>,
}

pub(crate) struct LinkedCancel {
    token: Cancel,
    watcher: JoinHandle<()>,
}
impl Deref for LinkedCancel {
    type Target = Cancel;
    fn deref(&self) -> &Cancel {
        &self.token
    }
}
impl Drop for LinkedCancel {
    fn drop(&mut self) {
        self.watcher.abort();
        self.token.cancel();
    }
}

impl Service {
    pub async fn start(options: StartOptions) -> Result<Self> {
        let store = tokio::task::spawn_blocking(move || Store::open(options.data_dir))
            .await
            .map_err(|_| error(ErrorKind::Internal, "初始化数据库线程退出"))??;
        Self::start_with(store, Bili::new()?)
    }
    pub(crate) fn start_with(store: Store, bili: Bili) -> Result<Self> {
        let follow_error = if store.session()?.is_some() {
            Some("程序重启，正在重新校验完整关注名单".into())
        } else {
            None
        };
        let dashboard = snapshot(&store, 1, false, None, follow_error.clone(), 0.0, 0)?;
        let active = scan::rows(&store.db, None)?.items;
        let last_log = store
            .db
            .query_row("SELECT coalesce(max(id),0) FROM operation_logs", [], |r| {
                r.get(0)
            })
            .storage()?;
        let (dashboard, _) = watch::channel(Arc::new(dashboard));
        let (active, _) = watch::channel(Arc::new(active));
        let (events, _) = broadcast::channel(256);
        let core = Arc::new_cyclic(|weak| Core {
            self_ref: weak.clone(),
            stopping: AtomicBool::new(false),
            store: Arc::new(StdMutex::new(Some(store))),
            bili,
            stop: Cancel::new(),
            accounts: Mutex::new(()),
            challenge: Mutex::new(None),
            epoch: AtomicU64::new(1),
            expired: AtomicBool::new(false),
            cookie_error: StdMutex::new(None),
            follow_error: StdMutex::new(follow_error),
            follow_next: StdMutex::new(Instant::now()),
            follow_failures: AtomicU32::new(0),
            follow_wake: Notify::new(),
            events,
            sequence: StdMutex::new(1),
            audit_cursor: std::sync::atomic::AtomicI64::new(last_log),
            dashboard,
            active,
            tasks: Mutex::new(HashMap::new()),
            model_gate: Mutex::new(()),
            cpu: StdMutex::new(None),
        });
        core.emit(BackendEvent::Lifecycle(Lifecycle::Running));
        let worker = tokio::spawn(Core::workers(core.clone()));
        Ok(Self {
            core,
            worker: Some(worker),
        })
    }
    pub fn handle(&self) -> Handle {
        Handle::new(self.core.clone())
    }
    /// Resolves when a window requests service shutdown. The host then calls shutdown.
    pub async fn shutdown_requested(&self) {
        self.core.stop.cancelled().await;
    }
    pub async fn shutdown(mut self) -> Result<()> {
        self.core.begin_shutdown();
        if let Some(worker) = self.worker.take() {
            worker
                .await
                .map_err(|_| error(ErrorKind::Internal, "后台工作线程异常退出"))?;
        }
        Ok(())
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.core.begin_shutdown();
    }
}

impl Core {
    pub(crate) fn alive(&self) -> Result<()> {
        if self.stopping.load(Ordering::Acquire) {
            Err(error(ErrorKind::ShuttingDown, "服务正在退出"))
        } else {
            Ok(())
        }
    }
    pub(crate) fn linked(&self, request: Cancel) -> LinkedCancel {
        let token = self.stop.child_token();
        if request.is_cancelled() {
            token.cancel();
        }
        let output = token.clone();
        let watcher = tokio::spawn(async move {
            request.cancelled().await;
            output.cancel();
        });
        LinkedCancel { token, watcher }
    }
    pub(crate) fn next_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub(crate) fn emit(&self, event: BackendEvent) {
        let mut sequence = self.sequence.lock().unwrap();
        let _ = self.events.send(EventEnvelope {
            sequence: *sequence,
            at: now(),
            event,
        });
        *sequence += 1;
    }
    fn diagnostic(&self, component: &str, e: ServiceError) {
        if !matches!(e.kind, ErrorKind::Cancelled | ErrorKind::ShuttingDown) {
            self.emit(BackendEvent::Diagnostic(Diagnostic {
                level: Severity::Warn,
                component: component.into(),
                message: e.message,
            }));
        }
    }
    fn changed(&self, scope: ChangeScope) {
        self.emit(BackendEvent::Changed(scope));
    }
    pub(crate) async fn session(&self) -> Result<Option<Session>> {
        db(&self.store, |s| s.session()).await
    }
    pub(crate) async fn require(&self, owner: AccountRef) -> Result<Session> {
        if owner.epoch != self.epoch.load(Ordering::Acquire) {
            return Err(error(
                ErrorKind::AccountChanged,
                "登录账号已变更，请刷新后重试",
            ));
        }
        if self.expired.load(Ordering::Acquire) {
            return Err(error(
                ErrorKind::SessionExpired,
                "登录会话已失效，请重新扫码",
            ));
        }
        let s = self
            .session()
            .await?
            .ok_or_else(|| error(ErrorKind::AuthenticationRequired, "请先扫码登录"))?;
        if s.mid != owner.mid || owner.epoch != self.epoch.load(Ordering::Acquire) {
            return Err(error(ErrorKind::AccountChanged, "登录账号已变更"));
        }
        Ok(s)
    }
    async fn owner(&self, owner: Option<AccountRef>) -> Result<i64> {
        match owner {
            Some(r) => self.require(r).await.map(|s| s.mid),
            None => Ok(self.session().await?.map(|s| s.mid).unwrap_or(0)),
        }
    }
    pub(crate) async fn interval(&self) -> Result<Duration> {
        db(&self.store, |s| {
            Ok(Duration::from_millis(
                number(&s.db, "interval_ms", 800)?.clamp(1, 10000) as u64,
            ))
        })
        .await
    }
    pub(crate) async fn client_state(&self) -> Result<(Credential, Duration)> {
        let expired = self.expired.load(Ordering::Acquire);
        db(&self.store, move |s| {
            let credential = if expired {
                Credential::default()
            } else {
                s.session()?.map(|s| s.credential).unwrap_or_default()
            };
            Ok((
                credential,
                Duration::from_millis(number(&s.db, "interval_ms", 800)?.clamp(1, 10000) as u64),
            ))
        })
        .await
    }
    pub(crate) async fn notice(&self, e: &ServiceError) {
        match e.kind {
            ErrorKind::SessionExpired => {
                self.expired.store(true, Ordering::Release);
                self.emit(BackendEvent::WarningChanged {
                    kind: WarningKind::AccountExpired,
                    current: Some(Warning {
                        kind: WarningKind::AccountExpired,
                        detail: "登录已失效，请重新扫码".into(),
                    }),
                });
            }
            ErrorKind::PlatformLimited => {}
            _ => return,
        }
        if let Err(e) = db(&self.store, |s| put(&s.db, "automatic", 0)).await {
            self.diagnostic("account", e);
        }
    }
    fn begin_shutdown(&self) {
        if !self.stopping.swap(true, Ordering::AcqRel) {
            self.emit(BackendEvent::Lifecycle(Lifecycle::Stopping));
            self.emit(BackendEvent::ShutdownProgress {
                stage: "停止调度，等待正在执行的操作".into(),
                done: false,
            });
            self.stop.cancel();
        }
    }
    async fn sample(&self) -> Result<Dashboard> {
        let (ticks, rss) = process_usage();
        let now = Instant::now();
        let cpu = {
            let mut sample = self.cpu.lock().unwrap();
            let previous = sample.replace((now, ticks));
            previous
                .map(|(at, old)| {
                    let elapsed = now.duration_since(at).as_secs_f64();
                    if elapsed > 0.0 {
                        100.0 * ticks.saturating_sub(old) as f64 / 10_000_000.0 / elapsed
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0)
        };
        let epoch = self.epoch.load(Ordering::Acquire);
        let expired = self.expired.load(Ordering::Acquire);
        let cookie_error = self.cookie_error.lock().unwrap().clone();
        let follow_error = self.follow_error.lock().unwrap().clone();
        db(&self.store, move |s| {
            snapshot(s, epoch, expired, cookie_error, follow_error, cpu, rss)
        })
        .await
    }
    async fn refresh_dashboard(&self) {
        match self.sample().await {
            Ok(value) => {
                self.dashboard.send_replace(Arc::new(value));
            }
            Err(e) => self.diagnostic("dashboard", e),
        }
    }
    async fn emit_audit(&self) {
        let after = self.audit_cursor.load(Ordering::Acquire);
        let rows = db(&self.store, move |s| {
            let mut st = s.db.prepare("SELECT id,action,detail,time FROM operation_logs WHERE id>?1 ORDER BY id LIMIT 256").storage()?;
            st.query_map([after], |r| Ok(OperationLog {id:r.get(0)?, action:r.get(1)?, detail:r.get(2)?, time:r.get(3)?}))
                .storage()?.collect::<rusqlite::Result<Vec<_>>>().storage()
        }).await;
        match rows {
            Ok(rows) => {
                for log in rows {
                    self.audit_cursor.store(log.id, Ordering::Release);
                    self.emit(BackendEvent::AuditRecorded(log));
                }
            }
            Err(e) => self.diagnostic("audit", e),
        }
    }

    async fn refresh_scans(&self) {
        match db(&self.store, |s| scan::rows(&s.db, None)).await {
            Ok(page) => {
                self.active.send_replace(Arc::new(page.items));
            }
            Err(e) => self.diagnostic("scans", e),
        }
    }
    async fn workers(core: Arc<Self>) {
        let mut jobs = JoinSet::new();
        let c = core.clone();
        jobs.spawn(async move {
            c.scan_loop().await;
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut clock = interval(2000);
            while tick(&mut clock, &c.stop).await {
                c.refresh_dashboard().await;
                c.emit_audit().await;
            }
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut clock = interval(5000);
            while tick(&mut clock, &c.stop).await {
                if let Err(e) = c.poll_sources().await {
                    c.diagnostic("scan-sources", e);
                }
            }
        });
        let c = core.clone();
        jobs.spawn(async move{
            let mut clock=interval(250);
            while tick(&mut clock,&c.stop).await {
                let progress=db(&c.store,|s|{
                    let id=s.db.query_row("SELECT id FROM detection_runs WHERE status='running' ORDER BY id DESC LIMIT 1",[],|r|r.get::<_,i64>(0)).optional().storage()?;
                    let Some(id)=id else{return Ok(None)};
                    match detections::step(&mut s.db,id){
                        Ok(view)=>Ok(Some(view)),
                        Err(e)=>{s.db.execute("UPDATE detection_runs SET status='failed' WHERE id=?1 AND status='running'",[id]).storage()?;Err(e)}
                    }
                }).await;
                match progress{Ok(Some(v))=>c.emit(BackendEvent::RecheckProgress(Some(v))),Ok(None)=>{},Err(e)=>c.diagnostic("recheck",e)}
            }
        });
        let c = core.clone();
        jobs.spawn(async move{
            let mut clock=interval(30_000);
            loop{
                tokio::select!{biased; _=c.stop.cancelled()=>break,_=clock.tick()=>{},_=c.follow_wake.notified()=>{}}
                let due=*c.follow_next.lock().unwrap()<=Instant::now();
                if !due || c.expired.load(Ordering::Acquire){continue;}
                match c.session().await{
                    Ok(Some(s))=>{
                        let owner=AccountRef{mid:s.mid,epoch:c.epoch.load(Ordering::Acquire)};
                        if let Err(e)=c.synchronize(owner,SyncKind::Follow,c.stop.clone()).await{c.diagnostic("follow",e);}
                        c.refresh_dashboard().await;
                    }
                    Err(e)=>c.diagnostic("follow",e),_=>{},
                }
            }
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut seconds = 60;
            while sleep(seconds, &c.stop).await {
                let result = c.renew().await;
                seconds = if result.is_ok() { 3600 } else { 900 };
                if let Err(e) = &result {
                    c.diagnostic("session", e.clone());
                }
                if let Err(e) = c.report_cookie_error(result.err()).await {
                    c.diagnostic("session", e);
                }
            }
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut clock = interval(10000);
            while tick(&mut clock, &c.stop).await {
                if let Err(e) = c.auto_one().await {
                    c.diagnostic("relations", e);
                }
            }
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut clock = interval(2000);
            while tick(&mut clock, &c.stop).await {
                if let Err(e) = c.avatar_tick().await {
                    c.diagnostic("avatars", e);
                }
            }
        });
        let c = core.clone();
        jobs.spawn(async move {
            let mut clock = interval(3_600_000);
            while tick(&mut clock, &c.stop).await {
                match db(&c.store, |s| storage::maintain(s)).await {
                    Ok(Some(v)) => c.emit(BackendEvent::BackupCreated(v)),
                    Ok(None) => {}
                    Err(e) => c.diagnostic("maintenance", e),
                }
            }
        });
        core.stop.cancelled().await;
        while let Some(result) = jobs.join_next().await {
            if result.is_err() {
                core.diagnostic("shutdown", error(ErrorKind::Internal, "后台任务异常退出"));
            }
        }
        let _account = core.accounts.lock().await;
        let store = core.store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            store.lock().unwrap().take();
        })
        .await;
        core.emit(BackendEvent::ShutdownProgress {
            stage: "数据库已关闭".into(),
            done: true,
        });
        core.emit(BackendEvent::Lifecycle(Lifecycle::Stopped));
    }
    async fn avatar_tick(&self) -> Result<()> {
        let next=db(&self.store,|s|{
            if !detector::settings(&s.db)?.1.raw.avatar{return Ok(None);}
            s.db.query_row("SELECT u.mid,u.face FROM users u LEFT JOIN detection_avatars av USING(mid)
                WHERE u.face<>'' AND (av.mid IS NULL OR av.face<>u.face OR av.checked<unixepoch()-86400) ORDER BY u.mid LIMIT 1",[],
                |r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional().storage()
        }).await?;
        let Some((mid, url)) = next else {
            return Ok(());
        };
        let input = if url.starts_with("//") {
            format!("https:{url}")
        } else {
            url.clone()
        };
        let mut avatar =
            url::Url::parse(&input).map_err(|_| error(ErrorKind::InvalidInput, "头像 URL 无效"))?;
        if !matches!(avatar.scheme(), "http" | "https") {
            return Ok(());
        }
        let _ = avatar.set_scheme("https");
        let path = format!(
            "{}@48w_48h.png",
            avatar.path().split('@').next().unwrap_or_default()
        );
        avatar.set_path(&path);
        avatar.set_query(None);
        avatar.set_fragment(None);
        let bytes = self
            .bili
            .avatar(avatar.as_str(), &self.stop)
            .await
            .ok()
            .filter(|buf| buf.len() <= 256 << 10);
        db(&self.store,move|s|{
            let ratio=bytes.and_then(|v|avatar_ratio(&v));
            let tx=s.db.transaction().storage()?;
            tx.execute("INSERT INTO detection_avatars SELECT ?1,?2,?3,?4 WHERE EXISTS (SELECT 1 FROM users WHERE mid=?1 AND face=?2)
                ON CONFLICT(mid) DO UPDATE SET face=excluded.face,blue=excluded.blue,checked=excluded.checked",params![mid,url,ratio,now()]).storage()?;
            if ratio.is_some(){detections::rescore(&tx,&std::collections::HashSet::from([mid]))?;}
            tx.commit().storage()
        }).await
    }
    async fn scan_loop(self: Arc<Self>) {
        let mut clock = interval(500);
        let mut jobs = JoinSet::new();
        loop {
            tokio::select! {biased;_=self.stop.cancelled()=>break,
                result=jobs.join_next(),if !jobs.is_empty()=>if result.is_some_and(|r|r.is_err()){self.diagnostic("scans",error(ErrorKind::Internal,"扫描任务线程异常退出"));},
                _=clock.tick()=>{
                    if let Err(e)=self.dispatch(&mut jobs).await{self.diagnostic("scans",e);}
                    self.refresh_scans().await;
                }
            }
        }
        while jobs.join_next().await.is_some() {}
    }
    async fn dispatch(self: &Arc<Self>, jobs: &mut JoinSet<()>) -> Result<()> {
        let mut active = self.tasks.lock().await;
        let ids: Vec<_> = active.keys().copied().collect();
        let next=db(&self.store,move|s|{
            let room=number(&s.db,"workers",2)?.clamp(1,4).saturating_sub(ids.len() as i64);
            if room<=0{return Ok(Vec::new());}
            let tx=s.db.transaction().storage()?;
            let selected={
                let mut st=tx.prepare("SELECT id,aid FROM scan_tasks WHERE status='queued'
                 AND id NOT IN (SELECT value FROM json_each(?1))
                 AND (origin='manual' OR origin='tracking' AND coalesce((SELECT value FROM settings WHERE key='track_mode'),'')<>'' OR origin='ranking' AND (SELECT value FROM settings WHERE key='rank_scan')='1')
                 ORDER BY id LIMIT ?2").storage()?;
                st.query_map(params![serde_json::to_string(&ids).storage()?,room],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).storage()?.collect::<rusqlite::Result<Vec<_>>>().storage()?
            };
            for (id,_) in &selected{
                tx.execute("UPDATE scan_tasks SET status='running',updated=?1 WHERE id=?2",params![now(),id]).storage()?;
                audit(&tx,"扫描开始",&id.to_string())?;
            }
            tx.commit().storage()?;
            Ok(selected)
        }).await?;
        for (id, aid) in next {
            let token = self.stop.child_token();
            active.insert(id, token.clone());
            let core = self.clone();
            core.emit(BackendEvent::ScanChanged {
                id,
                status: ScanStatus::Running,
            });
            jobs.spawn(async move {
                let r = core.scan(id, aid, &token).await;
                if let Err(e) = core.finish_scan(id, r).await {
                    core.diagnostic("scans", e);
                }
                core.tasks.lock().await.remove(&id);
            });
        }
        Ok(())
    }
    async fn finish_scan(&self, id: i64, result: Result<()>) -> Result<()> {
        let (status, label, detail) = match result {
            Ok(()) => (ScanStatus::Done, "done", String::new()),
            Err(e) if e.kind == ErrorKind::PlatformLimited => {
                self.pause_risk(e.message).await?;
                return Ok(());
            }
            Err(e) if e.kind == ErrorKind::Cancelled && self.stop.is_cancelled() => {
                (ScanStatus::Queued, "queued", String::new())
            }
            Err(e) => {
                self.notice(&e).await;
                (ScanStatus::Failed, "failed", e.message)
            }
        };
        let changed=db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            let n=tx.execute("UPDATE scan_tasks SET status=?1,error=?2,updated=?3 WHERE id=?4 AND status='running'",params![label,detail,now(),id]).storage()?;
            if n>0{audit(&tx,"扫描结算",&format!("{id} {label} {detail}"))?;}
            tx.commit().storage()?;
            Ok(n>0)
        }).await?;
        if changed {
            self.emit(BackendEvent::ScanChanged { id, status });
        }
        Ok(())
    }
    pub(crate) async fn pause_risk(&self, detail: String) -> Result<()> {
        let tokens = self.tasks.lock().await;
        let note = detail.clone();
        db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            put(&tx,"rank_scan",0)?;put(&tx,"rank_message",&note)?;put(&tx,"scan_alert",&note)?;
            tx.execute("UPDATE scan_tasks SET status='paused',error=?1,updated=?2 WHERE status IN ('queued','running')",params![note,now()]).storage()?;
            audit(&tx,"平台限制请求，暂停扫描",&note)?;
            tx.commit().storage()
        }).await?;
        for token in tokens.values() {
            token.cancel();
        }
        self.emit(BackendEvent::WarningChanged {
            kind: WarningKind::ScanPlatformLimit,
            current: Some(Warning {
                kind: WarningKind::ScanPlatformLimit,
                detail,
            }),
        });
        Ok(())
    }

    async fn operation<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.alive()?;
        db(&self.store, f).await
    }
    async fn account_write<T: Send + 'static>(
        &self,
        owner: AccountRef,
        f: impl FnOnce(&mut Connection, Mid) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let _serial = self.accounts.lock().await;
        self.alive()?;
        self.require(owner).await?;
        let v = self.operation(move |s| f(&mut s.db, owner.mid)).await?;
        self.changed(ChangeScope::Lists);
        self.refresh_dashboard().await;
        Ok(v)
    }
}
fn interval(ms: u64) -> time::Interval {
    let mut clock = time::interval(Duration::from_millis(ms));
    clock.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    clock
}
async fn tick(clock: &mut time::Interval, cancel: &Cancel) -> bool {
    tokio::select! {biased;_=cancel.cancelled()=>false,_=clock.tick()=>true}
}
async fn sleep(seconds: u64, cancel: &Cancel) -> bool {
    tokio::select! {biased;_=cancel.cancelled()=>false,_=time::sleep(Duration::from_secs(seconds))=>true}
}

fn settings(conn: &Connection, owner: i64) -> Result<Settings> {
    Ok(Settings {
        sync_minutes: number(conn, "sync_minutes", 5)?.clamp(1, 1440) as u32,
        interval_ms: number(conn, "interval_ms", 800)?.clamp(1, 10000) as u32,
        workers: number(conn, "workers", 2)?.clamp(1, 4) as u32,
        unfollow_hours: number(conn, "unfollow_hours", 24)?.clamp(1, 720) as u32,
        automatic_armed: number(conn, "automatic", 0)? == 1,
        rotate_blacklist: number(conn, &format!("black_rotation_{owner}"), 0)? == 1,
    })
}
fn speeds() -> Vec<ScanSpeed> {
    [
        (SpeedPreset::Low, "低占用", 1, 1600),
        (SpeedPreset::Balanced, "均衡", 2, 800),
        (SpeedPreset::Fast, "较快", 4, 500),
    ]
    .into_iter()
    .map(|(key, label, workers, interval_ms)| ScanSpeed {
        key: SpeedKey::Preset(key),
        label: label.into(),
        workers,
        interval_ms,
    })
    .collect()
}
fn speed(p: SpeedPreset) -> ScanSpeed {
    let index = match p {
        SpeedPreset::Low => 0,
        SpeedPreset::Balanced => 1,
        SpeedPreset::Fast => 2,
    };
    speeds().remove(index)
}
fn snapshot(
    s: &Store,
    epoch: u64,
    expired: bool,
    cookie_error: Option<String>,
    follow_error: Option<String>,
    cpu_percent: f64,
    resident_memory_bytes: u64,
) -> Result<Dashboard> {
    let login = s.session()?;
    let owner = login.as_ref().map(|x| x.mid).unwrap_or(0);
    let account = AccountState {
        current: login.as_ref().map(|x| AccountRef { mid: x.mid, epoch }),
        name: login.as_ref().map(|x| x.name.clone()).unwrap_or_default(),
        face: login.as_ref().map(|x| x.face.clone()).unwrap_or_default(),
        logged: login.is_some() && !expired,
        expired,
        cookie_error,
    };
    let follow = relations::follow_state(&s.db, owner, follow_error)?;
    let (manual,detected_users,blocked,action_failures,queued,running)=s.db.query_row("SELECT
        (SELECT count(*) FROM manual_whitelist WHERE owner=?1),(SELECT count(*) FROM users),
        (SELECT count(*) FROM remote_blacklist WHERE owner=?1),(SELECT count(*) FROM account_actions WHERE owner=?1 AND status IN ('failed','unknown','pending')),
        (SELECT count(*) FROM scan_tasks WHERE status='queued'),(SELECT count(*) FROM scan_tasks WHERE status='running')",[owner],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).storage()?;
    let config = settings(&s.db, owner)?;
    let scan_speeds = speeds();
    let scan_speed = scan_speeds
        .iter()
        .find(|p| p.workers == config.workers && p.interval_ms == config.interval_ms)
        .cloned()
        .unwrap_or(ScanSpeed {
            key: SpeedKey::Custom,
            label: "自定义".into(),
            workers: config.workers,
            interval_ms: config.interval_ms,
        });
    let db_bytes = ["biliguard.db", "biliguard.db-wal"]
        .iter()
        .filter_map(|f| std::fs::metadata(s.dir.join(f)).ok())
        .map(|m| m.len())
        .sum();
    Ok(Dashboard {
        account,
        whitelist: follow.count,
        follow,
        manual,
        candidates: lists::candidate_count(&s.db, owner)?,
        detected_users,
        blocked,
        black_synced: Some(number(&s.db, &format!("black_sync_{owner}"), 0)?).filter(|v| *v > 0),
        action_failures,
        queued,
        running,
        cpu_percent,
        resident_memory_bytes,
        db_bytes,
        settings: config,
        ranking: scan::ranking(&s.db)?,
        scan_alert: get(&s.db, "scan_alert")?.filter(|s| !s.is_empty()),
        scan_speed,
        scan_speeds,
    })
}
#[cfg(windows)]
fn process_usage() -> (u64, u64) {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    // Windows fills these POD output structures on success for the current process pseudo-handle.
    unsafe {
        let process = GetCurrentProcess();
        let mut created: FILETIME = std::mem::zeroed();
        let mut exit: FILETIME = std::mem::zeroed();
        let mut ker: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let cpu = if GetProcessTimes(process, &mut created, &mut exit, &mut ker, &mut user) != 0 {
            ticks(ker) + ticks(user)
        } else {
            0
        };
        let mut mem: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let rss = if K32GetProcessMemoryInfo(process, &mut mem, mem.cb) != 0 {
            mem.WorkingSetSize as u64
        } else {
            0
        };
        (cpu, rss)
    }
}
#[cfg(not(windows))]
fn process_usage() -> (u64, u64) {
    (0, 0)
}
fn avatar_ratio(bytes: &[u8]) -> Option<f64> {
    use image::GenericImageView;
    let img = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = image::ImageDecoder::dimensions(&img);
    if width == 0 || height == 0 || width > 512 || height > 512 {
        return None;
    }
    let img = image::DynamicImage::from_decoder(img).ok()?;
    let mut blue = 0;
    for y in 0..32 {
        for x in 0..32 {
            let [r, g, b, a] = img
                .get_pixel((2 * x + 1) * width / 64, (2 * y + 1) * height / 64)
                .0
                .map(f64::from);
            if a == 0.0 || b < r.max(g) || b / 255.0 <= 0.18 {
                continue;
            }
            let span = b - r.min(g);
            if span <= 0.35 * b {
                continue;
            }
            let hue = 60.0 * (4.0 + (r - g) / span);
            if (205.0..=250.0).contains(&hue) {
                blue += 1;
            }
        }
    }
    Some(f64::from(blue) / 1024.0)
}
static LICENSES: &[LicenseEntry] = &[LicenseEntry {
    name: "dafeiyu-cleaner-LICENSE.txt",
    text: include_str!("../../../third_party/dafeiyu-cleaner-LICENSE.txt"),
}];

#[async_trait]
impl BackendApi for Core {
    fn subscribe_dashboard(&self) -> Snapshot<Dashboard> {
        self.dashboard.subscribe()
    }
    fn subscribe_scans(&self) -> Snapshot<Vec<ScanRow>> {
        self.active.subscribe()
    }
    fn subscribe_events(&self) -> Events {
        self.events.subscribe()
    }
    fn licenses(&self) -> &'static [LicenseEntry] {
        LICENSES
    }
    async fn dashboard(&self) -> Result<Dashboard> {
        self.alive()?;
        self.follow_wake.notify_one();
        self.sample().await
    }
    async fn tracking(&self) -> Result<TrackingState> {
        self.operation(|s| scan::tracking(&s.db)).await
    }
    async fn set_tracking(&self, change: TrackingChange) -> Result<TrackingState> {
        let v = self
            .operation(move |s| scan::set_tracking(&mut s.db, change))
            .await?;
        self.emit(BackendEvent::TrackingChanged(v.clone()));
        Ok(v)
    }
    async fn set_ranking(&self, change: RankingChange) -> Result<()> {
        let value = self
            .operation(move |s| {
                scan::set_ranking(&mut s.db, change)?;
                scan::ranking(&s.db)
            })
            .await?;
        self.emit(BackendEvent::RankingChanged(value));
        self.refresh_dashboard().await;
        Ok(())
    }
    async fn search_videos(&self, query: VideoSearch, cancel: Cancel) -> Result<VideoPage> {
        self.alive()?;
        self.videos(query, &self.linked(cancel)).await
    }
    async fn search_dynamics(
        &self,
        uploader: String,
        cursor: Option<String>,
        cancel: Cancel,
    ) -> Result<DynamicPage> {
        self.alive()?;
        self.dynamics(&uploader, cursor, &self.linked(cancel)).await
    }
    async fn completed_scans(&self, page: PageIndex) -> Result<Page<ScanRow>> {
        self.operation(move |s| scan::rows(&s.db, Some(page))).await
    }
    async fn queue_scans(&self, targets: Vec<MediaTarget>) -> Result<()> {
        self.operation(move |s| {
            let tx = s.db.transaction().storage()?;
            scan::queue(&tx, targets, "manual")?;
            tx.commit().storage()
        })
        .await?;
        self.refresh_scans().await;
        Ok(())
    }
    async fn update_scan(&self, id: TaskId, op: ScanOp) -> Result<()> {
        {
            let active = self.tasks.lock().await;
            let abort = matches!(op, ScanOp::Pause | ScanOp::Remove);
            self.operation(move |s| scan::change(&mut s.db, id, op))
                .await?;
            if abort && let Some(token) = active.get(&id) {
                token.cancel();
            }
        }
        self.refresh_scans().await;
        self.refresh_dashboard().await;
        Ok(())
    }
    async fn bulk_scans(&self, op: BulkScanOp) -> Result<Count> {
        let count = {
            let active = self.tasks.lock().await;
            let abort = matches!(op, BulkScanOp::Pause | BulkScanOp::Clean);
            let count = self.operation(move |s| scan::bulk(&mut s.db, op)).await?;
            if abort {
                for token in active.values() {
                    token.cancel();
                }
            }
            count
        };
        self.refresh_scans().await;
        self.refresh_dashboard().await;
        Ok(count)
    }
    async fn set_scan_speed(&self, preset: SpeedPreset) -> Result<ScanSpeed> {
        let result = speed(preset);
        let saved = result.clone();
        self.operation(move |s| {
            let tx = s.db.transaction().storage()?;
            put(&tx, "workers", saved.workers)?;
            put(&tx, "interval_ms", saved.interval_ms)?;
            audit(
                &tx,
                "切换扫描速度",
                &format!("{}, {} ms", saved.label, saved.interval_ms),
            )?;
            tx.commit().storage()
        })
        .await?;
        self.changed(ChangeScope::Settings);
        self.refresh_dashboard().await;
        Ok(result)
    }
    async fn set_settings(&self, change: SettingsChange) -> Result<()> {
        if !(1..=1440).contains(&change.sync_minutes)
            || !(500..=10000).contains(&change.interval_ms)
            || !(1..=4).contains(&change.workers)
            || !(1..=720).contains(&change.unfollow_hours)
        {
            return Err(error(ErrorKind::InvalidInput, "设置超出有效范围"));
        }
        let _serial = self.accounts.lock().await;
        let owner = if change.automatic || change.rotate_blacklist.is_some() {
            let owner = change
                .owner
                .ok_or_else(|| error(ErrorKind::AuthenticationRequired, "请确认当前账号"))?;
            self.require(owner).await?.mid
        } else {
            0
        };
        let follow = self.follow_error.lock().unwrap().clone();
        if change.automatic && !change.risk_accepted {
            return Err(error(
                ErrorKind::ConfirmationRequired,
                "请先确认自动拉黑风险",
            ));
        }
        let (old, new) = self
            .operation(move |s| {
                let tx = s.db.transaction().storage()?;
                let old = number(&tx, "sync_minutes", 5)?;
                if change.automatic && !relations::follow_state(&tx, owner, follow)?.complete {
                    return Err(error(
                        ErrorKind::IncompleteFollowSnapshot,
                        "需要完整的关注快照",
                    ));
                }
                for (k, v) in [
                    ("sync_minutes", change.sync_minutes),
                    ("interval_ms", change.interval_ms),
                    ("workers", change.workers),
                    ("unfollow_hours", change.unfollow_hours),
                    ("automatic", u32::from(change.automatic)),
                ] {
                    put(&tx, k, v)?;
                }
                if let Some(v) = change.rotate_blacklist {
                    put(&tx, &format!("black_rotation_{owner}"), u32::from(v))?;
                }
                audit(
                    &tx,
                    "保存设置",
                    &format!("自动拉黑={}，扫描并发={}", change.automatic, change.workers),
                )?;
                tx.commit().storage()?;
                Ok((old, i64::from(change.sync_minutes)))
            })
            .await?;
        if old != new && self.follow_failures.load(Ordering::Acquire) == 0 {
            let mut next = self.follow_next.lock().unwrap();
            let diff = Duration::from_secs(old.abs_diff(new) * 60);
            *next = if new > old {
                *next + diff
            } else {
                next.checked_sub(diff).unwrap_or_else(Instant::now)
            };
            self.follow_wake.notify_one();
        }
        self.changed(ChangeScope::Settings);
        self.refresh_dashboard().await;
        Ok(())
    }
    async fn begin_login(&self, cancel: Cancel) -> Result<QrChallenge> {
        self.new_login(cancel).await
    }
    async fn poll_login(&self, challenge: ChallengeId, cancel: Cancel) -> Result<LoginStatus> {
        let status = self.login_result(challenge, cancel).await?;
        if matches!(status, LoginStatus::Logged(_)) {
            self.refresh_dashboard().await;
            self.emit(BackendEvent::AccountChanged(
                self.dashboard.borrow().account.clone(),
            ));
        }
        Ok(status)
    }
    async fn logout(&self) -> Result<()> {
        self.clear_login().await?;
        self.refresh_dashboard().await;
        self.emit(BackendEvent::AccountChanged(
            self.dashboard.borrow().account.clone(),
        ));
        Ok(())
    }
    async fn sync(&self, owner: AccountRef, kind: SyncKind, cancel: Cancel) -> Result<()> {
        let v = self.synchronize(owner, kind, cancel).await;
        self.refresh_dashboard().await;
        self.emit(BackendEvent::FollowChanged(
            self.dashboard.borrow().follow.clone(),
        ));
        self.changed(ChangeScope::Lists);
        v
    }
    async fn relationships(
        &self,
        request: RelationshipRequest,
        cancel: Cancel,
    ) -> Result<BatchResult> {
        self.alive()?;
        let core = self
            .self_ref
            .upgrade()
            .ok_or_else(|| error(ErrorKind::ShuttingDown, "服务已关闭"))?;
        let token = cancel.child_token();
        let _cancel_on_drop = token.clone().drop_guard();
        tokio::spawn(async move {
            let result = core.batch(request, token).await;
            core.changed(ChangeScope::Lists);
            core.refresh_dashboard().await;
            result
        })
        .await
        .map_err(|_| error(ErrorKind::Internal, "关系协调任务异常退出"))?
    }
    async fn set_retention(&self, owner: AccountRef, mids: Vec<Mid>, retain: bool) -> Result<()> {
        self.account_write(owner, move |db, mid| {
            relations::retention(db, mid, mids, retain)
        })
        .await
    }
    async fn set_protection(
        &self,
        owner: AccountRef,
        mid: Mid,
        change: ProtectionChange,
    ) -> Result<()> {
        self.account_write(owner, move |db, uid| {
            relations::change_protection(db, uid, mid, change)
        })
        .await
    }
    async fn import_manual(&self, owner: AccountRef, input: String, note: String) -> Result<Count> {
        self.account_write(owner, move |db, mid| {
            relations::import_manual(db, mid, &input, &note)
        })
        .await
    }
    async fn review_candidate(&self, owner: AccountRef, mid: Mid, review: ReviewOp) -> Result<()> {
        self.account_write(owner, move |db, uid| {
            relations::review(db, uid, mid, review)
        })
        .await
    }
    async fn remove_unblock_protections(
        &self,
        owner: AccountRef,
        mids: Vec<Mid>,
        confirmed: bool,
    ) -> Result<Count> {
        self.account_write(owner, move |db, mid| {
            relations::remove_protections(db, mid, mids, confirmed)
        })
        .await
    }
    async fn protection_names(
        &self,
        owner: AccountRef,
        mids: Vec<Mid>,
        scope: NameScope,
        cancel: Cancel,
    ) -> Result<BTreeMap<Mid, String>> {
        self.alive()?;
        self.names(owner, mids, scope, cancel).await
    }
    async fn list(&self, query: ListQuery, page: PageIndex) -> Result<Page<ListRow>> {
        self.alive()?;
        let owner = self.owner(query.owner).await?;
        self.operation(move |s| lists::list(&s.db, owner, query.filter, page))
            .await
    }
    async fn select_accounts(
        &self,
        owner: AccountRef,
        filter: SelectionFilter,
    ) -> Result<Vec<Mid>> {
        self.alive()?;
        let owner = self.require(owner).await?.mid;
        let filter = match filter {
            SelectionFilter::Candidates { q } => ListFilter::Candidates {
                q,
                reviewed: false,
                sort_by_score: false,
            },
            SelectionFilter::Black { q, retained } => ListFilter::Black {
                q,
                retained,
                oldest_first: false,
            },
            SelectionFilter::Protection { q } => ListFilter::Protection { q },
        };
        self.operation(move |s| lists::select(&s.db, owner, filter))
            .await
    }
    async fn select_detections(
        &self,
        owner: AccountRef,
        filter: DetectionFilter,
    ) -> Result<Vec<Mid>> {
        self.alive()?;
        let mid = self.require(owner).await?.mid;
        self.operation(move |s| lists::select(&s.db, mid, ListFilter::Detections(filter)))
            .await
    }
    async fn import_selection(
        &self,
        owner: AccountRef,
        view: ImportView,
        input: String,
    ) -> Result<Vec<Mid>> {
        self.alive()?;
        let mid = self.require(owner).await?.mid;
        self.operation(move |s| lists::import_selection(&s.db, mid, view, &input))
            .await
    }
    async fn detection_reasons(&self, mid: Option<Mid>, legacy: bool) -> Result<Vec<ReasonCount>> {
        self.operation(move |s| lists::reasons(&s.db, mid, legacy))
            .await
    }
    async fn engine(&self) -> Result<EngineSettings> {
        self.operation(|s| detections::engine(&s.db)).await
    }
    async fn set_engine(&self, config: RuleConfig) -> Result<EngineSettings> {
        let _serial = self.accounts.lock().await;
        let v = self
            .operation(move |s| detections::set_engine(&mut s.db, config))
            .await?;
        self.changed(ChangeScope::Rules);
        self.refresh_dashboard().await;
        Ok(v)
    }
    async fn stored_comment(&self, id: Rpid) -> Result<DetectionSample> {
        self.operation(move |s| detections::stored(&s.db, id)).await
    }
    async fn recheck(&self, offset: Count) -> Result<Option<RecheckView>> {
        self.operation(move |s| {
            detections::current(&s.db)?
                .map(|r| detections::view(&s.db, r, offset))
                .transpose()
        })
        .await
    }
    async fn begin_recheck(&self, filter: RecheckFilter) -> Result<RecheckView> {
        let _serial = self.accounts.lock().await;
        let v = self
            .operation(move |s| detections::begin(&mut s.db, filter))
            .await?;
        self.emit(BackendEvent::RecheckProgress(Some(v.clone())));
        self.refresh_dashboard().await;
        Ok(v)
    }
    async fn step_recheck(&self, id: RunId) -> Result<RecheckView> {
        let v = self
            .operation(move |s| detections::step(&mut s.db, id))
            .await?;
        self.emit(BackendEvent::RecheckProgress(Some(v.clone())));
        Ok(v)
    }
    async fn apply_recheck(&self, id: RunId) -> Result<RecheckView> {
        let _serial = self.accounts.lock().await;
        let v = self
            .operation(move |s| detections::apply(&mut s.db, id))
            .await?;
        self.emit(BackendEvent::RecheckProgress(Some(v.clone())));
        self.changed(ChangeScope::Detections);
        self.refresh_dashboard().await;
        Ok(v)
    }
    async fn debug_rules(&self, input: DebugInput) -> Result<Vec<DebugResult>> {
        self.operation(move |s| {
            let owner = s.session()?.map(|s| s.mid).unwrap_or(0);
            detections::debug(&s.db, input, owner)
        })
        .await
    }
    async fn annotate(&self, sample: DetectionSample, label: Label) -> Result<()> {
        self.operation(move |s| detections::annotate(&s.db, sample, label))
            .await
    }
    async fn local_models(&self, endpoint: ModelEndpoint, cancel: Cancel) -> Result<Vec<String>> {
        self.alive()?;
        let c = self.linked(cancel);
        let _gate = tokio::select! {biased;_=c.cancelled()=>return Err(crate::bili::cancelled()),v=self.model_gate.lock()=>v};
        models::list(endpoint, &c).await
    }
    async fn check_model(
        &self,
        endpoint: ModelEndpoint,
        model: String,
        text: String,
        cancel: Cancel,
    ) -> Result<ModelResult> {
        self.alive()?;
        let c = self.linked(cancel);
        let _gate = tokio::select! {biased;_=c.cancelled()=>return Err(crate::bili::cancelled()),v=self.model_gate.lock()=>v};
        models::check(endpoint, model, text, &c).await
    }
    async fn backups(&self) -> Result<Vec<BackupInfo>> {
        self.operation(|s| storage::backups(s)).await
    }
    async fn create_backup(&self) -> Result<BackupInfo> {
        let v = self.operation(|s| storage::backup(s, false)).await?;
        self.emit(BackendEvent::BackupCreated(v.clone()));
        Ok(v)
    }
    async fn cancel_login(&self, challenge: ChallengeId) -> Result<()> {
        self.cancel_challenge(challenge).await
    }
    async fn fetch_avatar(&self, url: String, cancel: Cancel) -> Result<Vec<u8>> {
        self.alive()?;
        let url = if url.starts_with("//") {
            format!("https:{url}")
        } else {
            url
        };
        self.bili.avatar(&url, &self.linked(cancel)).await
    }
    async fn local_model_config(&self) -> Result<LocalModelConfig> {
        self.operation(|s| {
            Ok(LocalModelConfig {
                endpoint: ModelEndpoint {
                    provider: if get(&s.db, "local_model_provider")?.as_deref() == Some("openai") {
                        ModelProvider::OpenAiCompatible
                    } else {
                        ModelProvider::Ollama
                    },
                    address: get(&s.db, "local_model_address")?
                        .unwrap_or_else(|| "http://127.0.0.1:11434".into()),
                },
                model: get(&s.db, "local_model_name")?.unwrap_or_default(),
            })
        })
        .await
    }
    async fn set_local_model_config(&self, config: LocalModelConfig) -> Result<()> {
        let endpoint = models::validate(config.endpoint)?;
        if config.model.len() > 121 {
            return Err(error(ErrorKind::InvalidInput, "模型名称过长"));
        }
        self.operation(move |s| {
            let tx = s.db.transaction().storage()?;
            put(
                &tx,
                "local_model_provider",
                if matches!(endpoint.provider, ModelProvider::Ollama) {
                    "ollama"
                } else {
                    "openai"
                },
            )?;
            put(&tx, "local_model_address", endpoint.address)?;
            put(&tx, "local_model_name", config.model)?;
            tx.commit().storage()
        })
        .await
    }
    async fn export_list_to_file(
        &self,
        query: ExportQuery,
        format: ExportFormat,
        dest_path: PathBuf,
        cancel: Cancel,
    ) -> Result<ExportSummary> {
        self.alive()?;
        let owner = self.owner(query.owner).await?;
        let cancel = self.linked(cancel);
        let token = Cancel::clone(&cancel);
        self.operation(move |s| {
            storage::validate_export_destination(s, &dest_path)?;
            lists::export(&s.db, owner, query.filter, format, dest_path, &token)
        })
        .await
    }
    async fn export_annotations_to_file(
        &self,
        dest_path: PathBuf,
        cancel: Cancel,
    ) -> Result<ExportSummary> {
        let cancel = self.linked(cancel);
        let token = Cancel::clone(&cancel);
        self.operation(move |s| {
            storage::validate_export_destination(s, &dest_path)?;
            lists::annotations(&s.db, dest_path, &token)
        })
        .await
    }
    async fn export_backup_to_file(&self, name: String, dest_path: PathBuf) -> Result<()> {
        self.operation(move |s| {
            storage::validate_export_destination(s, &dest_path)?;
            storage::export_backup(s, &name, &dest_path)
        })
        .await
    }
    async fn request_shutdown(&self) -> Result<()> {
        self.begin_shutdown();
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
