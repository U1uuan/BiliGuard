use crate::{
    Core,
    bili::{self, API, Query},
    lists,
    storage::{self, Context, Session, audit, error, now, number, put},
};
use biliguard_contract::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    sync::atomic::Ordering,
    time::Duration,
};
use tokio::time::Instant;

fn stop_for(e: &ServiceError) -> Option<BatchStop> {
    match e.kind {
        ErrorKind::PlatformLimited => Some(BatchStop::PlatformLimit),
        ErrorKind::SessionExpired => Some(BatchStop::SessionExpired),
        ErrorKind::AccountChanged => Some(BatchStop::AccountChanged),
        ErrorKind::Cancelled => Some(BatchStop::Cancelled),
        _ => None,
    }
}
fn name_of(kind: &ProtectionKind) -> &'static str {
    match kind {
        ProtectionKind::Manual => "manual",
        ProtectionKind::Unfollow => "unfollow",
        ProtectionKind::Unblock => "unblock",
    }
}
struct Profile {
    mid: i64,
    name: String,
    face: String,
    since: i64,
}
impl Core {
    async fn follow_count(
        &self,
        login: &Session,
        wait: Duration,
        cancel: &Cancel,
    ) -> Result<usize> {
        let r = self
            .bili
            .read(
                "/x/relation/stat",
                Query::from([("vmid", login.mid.to_string())]),
                &login.credential,
                wait,
                cancel,
            )
            .await?;
        count(&r["following"])
    }
    async fn list_snapshot(
        &self,
        login: &Session,
        follow: bool,
        wait: Duration,
        cancel: &Cancel,
    ) -> Result<Vec<Profile>> {
        let mut expected = if follow {
            Some(self.follow_count(login, wait, cancel).await?)
        } else {
            None
        };
        let mut seen = HashSet::new();
        let mut profiles = Vec::new();
        for page in 1..=2000 {
            let mut q = Query::from([("pn", page.to_string()), ("ps", "50".into())]);
            if follow {
                q.insert("vmid", login.mid.to_string());
            }
            let page = self
                .bili
                .read(
                    if follow {
                        "/x/relation/followings"
                    } else {
                        "/x/relation/blacks"
                    },
                    q,
                    &login.credential,
                    wait,
                    cancel,
                )
                .await?;
            let reported = count(&page["total"])?;
            let expected = *expected.get_or_insert(reported);
            if expected != reported {
                return Err(error(ErrorKind::Upstream, "分页期间列表总数不一致"));
            }
            let list = match page.get("list") {
                Some(Value::Array(items)) => items.as_slice(),
                Some(Value::Null) if expected == 0 => &[],
                _ => return Err(bili::invalid_response()),
            };
            if list.len() != 50.min(expected.saturating_sub(profiles.len())) {
                return Err(error(ErrorKind::Upstream, "名单分页条数不完整"));
            }
            for v in list {
                let mid = bili::id(&v["mid"])
                    .filter(|id| *id > 0 && *id != login.mid && seen.insert(*id))
                    .ok_or_else(bili::invalid_response)?;
                profiles.push(Profile {
                    mid,
                    name: bili::string(&v["uname"]),
                    face: bili::string(&v["face"]),
                    since: bili::id(&v["mtime"]).unwrap_or(0),
                });
            }
            if profiles.len() == expected {
                if follow && self.follow_count(login, wait, cancel).await? != expected {
                    return Err(error(ErrorKind::Upstream, "关注总数在分页时发生变化"));
                }
                return Ok(profiles);
            }
        }
        Err(bili::invalid_response())
    }
    pub(crate) async fn synchronize(
        &self,
        owner: AccountRef,
        kind: SyncKind,
        cancel: Cancel,
    ) -> Result<()> {
        self.alive()?;
        let cancel = self.linked(cancel);
        let _serial = self.accounts.lock().await;
        self.alive()?;
        let login = self.require(owner).await?;
        let wait = self.interval().await?;
        if matches!(kind, SyncKind::Black) {
            return self.sync_black(&login, wait, &cancel).await;
        }
        let run = storage::db(&self.store, move |s| {
            s.db.execute(
                "INSERT INTO follow_sync_runs(owner,status,started) VALUES(?1,'running',?2)",
                params![owner.mid, now()],
            )
            .storage()?;
            let id = s.db.last_insert_rowid();
            audit(&s.db, "关注同步开始", &owner.mid.to_string())?;
            Ok(id)
        })
        .await?;
        let result=async{
            let identity=self.bili.identity(&login.credential,wait,&cancel).await?;
            if identity["isLogin"].as_bool()!=Some(true)||bili::id(&identity["mid"])!=Some(owner.mid){return Err(error(ErrorKind::SessionExpired,"登录身份核对失败"));}
            let profiles=self.list_snapshot(&login,true,wait,&cancel).await?;
            storage::db(&self.store,move|s|{
                let tx=s.db.transaction().storage()?;
                let cooldown=number(&tx,"unfollow_hours",24)?.clamp(1,720);
                tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS follow_stage(mid INTEGER PRIMARY KEY,name TEXT,face TEXT,followed INTEGER);DELETE FROM follow_stage;").storage()?;
                {
                    let mut stmt=tx.prepare("INSERT INTO follow_stage VALUES(?1,?2,?3,?4)").storage()?;
                    for p in &profiles{stmt.execute(params![p.mid,p.name,p.face,p.since]).storage()?;}
                }
                tx.execute("INSERT OR REPLACE INTO unblock_protection SELECT owner,mid,'unfollow',?1 FROM follow_whitelist WHERE owner=?2 AND mid NOT IN (SELECT mid FROM follow_stage)",params![now()+cooldown*3600,owner.mid]).storage()?;
                tx.execute("DELETE FROM follow_whitelist WHERE owner=?1",[owner.mid]).storage()?;
                tx.execute("INSERT INTO follow_whitelist SELECT ?1,mid,name,face,followed,?2 FROM follow_stage",params![owner.mid,now()]).storage()?;
                tx.execute("UPDATE follow_sync_runs SET status='ok',expected=?1,count=?1,finished=?2 WHERE id=?3",params![profiles.len(),now(),run]).storage()?;
                audit(&tx,"关注同步完成",&format!("账号 {}，共 {} 人",owner.mid,profiles.len()))?;
                tx.commit().storage()
            }).await
        }.await;
        let minutes = storage::db(&self.store, |s| number(&s.db, "sync_minutes", 5))
            .await?
            .clamp(1, 1440);
        let delay = if let Err(e) = &result {
            let msg = e.message.clone();
            *self.follow_error.lock().unwrap() = Some(msg.clone());
            self.notice(e).await;
            let fails = self
                .follow_failures
                .fetch_add(1, Ordering::AcqRel)
                .saturating_add(1)
                .min(5);
            storage::db(&self.store, move |s| {
                let tx = s.db.transaction().storage()?;
                tx.execute(
                    "UPDATE follow_sync_runs SET status='failed',finished=?1,error=?2 WHERE id=?3",
                    params![now(), msg, run],
                )
                .storage()?;
                put(&tx, "automatic", 0)?;
                audit(&tx, "关注同步失败", &msg)?;
                tx.commit().storage()
            })
            .await?;
            minutes * (1 << fails)
        } else {
            self.follow_failures.store(0, Ordering::Release);
            *self.follow_error.lock().unwrap() = None;
            minutes
        };
        *self.follow_next.lock().unwrap() = Instant::now() + Duration::from_secs(delay as u64 * 60);
        result
    }
    async fn sync_black(&self, login: &Session, wait: Duration, cancel: &Cancel) -> Result<()> {
        let profiles = self.list_snapshot(login, false, wait, cancel).await?;
        let owner = login.mid;
        storage::db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            tx.execute("DELETE FROM remote_blacklist WHERE owner=?1",[owner]).storage()?;
            for p in profiles{tx.execute("INSERT INTO remote_blacklist VALUES(?1,?2,?3,?4,?5)",params![owner,p.mid,p.name,p.face,p.since]).storage()?;}
            put(&tx,&format!("black_sync_{owner}"),now())?;
            tx.execute("DELETE FROM blacklist_retention WHERE owner=?1 AND mid NOT IN (SELECT mid FROM remote_blacklist WHERE owner=?1)",[owner]).storage()?;
            audit(&tx,"同步远端黑名单",&owner.to_string())?;
            tx.commit().storage()
        }).await
    }
    async fn live_relation(
        &self,
        login: &Session,
        to: i64,
        wait: Duration,
        cancel: &Cancel,
    ) -> Result<i64> {
        let v = self
            .bili
            .read(
                "/x/relation",
                Query::from([("fid", to.to_string())]),
                &login.credential,
                wait,
                cancel,
            )
            .await?;
        let mid = bili::id(&v["mid"]).ok_or_else(bili::invalid_response)?;
        let attr = bili::id(&v["attribute"]).ok_or_else(bili::invalid_response)?;
        if mid == to
            || mid == 0
                && attr == 0
                && bili::id(&v["mtime"]) == Some(0)
                && !login.credential.session.is_empty()
        {
            return Ok(attr);
        }
        Err(bili::invalid_response())
    }

    async fn action(
        &self,
        login: &Session,
        mid: i64,
        kind: &'static str,
        protect: bool,
        auto: bool,
        cancel: &Cancel,
    ) -> Result<(ActionResult, bool, Option<BatchStop>)> {
        let owner = login.mid;
        let target = if kind == "block" { 128 } else { 0 };
        let follow_warning = self.follow_error.lock().unwrap().clone();
        let (pending,protection,retained,follow_complete)=storage::db(&self.store,move|s|{
            let old=s.db.query_row("SELECT id,action FROM account_actions WHERE owner=?1 AND mid=?2 AND status IN ('pending','unknown') ORDER BY id DESC LIMIT 1",params![owner,mid],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional().storage()?;
            let retained=s.db.query_row("SELECT EXISTS(SELECT 1 FROM blacklist_retention WHERE owner=?1 AND mid=?2)",params![owner,mid],|r|r.get::<_,bool>(0)).storage()?;
            Ok((old,lists::protection(&s.db,owner,mid)?,retained,follow_state(&s.db,owner,follow_warning)?.complete))
        }).await?;
        let deny = if mid == owner {
            Some("禁止操作当前账号")
        } else if kind == "block" && pending.is_none() && !follow_complete {
            Some("关注白名单不可用，请先完成关注同步")
        } else if kind == "block" && pending.is_none() && protection.is_some() {
            Some("目标账号受到保护")
        } else if auto && kind == "unblock" && (retained || pending.is_some()) {
            Some("目标被保留或存在未核验操作")
        } else {
            None
        };
        if let Some(msg) = deny {
            let result = self
                .record_action(owner, mid, kind, auto, "rejected", msg.to_owned())
                .await?;
            return Ok((result, false, None));
        }
        let wait = self.interval().await?;
        let attr = match self.live_relation(login, mid, wait, cancel).await {
            Ok(a) => a,
            Err(e) => {
                let stop = stop_for(&e);
                self.notice(&e).await;
                let r = self
                    .record_action(owner, mid, kind, auto, "rejected", e.message)
                    .await?;
                return Ok((r, false, stop));
            }
        };
        if let Some((id, previous)) = pending {
            if !matches!(attr, 0 | 2 | 6 | 128) {
                return Ok((
                    self.record_action(
                        owner,
                        mid,
                        kind,
                        auto,
                        "rejected",
                        "上次操作状态仍未知".into(),
                    )
                    .await?,
                    false,
                    Some(BatchStop::VerificationFailed),
                ));
            }
            let status =
                if (previous == "block" && attr == 128) || (previous == "unblock" && attr == 0) {
                    "verified"
                } else {
                    "resolved"
                };
            let action = self
                .finish_action(
                    id,
                    owner,
                    mid,
                    attr,
                    status,
                    "已核验上次操作，未重新提交".into(),
                )
                .await?;
            return Ok((action, false, None));
        }
        if attr == target && !(auto && kind == "unblock") {
            if kind == "unblock" && protect {
                storage::db(&self.store, move |s| add_unblock(&s.db, owner, mid)).await?;
            }
            let r = self
                .record_action(
                    owner,
                    mid,
                    kind,
                    auto,
                    "verified",
                    "已处于目标关系状态".into(),
                )
                .await?;
            self.update_cached(owner, mid, attr).await?;
            return Ok((r, false, None));
        }
        if attr != if target == 128 { 0 } else { 128 } {
            return Ok((
                self.record_action(
                    owner,
                    mid,
                    kind,
                    auto,
                    "rejected",
                    format!("实时关系属性 {attr}，操作已停止"),
                )
                .await?,
                false,
                None,
            ));
        }
        if cancel.is_cancelled() {
            return Ok((
                ActionResult {
                    mid,
                    status: ActionStatus::Rejected,
                    detail: "关系操作已取消".into(),
                },
                false,
                Some(BatchStop::Cancelled),
            ));
        }
        let checked = Instant::now();
        let pending=storage::db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            if kind=="block" && lists::protection(&tx,owner,mid)?.is_some(){return Err(error(ErrorKind::Protected,"目标账号受到保护"));}
            tx.execute("INSERT INTO account_actions(owner,mid,action,status,detail,time,auto) VALUES(?1,?2,?3,'pending','已记录操作意图',?4,?5)",params![owner,mid,kind,now(),auto]).storage()?;
            let id=tx.last_insert_rowid();
            if protect && kind=="unblock"{add_unblock(&tx,owner,mid)?;}
            audit(&tx,"提交关系操作",&format!("{mid} {kind}"))?;
            tx.commit().storage()?;
            Ok(id)
        }).await?;
        let form = Query::from([
            ("fid", mid.to_string()),
            ("act", if target == 128 { "5" } else { "6" }.into()),
            ("re_src", "11".into()),
            ("csrf", login.credential.csrf.clone()),
        ]);
        let write = self
            .bili
            .request(
                API,
                "/x/relation/modify",
                Query::new(),
                Some(form),
                &login.credential,
                wait,
                cancel,
                Some(checked + wait + Duration::from_secs(2)),
            )
            .await;
        let write_err = write.err();
        let full = write_err
            .as_ref()
            .is_some_and(|e| e.kind == ErrorKind::BlacklistFull);
        if let Some(e) = &write_err {
            self.notice(e).await;
            if matches!(e.kind, ErrorKind::PlatformLimited | ErrorKind::Conflict) {
                let status = if e.kind == ErrorKind::Conflict {
                    "failed"
                } else {
                    "unknown"
                };
                let r = self
                    .finish_action(pending, owner, mid, -1, status, e.message.clone())
                    .await?;
                return Ok((r, false, stop_for(e)));
            }
        }
        let verify_token = Cancel::new();
        let verified = tokio::time::timeout(
            Duration::from_secs(30),
            self.live_relation(login, mid, wait, &verify_token),
        )
        .await
        .unwrap_or_else(|_| Err(error(ErrorKind::Timeout, "关系回查超时")));
        let mut stop = write_err.as_ref().and_then(stop_for);
        let (actual, status, mut detail) = match verified {
            Ok(a) if a == target => (a, "verified", "已验证真实关系".to_owned()),
            Ok(a)
                if (write_err.is_none()
                    || write_err
                        .as_ref()
                        .and_then(|e| e.upstream_code)
                        .is_some_and(|code| {
                            code < 0 || (400..500).contains(&code) || code == 22008
                        }))
                    && matches!(a, 0 | 2 | 6 | 128) =>
            {
                (a, "failed", format!("操作未达到目标，实际关系属性 {a}"))
            }
            Ok(a) => (a, "unknown", "结果未知，重试时先查询实际关系".to_string()),
            Err(e) => {
                self.notice(&e).await;
                stop = stop
                    .or_else(|| stop_for(&e))
                    .or(Some(BatchStop::VerificationFailed));
                (-1, "unknown", format!("核验失败：{}", e.message))
            }
        };
        if let Some(e) = write_err {
            detail.push_str(&format!("；{}", e.message));
        }
        let r = self
            .finish_action(pending, owner, mid, actual, status, detail)
            .await?;
        Ok((r, full && actual == 0, stop))
    }
    async fn rotate(&self, login: &Session, mid: i64, cancel: &Cancel) -> Result<bool> {
        let owner = login.mid;
        let (enabled, last) = storage::db(&self.store, move |s| {
            Ok((
                number(&s.db, &format!("black_rotation_{owner}"), 0)? == 1,
                number(&s.db, &format!("black_sync_{owner}"), 0)?,
            ))
        })
        .await?;
        if !enabled || cancel.is_cancelled() {
            return Ok(false);
        }
        let wait = self.interval().await?;
        if !(0..=60).contains(&(now() - last)) {
            self.sync_black(login, wait, cancel).await?;
        }
        let old=storage::db(&self.store,move|s|{
            if lists::protection(&s.db,owner,mid)?.is_some(){return Ok(None);}
            s.db.query_row("SELECT b.mid FROM remote_blacklist b WHERE b.owner=?1 AND b.mid<>?1 AND b.mid<>?2 AND b.since>0
                AND NOT EXISTS(SELECT 1 FROM blacklist_retention r WHERE r.owner=b.owner AND r.mid=b.mid)
                AND NOT EXISTS(SELECT 1 FROM account_actions ac WHERE ac.owner=b.owner AND ac.mid=b.mid AND ac.status IN ('unknown','pending'))
                ORDER BY b.since,b.mid LIMIT 1",params![owner,mid],|r|r.get::<_,i64>(0)).optional().storage()
        }).await?;
        let Some(old) = old else { return Ok(false) };
        if self.live_relation(login, mid, wait, cancel).await? != 0 {
            return Ok(false);
        }
        let (r, _, stop) = self
            .action(login, old, "unblock", false, true, cancel)
            .await?;
        if stop.is_some() || r.status != ActionStatus::Verified {
            storage::db(&self.store, move |s| {
                s.db.execute(
                    "DELETE FROM settings WHERE key=?1",
                    [format!("black_sync_{owner}")],
                )
                .storage()?;
                Ok(())
            })
            .await?;
            return Ok(false);
        }
        Ok(true)
    }
    pub(crate) async fn batch(
        &self,
        request: RelationshipRequest,
        cancel: Cancel,
    ) -> Result<BatchResult> {
        self.alive()?;
        if !request.confirmed {
            return Err(error(ErrorKind::ConfirmationRequired, "请确认关系变更"));
        }
        if request.mids.is_empty() || request.mids.iter().any(|m| *m <= 0) {
            return Err(error(ErrorKind::InvalidInput, "账号 UID 无效"));
        }
        let cancel = self.linked(cancel);
        let _serial = self.accounts.lock().await;
        self.alive()?;
        let login = self.require(request.owner).await?;
        let mut visited = HashSet::new();
        let mids: Vec<_> = request
            .mids
            .into_iter()
            .filter(|v| visited.insert(*v))
            .collect();
        let kind = if matches!(request.op, RelationshipOp::Block) {
            "block"
        } else {
            "unblock"
        };
        let mut result = BatchResult {
            batch_id: request.batch_id,
            results: Vec::new(),
            stop: None,
            remaining: Vec::new(),
        };
        for (index, &mid) in mids.iter().enumerate() {
            if cancel.is_cancelled() {
                result.stop = Some(BatchStop::Cancelled);
                break;
            }
            let mut entry = self
                .action(
                    &login,
                    mid,
                    kind,
                    request.protect_after_unblock,
                    false,
                    &cancel,
                )
                .await;
            if matches!(&entry, Ok((_, true, None))) {
                match self.rotate(&login, mid, &cancel).await {
                    Ok(true) => {
                        entry = self
                            .action(
                                &login,
                                mid,
                                kind,
                                request.protect_after_unblock,
                                false,
                                &cancel,
                            )
                            .await
                    }
                    Ok(false) => {}
                    Err(e) => entry = Err(e),
                }
            }
            let (latest, full, stop, err) = match entry {
                Ok((latest, full, stop)) => (latest, full, stop, None),
                Err(e) => {
                    self.notice(&e).await;
                    let stop = stop_for(&e).or(Some(BatchStop::VerificationFailed));
                    (
                        ActionResult {
                            mid,
                            status: ActionStatus::Unknown,
                            detail: e.message.clone(),
                        },
                        false,
                        stop,
                        Some(e),
                    )
                }
            };
            result.stop = stop.or(if full {
                Some(BatchStop::BlacklistFull)
            } else if cancel.is_cancelled() {
                Some(BatchStop::Cancelled)
            } else {
                None
            });
            result.results.push(latest.clone());
            self.emit(BackendEvent::BatchRelationProgress(BatchProgressEvent {
                batch_id: result.batch_id,
                done: (index + 1) as u64,
                total: mids.len() as u64,
                latest,
                stop: result.stop,
                finished: result.stop.is_some() || index + 1 == mids.len(),
                error: err,
            }));
            if result.stop.is_some() {
                break;
            }
        }
        result.remaining = mids[result.results.len()..].to_vec();
        if matches!(
            result.stop,
            Some(BatchStop::BlacklistFull | BatchStop::PlatformLimit | BatchStop::SessionExpired)
        ) {
            storage::db(&self.store, |s| put(&s.db, "automatic", 0)).await?;
        }
        self.emit(BackendEvent::BatchRelationFinished(result.clone()));
        Ok(result)
    }
    pub(crate) async fn auto_one(&self) -> Result<()> {
        let _serial = self.accounts.lock().await;
        if self.stop.is_cancelled() || self.expired.load(Ordering::Acquire) {
            return Ok(());
        }
        let Some(login) = self.session().await? else {
            return Ok(());
        };
        let owner = login.mid;
        if self.follow_error.lock().unwrap().is_some() {
            return Ok(());
        }
        let target=storage::db(&self.store,move|s|{
            if number(&s.db,"automatic",0)?!=1 || !follow_state(&s.db,owner,None)?.complete{return Ok(None);}
            s.db.query_row("SELECT c.mid FROM blacklist_candidates c WHERE c.active=1 AND c.mid<>?1
            AND EXISTS(SELECT 1 FROM comments co JOIN detection_results d USING(rpid) JOIN detection_meta dm USING(rpid)
            WHERE co.mid=c.mid AND d.class IN ('AI_CONFIRMED','AI_LIKELY') AND dm.version=(SELECT max(id) FROM detection_versions))
            AND NOT EXISTS(SELECT 1 FROM remote_blacklist WHERE owner=?1 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM follow_whitelist WHERE owner=?1 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM manual_whitelist WHERE owner=?1 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM unblock_protection WHERE owner=?1 AND mid=c.mid AND until>?2)
            AND NOT EXISTS(SELECT 1 FROM candidate_reviews WHERE owner=?1 AND mid=c.mid)
            AND NOT EXISTS(SELECT 1 FROM account_actions WHERE owner=?1 AND mid=c.mid AND (action='block' OR action='unblock' AND auto=1 AND status='verified'))
            ORDER BY c.detected,c.mid LIMIT 1",params![owner,now()],|r|r.get::<_,i64>(0)).optional().storage()
        }).await?;
        let Some(mid) = target else { return Ok(()) };
        let (mut action, full, stop) = self
            .action(&login, mid, "block", false, true, &self.stop)
            .await?;
        if full && stop.is_none() && self.rotate(&login, mid, &self.stop).await? {
            (action, ..) = self
                .action(&login, mid, "block", false, true, &self.stop)
                .await?;
        }
        if full && action.status != ActionStatus::Verified {
            storage::db(&self.store, |s| put(&s.db, "automatic", 0)).await?;
        }
        Ok(())
    }

    async fn record_action(
        &self,
        owner: i64,
        mid: i64,
        kind: &'static str,
        auto: bool,
        status: &'static str,
        detail: String,
    ) -> Result<ActionResult> {
        let event=storage::db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            let time=now();
            tx.execute("INSERT INTO account_actions(owner,mid,action,status,detail,time,auto) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![owner,mid,kind,status,detail,time,auto]).storage()?;
            let id=tx.last_insert_rowid();
            audit(&tx,"关系操作记录",&format!("{mid} {detail}"))?;
            let name=tx.query_row("SELECT name FROM users WHERE mid=?1",[mid],|r|r.get(0)).optional().storage()?.unwrap_or_default();
            tx.commit().storage()?;
            Ok(AccountAction{id,mid,name,action:if kind=="block"{RelationshipOp::Block}else{RelationshipOp::Unblock},status:lists::action_status(status),detail,time,automatic:auto})
        }).await?;
        let r = ActionResult {
            mid,
            status: event.status,
            detail: event.detail.clone(),
        };
        self.emit(BackendEvent::ActionRecorded(event));
        Ok(r)
    }
    async fn update_cached(&self, owner: i64, mid: i64, attr: i64) -> Result<()> {
        storage::db(&self.store, move |s| cache(&s.db, owner, mid, attr)).await
    }
    async fn finish_action(
        &self,
        id: i64,
        owner: i64,
        mid: i64,
        attr: i64,
        status: &'static str,
        detail: String,
    ) -> Result<ActionResult> {
        let event=storage::db(&self.store,move|s|{
            let tx=s.db.transaction().storage()?;
            tx.execute("UPDATE account_actions SET status=?1,detail=?2 WHERE id=?3",params![status,detail,id]).storage()?;
            cache(&tx,owner,mid,attr)?;
            audit(&tx,"关系操作核验",&format!("{mid} {detail}"))?;
            let event=tx.query_row("SELECT action,time,auto,coalesce((SELECT name FROM users WHERE mid=?2),'') FROM account_actions WHERE id=?1",params![id,mid],|r|Ok(AccountAction{
                id,mid,name:r.get(3)?,action:if r.get::<_,String>(0)?=="block"{RelationshipOp::Block}else{RelationshipOp::Unblock},status:lists::action_status(status),detail,time:r.get(1)?,automatic:r.get(2)?
            })).storage()?;
            tx.commit().storage()?;
            Ok(event)
        }).await?;
        let r = ActionResult {
            mid,
            status: event.status,
            detail: event.detail.clone(),
        };
        self.emit(BackendEvent::ActionRecorded(event));
        Ok(r)
    }

    pub(crate) async fn names(
        &self,
        owner: AccountRef,
        mids: Vec<Mid>,
        scope: NameScope,
        cancel: Cancel,
    ) -> Result<BTreeMap<Mid, String>> {
        if mids.len() > 50 || mids.iter().any(|m| *m <= 0) {
            return Err(error(ErrorKind::InvalidInput, "最多查询 50 个有效账号"));
        }
        let cancel = self.linked(cancel);
        let login = self.require(owner).await?;
        let (mut known,missing)=storage::db(&self.store,move|s|{
            let mut known=BTreeMap::new();
            let mut missing=Vec::new();
            for mid in mids{
                let sql=if matches!(scope,NameScope::Manual){
                    "SELECT coalesce(u.name,'') FROM manual_whitelist p LEFT JOIN users u USING(mid) WHERE p.owner=?1 AND p.mid=?2"
                }else{"SELECT coalesce(u.name,'') FROM unblock_protection p LEFT JOIN users u USING(mid) WHERE p.owner=?1 AND p.mid=?2 AND p.until>unixepoch() LIMIT 1"};
                if let Some(name)=s.db.query_row(sql,params![owner.mid,mid],|r|r.get::<_,String>(0)).optional().storage()?{
                    if name.trim().is_empty(){missing.push(mid);}else{known.insert(mid,name);}
                }
            }
            Ok((known,missing))
        }).await?;
        if missing.is_empty() {
            return Ok(known);
        }
        let cards = self
            .bili
            .read(
                "/x/polymer/pc-electron/v1/user/cards",
                Query::from([(
                    "uids",
                    missing
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                )]),
                &login.credential,
                self.interval().await?,
                &cancel,
            )
            .await?;
        if self.epoch.load(Ordering::Acquire) != owner.epoch {
            return Err(error(ErrorKind::AccountChanged, "登录账号已变更"));
        }
        storage::db(&self.store,move|s|{
            for mid in missing{
                let v=&cards[mid.to_string()];
                if bili::id(&v["mid"])!=Some(mid){continue;}
                if let Some(name)=v["name"].as_str().filter(|v|!v.trim().is_empty()){
                    s.db.execute("INSERT INTO users(mid,name,face) VALUES(?1,?2,'') ON CONFLICT(mid) DO UPDATE SET name=excluded.name WHERE trim(users.name)=''",params![mid,name]).storage()?;
                    known.insert(mid,name.into());
                }
            }
            Ok(known)
        }).await
    }
}
fn count(v: &Value) -> Result<usize> {
    bili::id(v)
        .filter(|n| (0..=100000).contains(n))
        .map(|n| n as usize)
        .ok_or_else(bili::invalid_response)
}
fn cache(db: &Connection, owner: Mid, mid: Mid, attr: i64) -> Result<()> {
    if attr == 128 {
        db.execute("INSERT OR IGNORE INTO remote_blacklist SELECT ?1,?2,coalesce((SELECT name FROM users WHERE mid=?2),''),coalesce((SELECT face FROM users WHERE mid=?2),''),?3",params![owner,mid,now()]).storage()?;
    } else if matches!(attr, 0 | 2 | 6) {
        db.execute("INSERT INTO users(mid,name,face) SELECT mid,name,face FROM remote_blacklist WHERE owner=?1 AND mid=?2 AND trim(name)<>''
            ON CONFLICT(mid) DO UPDATE SET name=excluded.name WHERE trim(users.name)=''",params![owner,mid]).storage()?;
        db.execute(
            "DELETE FROM remote_blacklist WHERE owner=?1 AND mid=?2",
            params![owner, mid],
        )
        .storage()?;
    }
    Ok(())
}
fn add_unblock(db: &Connection, owner: Mid, mid: Mid) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO unblock_protection VALUES(?1,?2,'unblock',253402300799)",
        params![owner, mid],
    )
    .storage()?;
    Ok(())
}
pub(crate) fn follow_state(
    db: &Connection,
    owner: i64,
    warning: Option<String>,
) -> Result<FollowState> {
    let previous=db.query_row("SELECT status,error,expected FROM follow_sync_runs WHERE owner=?1 ORDER BY id DESC LIMIT 1",[owner],|r|
        Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,u64>(2)?))).optional().storage()?;
    let (status, detail, expected) = previous.unwrap_or_default();
    let count = db
        .query_row(
            "SELECT count(*) FROM follow_whitelist WHERE owner=?1",
            [owner],
            |r| r.get(0),
        )
        .storage()?;
    let last: Option<i64> = db
        .query_row(
            "SELECT max(finished) FROM follow_sync_runs WHERE owner=?1 AND status='ok'",
            [owner],
            |r| r.get(0),
        )
        .storage()?;
    let mut status = match status.as_str() {
        "ok" => FollowStatus::Ok,
        "running" => FollowStatus::Running,
        "failed" => FollowStatus::Failed,
        _ => FollowStatus::Waiting,
    };
    let stale = last.is_some_and(|t| now() - t > number(db, "sync_minutes", 5).unwrap_or(5) * 120);
    if matches!(status, FollowStatus::Ok) && (stale || warning.is_some()) {
        status = FollowStatus::Stale;
    }
    let complete = matches!(status, FollowStatus::Ok) && count == expected && last.is_some();
    let error = warning
        .or_else(|| stale.then(|| "关注快照已过期".into()))
        .or_else(|| (!detail.is_empty()).then_some(detail));
    Ok(FollowState {
        status,
        error,
        expected,
        count,
        last,
        complete,
    })
}

