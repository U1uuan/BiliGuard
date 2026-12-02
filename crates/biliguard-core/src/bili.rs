use crate::storage::{Credential, check_cancel, error, now};
use biliguard_contract::*;
use md5::{Digest, Md5};
use reqwest::{Client, Response, header};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};
use tokio::{sync::Mutex, time::Instant};
use url::Url;

pub(crate) type Query = BTreeMap<&'static str, String>;
pub(crate) const PASSPORT: &str = "https://passport.bilibili.com";
pub(crate) const API: &str = "https://api.bilibili.com";
pub(crate) const WEB: &str = "https://www.bilibili.com";
pub(crate) const LIMIT: usize = 16 << 20;

pub(crate) struct Bili {
    pub client: Client,
    gate: Mutex<Instant>,
    avatars: Mutex<VecDeque<(Url, Vec<u8>)>>,
    #[cfg(test)]
    pub test_origin: Option<String>,
}
impl Bili {
    pub fn new() -> Result<Self> {
        Ok(Self {client:Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(15))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
            .build().map_err(network)?,gate:Mutex::new(Instant::now()),avatars:Mutex::new(VecDeque::new()),
            #[cfg(test)] test_origin:None})
    }

    pub async fn read(
        &self,
        path: &str,
        q: Query,
        c: &Credential,
        interval: Duration,
        cancel: &Cancel,
    ) -> Result<Value> {
        self.request(API, path, q, None, c, interval, cancel, None)
            .await
            .map(|v| v.0)
    }

    pub async fn request(
        &self,
        origin: &str,
        path: &str,
        q: Query,
        form: Option<Query>,
        c: &Credential,
        interval: Duration,
        cancel: &Cancel,
        deadline: Option<Instant>,
    ) -> Result<(Value, Credential)> {
        let mut gate = tokio::select! {biased; _=cancel.cancelled()=>return Err(cancelled()), v=self.gate.lock()=>v};
        wait(&mut gate, interval, cancel, deadline).await?;
        let r = self.send(origin, path, q, form, c, cancel).await?;
        let status = r.status();
        if !status.is_success() {
            let err = api_error(i32::from(status.as_u16()));
            if err.kind == ErrorKind::PlatformLimited || status.as_u16() == 503 {
                *gate = Instant::now() + Duration::from_secs(30);
            }
            return Err(err);
        }
        let cookies = cookies(&r);
        let bytes = body(r, LIMIT, cancel).await?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| invalid_response())?;
        let code = v["code"]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(invalid_response)?;
        if code != 0
            && !(code == -101
                && path == "/x/web-interface/nav"
                && c.session.is_empty()
                && v["data"]["wbi_img"].is_object())
        {
            let err = api_error(code);
            if err.kind == ErrorKind::PlatformLimited {
                *gate = Instant::now() + Duration::from_secs(30);
            }
            return Err(err);
        }
        Ok((v["data"].clone(), cookies))
    }

    async fn send(
        &self,
        origin: &str,
        path: &str,
        q: Query,
        form: Option<Query>,
        c: &Credential,
        cancel: &Cancel,
    ) -> Result<Response> {
        #[cfg(test)]
        let origin = self.test_origin.as_deref().unwrap_or(origin);
        let mut req = match form {
            Some(form) => self
                .client
                .post(format!("{origin}{path}"))
                .form(&form)
                .header(header::ORIGIN, WEB),
            None => self.client.get(format!("{origin}{path}")),
        }
        .query(&q)
        .header(header::REFERER, format!("{WEB}/"));
        if !c.session.is_empty() {
            req = req.header(
                header::COOKIE,
                format!(
                    "SESSDATA={}; bili_jct={}; DedeUserID={}",
                    c.session, c.csrf, c.uid
                ),
            );
        }
        tokio::select! {biased; _=cancel.cancelled()=>Err(cancelled()),r=req.send()=>r.map_err(network)}
    }

    pub async fn read_html(
        &self,
        path: &str,
        c: &Credential,
        interval: Duration,
        cancel: &Cancel,
    ) -> Result<Vec<u8>> {
        let mut gate = tokio::select! {biased; _=cancel.cancelled()=>return Err(cancelled()),g=self.gate.lock()=>g};
        wait(&mut gate, interval, cancel, None).await?;
        let resp = self.send(WEB, path, Query::new(), None, c, cancel).await?;
        if !resp.status().is_success() {
            let err = api_error(i32::from(resp.status().as_u16()));
            if err.kind == ErrorKind::PlatformLimited {
                *gate = Instant::now() + Duration::from_secs(30);
            }
            return Err(err);
        }
        body(resp, 256 << 10, cancel).await
    }

