use crate::{
    Core,
    bili::{self, PASSPORT, Query},
    storage::{self, Context, Credential, Session, audit, error, now, put, random},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use biliguard_contract::*;
use image::{DynamicImage, GrayImage};
use rsa::{Oaep, RsaPublicKey, pkcs8::DecodePublicKey};
use sha2::Sha256;
use std::io::Cursor;
use tokio::time::Instant;

pub(crate) struct Challenge {
    pub id: ChallengeId,
    key: String,
    expires: i64,
}
const PREFIX: &str = "/x/passport-login/web";
const REFRESH_PUBLIC_KEY: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDLgd2OAkcGVtoE3ThUREbio0EgUc/prcajMKXvkCKFCWhJYJcLkcM2DKKcSeFpD/j6Boy538YXnR6VhcuUJOhH2x71nzPjfdTcqMz7djHum0qSZA0AyCBDABUqCrfNgCiJ00Ra7GmRj+YCK1NJEuewlb40JNrRuoEUXpabUzGB8QIDAQAB";

fn png(url: &str) -> Result<Vec<u8>> {
    let code = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::M)
        .map_err(|_| error(ErrorKind::Internal, "生成二维码失败"))?;
    let width = code.width();
    let scale = 256 / (width + 8);
    if scale == 0 {
        return Err(error(ErrorKind::InvalidInput, "二维码内容过长"));
    }
    let pixels = width * scale;
    let start = (256 - pixels) / 2;
    let frame = GrayImage::from_fn(256, 256, |x, y| {
        let (x, y) = (x as usize, y as usize);
        let dark = x >= start
            && y >= start
            && x < start + pixels
            && y < start + pixels
            && code[((x - start) / scale, (y - start) / scale)] == qrcode::Color::Dark;
        image::Luma([if dark { 0 } else { 255 }])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(frame)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .io()?;
    Ok(bytes.into_inner())
}
fn logged(nav: &serde_json::Value, credential: Credential) -> Result<Session> {
    let mid = bili::id(&nav["mid"])
        .filter(|m| *m > 0)
        .ok_or_else(bili::invalid_response)?;
    if nav["isLogin"].as_bool() != Some(true)
        || credential.session.is_empty()
        || credential.csrf.is_empty()
        || !credential.uid.is_empty() && credential.uid != mid.to_string()
    {
        return Err(error(
            ErrorKind::AuthenticationRequired,
            "B 站登录身份核对失败",
        ));
    }
    let mut credential = credential;
    credential.uid = mid.to_string();
    Ok(Session {
        mid,
        name: bili::string(&nav["uname"]),
        face: bili::string(&nav["face"]),
        credential,
    })
}
impl Core {
    pub(crate) async fn new_login(&self, cancel: Cancel) -> Result<QrChallenge> {
        self.alive()?;
        let cancel = self.linked(cancel);
        let _account = self.accounts.lock().await;
        self.alive()?;
        let (data, _) = self
            .bili
            .request(
                PASSPORT,
                &format!("{PREFIX}/qrcode/generate"),
                Query::new(),
                None,
                &Credential::default(),
                self.interval().await?,
                &cancel,
                None,
            )
            .await?;
        let url = bili::string(&data["url"]);
        let key = bili::string(&data["qrcode_key"]);
        let parsed = url::Url::parse(&url).map_err(|_| bili::invalid_response())?;
        if parsed.scheme() != "https"
            || !matches!(
                parsed.host_str(),
                Some("passport.bilibili.com" | "account.bilibili.com")
            )
            || parsed.port().is_some()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || key.is_empty()
        {
            return Err(bili::invalid_response());
        }
        let challenge = QrChallenge {
            id: u64::from_ne_bytes(random()?),
            url: url.clone(),
            png: png(&url)?,
            expires: now() + 180,
        };
        *self.challenge.lock().await = Some(Challenge {
            id: challenge.id,
            key,
            expires: challenge.expires,
        });
        self.emit(BackendEvent::QrLoginStateChanged(QrLoginEvent::Ready(
            challenge.clone(),
        )));
        Ok(challenge)
    }
    pub(crate) async fn login_result(
        &self,
        id: ChallengeId,
        cancel: Cancel,
    ) -> Result<LoginStatus> {
        self.alive()?;
        let cancel = self.linked(cancel);
        let _account = self.accounts.lock().await;
        self.alive()?;
        let res = self.poll_login_locked(id, &cancel).await;
        let event = match &res {
            Ok(status) => QrLoginEvent::Status {
                id,
                status: status.clone(),
            },
            Err(e) => QrLoginEvent::Failed {
                id,
                error: e.clone(),
            },
        };
        self.emit(BackendEvent::QrLoginStateChanged(event));
        res
    }
    async fn poll_login_locked(&self, id: ChallengeId, cancel: &Cancel) -> Result<LoginStatus> {
        let mut current = self.challenge.lock().await;
        let Some(challenge) = current
            .as_ref()
            .filter(|q| q.id == id && q.expires >= now())
        else {
            return Ok(LoginStatus::Expired);
        };
        let wait = self.interval().await?;
        let (data, mut c) = self
            .bili
            .request(
                PASSPORT,
                &format!("{PREFIX}/qrcode/poll"),
                Query::from([("qrcode_key", challenge.key.clone())]),
                None,
                &Credential::default(),
                wait,
                cancel,
                None,
            )
            .await?;
        match data["code"].as_i64() {
            Some(86101) => Ok(LoginStatus::Waiting),
            Some(86090) => Ok(LoginStatus::Scanned),
            Some(86038) => {
                *current = None;
                Ok(LoginStatus::Expired)
            }
            Some(0) => {
                *current = None;
                c.refresh_token = bili::string(&data["refresh_token"]);
                let nav = self.bili.identity(&c, wait, cancel).await?;
                let login = logged(&nav, c)?;
                let mid = login.mid;
                storage::db(&self.store, move |s| s.save_session(&login, true)).await?;
                let r = AccountRef {
                    mid,
                    epoch: self.next_epoch(),
                };
                self.expired
                    .store(false, std::sync::atomic::Ordering::Release);
                *self.cookie_error.lock().unwrap() = None;
                *self.follow_error.lock().unwrap() = Some("新会话正在等待完整关注同步".into());
                *self.follow_next.lock().unwrap() = Instant::now();
                self.follow_wake.notify_one();
                Ok(LoginStatus::Logged(r))
            }
            Some(code) => Err(bili::api_error(code as i32)),
            None => Err(bili::invalid_response()),
        }
    }
    pub(crate) async fn cancel_challenge(&self, id: ChallengeId) -> Result<()> {
        let mut g = self.challenge.lock().await;
        if g.as_ref().is_some_and(|q| q.id == id) {
            *g = None;
        }
        Ok(())
    }
    pub(crate) async fn clear_login(&self) -> Result<()> {
        self.alive()?;
        let _account = self.accounts.lock().await;
        self.alive()?;
        storage::db(&self.store, |s| {
            let tx = s.db.transaction().storage()?;
            tx.execute("DELETE FROM account_sessions", []).storage()?;
            put(&tx, "automatic", 0)?;
            audit(&tx, "退出本地登录", "已删除本地会话")?;
            tx.commit().storage()
        })
        .await?;
        *self.challenge.lock().await = None;
        self.next_epoch();
        self.expired
            .store(false, std::sync::atomic::Ordering::Release);
        *self.follow_error.lock().unwrap() = None;
        *self.cookie_error.lock().unwrap() = None;
        Ok(())
    }
    pub(crate) async fn renew(&self) -> Result<()> {
        let _account = self.accounts.lock().await;
        if self.stop.is_cancelled() {
            return Ok(());
        }
        let Some(mut login) = self.session().await? else {
            return Ok(());
        };
        if login.credential.refresh_token.is_empty()
            || self.expired.load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(());
        }
        let wait = self.interval().await?;
        let cancel = &self.stop;
        if login.credential.pending_confirm.is_empty() {
            let (data, _) = self
                .bili
                .request(
                    PASSPORT,
                    &format!("{PREFIX}/cookie/info"),
                    Query::new(),
                    None,
                    &login.credential,
                    wait,
                    cancel,
                    None,
                )
                .await?;
            match data["refresh"].as_bool() {
                Some(false) => return Ok(()),
                None => return Err(bili::invalid_response()),
                _ => {}
            }
            let ts = bili::id(&data["timestamp"])
                .filter(|v| *v > 0)
                .ok_or_else(bili::invalid_response)?;
            let rsa =
                RsaPublicKey::from_public_key_der(&STANDARD.decode(REFRESH_PUBLIC_KEY).storage()?)
                    .storage()?;
            let encrypted = rsa
                .encrypt(
                    &mut rsa::rand_core::OsRng,
                    Oaep::new::<Sha256>(),
                    format!("refresh_{ts}").as_bytes(),
                )
                .storage()?;
            let html = self
                .bili
                .read_html(
                    &format!("/correspond/1/{}", hex::encode(encrypted)),
                    &login.credential,
                    wait,
                    cancel,
                )
                .await?;
            let html = String::from_utf8_lossy(&html);
            let re = regex::Regex::new(
                r#"(?i)<div\b[^>]*\bid\s*=\s*["']1-name["'][^>]*>\s*([0-9a-z_-]{16,256})\s*</div>"#,
            )
            .unwrap();
            let ticket = re.captures(&html).ok_or_else(bili::invalid_response)?;
            let form = Query::from([
                ("csrf", login.credential.csrf.clone()),
                ("refresh_csrf", ticket[1].into()),
                ("source", "main_web".into()),
                ("refresh_token", login.credential.refresh_token.clone()),
            ]);
            let (data, mut c) = self
                .bili
                .request(
                    PASSPORT,
                    &format!("{PREFIX}/cookie/refresh"),
                    Query::new(),
                    Some(form),
                    &login.credential,
                    wait,
                    cancel,
                    None,
                )
                .await?;
            if data["status"].as_i64() != Some(0) || c.uid != login.mid.to_string() {
                return Err(bili::invalid_response());
            }
            c.refresh_token = bili::string(&data["refresh_token"]);
            if c.refresh_token.is_empty() {
                return Err(bili::invalid_response());
            }
            c.pending_confirm = login.credential.refresh_token.clone();
            let nav = self.bili.identity(&c, wait, cancel).await?;
            let next = logged(&nav, c)?;
            if next.mid != login.mid {
                return Err(bili::invalid_response());
            }
            login = storage::db(&self.store, move |s| {
                s.save_session(&next, false)?;
                Ok(next)
            })
            .await?;
        }
        let form = Query::from([
            ("csrf", login.credential.csrf.clone()),
            ("refresh_token", login.credential.pending_confirm.clone()),
        ]);
        self.bili
            .request(
                PASSPORT,
                &format!("{PREFIX}/confirm/refresh"),
                Query::new(),
                Some(form),
                &login.credential,
                wait,
                cancel,
                None,
            )
            .await?;
        zeroize::Zeroize::zeroize(&mut login.credential.pending_confirm);
        storage::db(&self.store, move |s| s.save_session(&login, false)).await
    }
    pub(crate) async fn report_cookie_error(&self, e: Option<ServiceError>) -> Result<()> {
        *self.cookie_error.lock().unwrap() =
            e.as_ref().map(|e| format!("登录续期失败：{}", e.message));
        if let Some(e) = e {
            if e.kind == ErrorKind::SessionExpired {
                self.expired
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            storage::db(&self.store, |s| put(&s.db, "automatic", 0)).await?;
        }
        Ok(())
    }
}