pub(crate) fn retention(
    db: &mut Connection,
    owner: i64,
    mids: Vec<i64>,
    retain: bool,
) -> Result<()> {
    valid_ids(&mids)?;
    let tx = db.transaction().storage()?;
    for mid in &mids {
        if retain {
            if !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM remote_blacklist WHERE owner=?1 AND mid=?2)",
                    params![owner, mid],
                    |r| r.get::<_, bool>(0),
                )
                .storage()?
            {
                return Err(error(
                    ErrorKind::NotFound,
                    "本地黑名单未包含该账号，请先同步",
                ));
            }
            tx.execute(
                "INSERT OR IGNORE INTO blacklist_retention VALUES(?1,?2)",
                params![owner, mid],
            )
            .storage()?;
        } else {
            tx.execute(
                "DELETE FROM blacklist_retention WHERE owner=?1 AND mid=?2",
                params![owner, mid],
            )
            .storage()?;
        }
    }
    audit(&tx, "设置保留拉黑", &mids.len().to_string())?;
    tx.commit().storage()
}
fn valid_ids(mids: &[i64]) -> Result<()> {
    if mids.is_empty() || mids.iter().any(|m| *m <= 0) {
        return Err(error(ErrorKind::InvalidInput, "账号 UID 无效"));
    }
    Ok(())
}
pub(crate) fn change_protection(
    db: &mut Connection,
    owner: i64,
    mid: i64,
    change: ProtectionChange,
) -> Result<()> {
    valid_ids(&[mid])?;
    let tx = db.transaction().storage()?;
    match change {
        ProtectionChange::AddManual { note } => {
            if note.len() > 1000 {
                return Err(error(ErrorKind::InvalidInput, "备注超过 1000 字节"));
            }
            tx.execute(
                "INSERT OR REPLACE INTO manual_whitelist VALUES(?1,?2,?3,?4)",
                params![owner, mid, note, now()],
            )
            .storage()?;
        }
        ProtectionChange::Remove(ProtectionKind::Manual) => {
            tx.execute(
                "DELETE FROM manual_whitelist WHERE owner=?1 AND mid=?2",
                params![owner, mid],
            )
            .storage()?;
        }
        ProtectionChange::Remove(kind) => {
            tx.execute(
                "DELETE FROM unblock_protection WHERE owner=?1 AND mid=?2 AND kind=?3",
                params![owner, mid, name_of(&kind)],
            )
            .storage()?;
        }
    }
    audit(&tx, "修改账号保护", &mid.to_string())?;
    tx.commit().storage()
}
pub(crate) fn import_manual(
    db: &mut Connection,
    owner: i64,
    input: &str,
    note: &str,
) -> Result<u64> {
    if note.len() > 1000 {
        return Err(error(ErrorKind::InvalidInput, "备注超过 1000 字节"));
    }
    let mids = lists::parse_ids(input)?;
    let tx = db.transaction().storage()?;
    let mut total = 0;
    for mid in mids {
        total += tx
            .execute(
                "INSERT OR IGNORE INTO manual_whitelist VALUES(?1,?2,?3,?4)",
                params![owner, mid, note, now()],
            )
            .storage()?;
    }
    audit(&tx, "批量导入手动白名单", &total.to_string())?;
    tx.commit().storage()?;
    Ok(total as u64)
}
pub(crate) fn review(db: &mut Connection, owner: i64, mid: i64, op: ReviewOp) -> Result<()> {
    valid_ids(&[mid])?;
    let tx = db.transaction().storage()?;
    match op {
        ReviewOp::Restore => {
            tx.execute(
                "DELETE FROM candidate_reviews WHERE owner=?1 AND mid=?2",
                params![owner, mid],
            )
            .storage()?;
        }
        _ => {
            if !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM blacklist_candidates WHERE mid=?1 AND active=1)",
                    [mid],
                    |r| r.get::<_, bool>(0),
                )
                .storage()?
            {
                return Err(error(ErrorKind::NotFound, "该账号已离开候选名单"));
            }
            let status = if matches!(op, ReviewOp::Ignore) {
                "ignore"
            } else {
                "false_positive"
            };
            tx.execute(
                "INSERT OR REPLACE INTO candidate_reviews VALUES(?1,?2,?3,?4)",
                params![owner, mid, status, now()],
            )
            .storage()?;
        }
    }
    audit(&tx, "复核拉黑候选", &mid.to_string())?;
    tx.commit().storage()
}
pub(crate) fn remove_protections(
    db: &mut Connection,
    owner: i64,
    mids: Vec<i64>,
    confirmed: bool,
) -> Result<u64> {
    if !confirmed {
        return Err(error(ErrorKind::ConfirmationRequired, "请确认批量解除保护"));
    }
    valid_ids(&mids)?;
    let tx = db.transaction().storage()?;
    let total=tx.execute("DELETE FROM unblock_protection WHERE owner=?1 AND kind='unblock' AND until>?2 AND mid IN (SELECT value FROM json_each(?3))",
        params![owner,now(),serde_json::to_string(&mids).storage()?]).storage()?;
    if total > 0 {
        audit(&tx, "批量解除取消拉黑保护", &total.to_string())?;
    }
    tx.commit().storage()?;
    Ok(total as u64)
}