    pub async fn avatar(&self, input: &str, cancel: &Cancel) -> Result<Vec<u8>> {
        let url = Url::parse(input).map_err(|_| error(ErrorKind::InvalidInput, "头像 URL 无效"))?;
        let allowed = url
            .host_str()
            .is_some_and(|host| host.ends_with(".hdslb.com") || host.ends_with(".biliimg.com"));
        if !allowed
            || url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(error(ErrorKind::InvalidInput, "头像只支持 B 站 HTTPS 图床"));
        }
        check_cancel(cancel)?;
        if let Some(bytes) = self
            .avatars
            .lock()
            .await
            .iter()
            .find(|(u, _)| *u == url)
            .map(|(_, b)| b.clone())
        {
            return Ok(bytes);
        }
        let request = self
            .client
            .get(url.clone())
            .header(header::REFERER, format!("{WEB}/"))
            .timeout(Duration::from_secs(4));
        let resp = tokio::select! {biased; _=cancel.cancelled()=>return Err(cancelled()),r=request.send()=>r.map_err(network)?};
        if !resp.status().is_success() {
            return Err(api_error(i32::from(resp.status().as_u16())));
        }
        let bytes = body(resp, 2 << 20, cancel).await?;
        let mut cache = self.avatars.lock().await;
        while cache.iter().map(|(_, b)| b.len()).sum::<usize>() + bytes.len() > 16 << 20
            || cache.len() >= 128
        {
            cache.pop_front();
        }
        cache.push_back((url, bytes.clone()));
        Ok(bytes)
    }

    pub async fn identity(
        &self,
        c: &Credential,
        interval: Duration,
        cancel: &Cancel,
    ) -> Result<Value> {
        self.read("/x/web-interface/nav", Query::new(), c, interval, cancel)
            .await
    }
}

async fn wait(
    next: &mut Instant,
    interval: Duration,
    cancel: &Cancel,
    deadline: Option<Instant>,
) -> Result<()> {
    let stale = || error(ErrorKind::Conflict, "实时关系核验已过期，请重新确认");
    if deadline.is_some_and(|d| *next > d) {
        return Err(stale());
    }
    tokio::select! {biased; _=cancel.cancelled()=>return Err(cancelled()),_=tokio::time::sleep_until(*next)=>{}}
    if deadline.is_some_and(|d| Instant::now() > d) {
        return Err(stale());
    }
    *next = Instant::now() + interval;
    Ok(())
}
pub(crate) async fn body(mut response: Response, max: usize, cancel: &Cancel) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    loop {
        let bytes = tokio::select! {biased; _=cancel.cancelled()=>return Err(cancelled()),r=response.chunk()=>r.map_err(network)?};
        let Some(bytes) = bytes else {
            return Ok(output);
        };
        if output.len() + bytes.len() > max {
            return Err(error(ErrorKind::Upstream, "响应超过大小限制"));
        }
        output.extend_from_slice(&bytes);
    }
}
fn cookies(r: &Response) -> Credential {
    let mut c = Credential::default();
    for cookie in r.headers().get_all(header::SET_COOKIE) {
        let Some((name, value)) = cookie
            .to_str()
            .ok()
            .and_then(|s| s.split(';').next())
            .and_then(|s| s.split_once('='))
        else {
            continue;
        };
        match name.trim() {
            "SESSDATA" => c.session = value.into(),
            "bili_jct" => c.csrf = value.into(),
            "DedeUserID" => c.uid = value.into(),
            _ => {}
        }
    }
    c
}
pub(crate) fn id(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}
pub(crate) fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
pub(crate) fn invalid_response() -> ServiceError {
    error(ErrorKind::Upstream, "B 站响应格式异常")
}
pub(crate) fn cancelled() -> ServiceError {
    error(ErrorKind::Cancelled, "操作已取消")
}
pub(crate) fn network(e: reqwest::Error) -> ServiceError {
    error(
        if e.is_timeout() {
            ErrorKind::Timeout
        } else {
            ErrorKind::Upstream
        },
        "网络请求失败或超时",
    )
}
pub(crate) fn api_error(code: i32) -> ServiceError {
    let kind = match code {
        412 | 429 | 403 | -412 | -352 | -509 | -799 | -401 => ErrorKind::PlatformLimited,
        -101 => ErrorKind::SessionExpired,
        22008 => ErrorKind::BlacklistFull,
        _ => ErrorKind::Upstream,
    };
    let mut e = error(kind, format!("B 站接口返回代码 {code}"));
    e.upstream_code = Some(code);
    e
}

pub(crate) fn sign(q: &mut Query, nav: &Value) -> Result<()> {
    let key = |field: &str| -> Option<String> {
        let path = Url::parse(nav["wbi_img"][field].as_str()?).ok()?;
        let key = path.path_segments()?.next_back()?.strip_suffix(".png")?;
        (key.len() == 32 && key.is_ascii()).then(|| key.to_owned())
    };
    let img = key("img_url").ok_or_else(invalid_response)?;
    let sub = key("sub_url").ok_or_else(invalid_response)?;
    let source = img + &sub;
    let mix: [usize; 32] = [
        46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19,
        29, 28, 14, 39, 12, 38, 41, 13,
    ];
    q.insert("wts", now().to_string());
    for val in q.values_mut() {
        val.retain(|x| !"!'()*".contains(x));
    }
    let serialized = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(q.iter())
        .finish()
        .replace('+', "%20");
    let mut hash = Md5::new();
    hash.update(serialized);
    hash.update(mix.map(|i| source.as_bytes()[i]));
    q.insert("w_rid", format!("{:x}", hash.finalize()));
    Ok(())
}
