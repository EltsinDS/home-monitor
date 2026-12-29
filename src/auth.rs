use crate::{
    config::{Access, Role},
    now,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type HmacSha256 = Hmac<Sha256>;
const LINK_TTL: u64 = 180;
const MAX_LINKS: usize = 32;
struct LoginLink {
    secret_index: usize,
    expires: Instant,
}
struct Secret {
    id: String,
    role: Role,
    token: String,
}
pub struct Auth {
    required: bool,
    session_days: u64,
    secure: bool,
    cookie_path: String,
    secrets: Vec<Secret>,
    failed: Mutex<VecDeque<Instant>>,
    links: Mutex<HashMap<String, LoginLink>>,
}
#[derive(Clone, Copy, Debug)]
pub struct Identity {
    pub role: Role,
    pub cookie: bool,
    secret_index: usize,
}
#[derive(Deserialize)]
struct Login {
    token: String,
    #[serde(default = "remember_default")]
    remember: bool,
}
#[derive(Deserialize)]
struct Redeem {
    code: String,
}
fn remember_default() -> bool {
    true
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    s.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
        .collect()
}
fn equal(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}
fn mac(token: &str, message: &str) -> HmacSha256 {
    let mut h = HmacSha256::new_from_slice(token.as_bytes()).expect("HMAC accepts any key length");
    h.update(b"home-monitor/session/v1/");
    h.update(message.as_bytes());
    h
}
fn fail(code: StatusCode, text: &str) -> Response {
    (code, Json(json!({"error":text}))).into_response()
}
/// Require a non-simple request header to prevent cross-origin cookie-based actions.
pub fn csrf(headers: &HeaderMap) -> bool {
    headers
        .get("x-home-monitor-request")
        .is_some_and(|v| v == "1")
}

impl Auth {
    pub fn load(access: &Access) -> Result<Arc<Self>, Box<dyn std::error::Error + Send + Sync>> {
        Self::load_scoped(access, "/")
    }
    pub fn load_scoped(
        access: &Access,
        base_path: &str,
    ) -> Result<Arc<Self>, Box<dyn std::error::Error + Send + Sync>> {
        let mut secrets = Vec::new();
        for key in &access.keys {
            let token = fs::read_to_string(&key.file)
                .map_err(|e| format!("Cannot read access key {}: {e}", key.id))?
                .trim()
                .to_owned();
            if token.len() < 32 || token.len() > 256 || !token.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(format!(
                    "Access key {} must contain 32–256 printable ASCII characters",
                    key.id
                )
                .into());
            }
            if secrets.iter().any(|s: &Secret| equal(&s.token, &token)) {
                return Err("Duplicate access key secret".into());
            }
            secrets.push(Secret {
                id: key.id.clone(),
                role: key.role,
                token,
            });
        }
        Ok(Arc::new(Self {
            required: access.required,
            session_days: access.session_days,
            secure: access.secure_cookie,
            cookie_path: if base_path == "/" {
                "/".into()
            } else {
                format!("{base_path}/")
            },
            secrets,
            failed: Mutex::new(VecDeque::new()),
            links: Mutex::new(HashMap::new()),
        }))
    }
    fn cookie_name(&self) -> &str {
        if self.secure && self.cookie_path == "/" {
            "__Host-hm_session"
        } else if self.secure {
            "__Secure-hm_session"
        } else {
            "hm_session"
        }
    }
    fn key(&self, token: &str) -> Option<&Secret> {
        self.secrets.iter().find(|s| equal(&s.token, token))
    }
    fn sign(&self, secret: &Secret, expires: u64, nonce: &str) -> String {
        let message = format!("{}.{}.{}", secret.id, expires, nonce);
        format!(
            "{}.{}",
            message,
            hex(&mac(&secret.token, &message).finalize().into_bytes())
        )
    }
    fn verify(&self, value: &str, at: u64) -> Option<Identity> {
        if value.len() > 512 {
            return None;
        }
        let (message, signature) = value.rsplit_once('.')?;
        let mut parts = message.split('.');
        let id = parts.next()?;
        let expires = parts.next()?.parse::<u64>().ok()?;
        let nonce = parts.next()?;
        if parts.next().is_some()
            || nonce.len() != 32
            || expires <= at
            || expires > at.saturating_add(self.session_days * 86400)
        {
            return None;
        }
        let secret_index = self.secrets.iter().position(|k| k.id == id)?;
        let secret = &self.secrets[secret_index];
        let signature = decode_hex(signature)?;
        mac(&secret.token, message).verify_slice(&signature).ok()?;
        Some(Identity {
            role: secret.role,
            cookie: true,
            secret_index,
        })
    }
    pub fn identity(&self, headers: &HeaderMap) -> Option<Identity> {
        if let Some(header) = headers.get(header::AUTHORIZATION) {
            let key = header.to_str().ok()?.strip_prefix("Bearer ")?;
            return self
                .secrets
                .iter()
                .position(|s| equal(&s.token, key))
                .map(|secret_index| Identity {
                    role: self.secrets[secret_index].role,
                    cookie: false,
                    secret_index,
                });
        }
        let cookie = headers
            .get(header::COOKIE)?
            .to_str()
            .ok()?
            .split(';')
            .filter_map(|s| s.trim().split_once('='))
            .find(|(k, _)| *k == self.cookie_name())?
            .1;
        self.verify(cookie, now())
    }
    pub fn monitoring_allowed(&self, headers: &HeaderMap) -> bool {
        !self.required || self.identity(headers).is_some()
    }
    fn cookie(&self, value: &str, max_age: Option<u64>) -> HeaderValue {
        let mut cookie = format!(
            "{}={}; Path={}; HttpOnly; SameSite=Strict",
            self.cookie_name(),
            value,
            self.cookie_path
        );
        if self.secure {
            cookie.push_str("; Secure");
        }
        if let Some(age) = max_age {
            cookie.push_str(&format!("; Max-Age={age}"));
        }
        HeaderValue::from_str(&cookie).expect("session cookie uses ASCII")
    }
    fn clear_legacy_cookie(&self, response: &mut Response) {
        // Existing HTTP installs used a root-scoped cookie. Clear it when moving
        // to a subpath so signing out cannot reveal the older session again.
        if !self.secure && self.cookie_path != "/" {
            response.headers_mut().append(
                header::SET_COOKIE,
                HeaderValue::from_static(
                    "hm_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
                ),
            );
        }
    }
    pub(crate) fn confirm_owner(&self, key: &str, session: Option<Identity>) -> bool {
        self.admit_attempt()
            && self.key(key).is_some_and(|s| {
                s.role == Role::Owner
                    && session.is_none_or(|id| {
                        id.role == Role::Owner && self.secrets[id.secret_index].id == s.id
                    })
            })
    }
    fn admit_attempt(&self) -> bool {
        let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        let at = Instant::now();
        while failed
            .front()
            .is_some_and(|old| at.duration_since(*old) > Duration::from_secs(60))
        {
            failed.pop_front();
        }
        if failed.len() >= 30 {
            return false;
        }
        failed.push_back(at);
        true
    }
    fn issue_link(&self, identity: Identity) -> Result<String, StatusCode> {
        if !self.secure || identity.role != Role::Owner {
            return Err(StatusCode::FORBIDDEN);
        }
        let mut links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let at = Instant::now();
        links.retain(|_, link| link.expires > at);
        if links.len() >= MAX_LINKS {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let mut bytes = [0u8; 32];
        fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let code = hex(&bytes);
        links.insert(
            hex(&Sha256::digest(code.as_bytes())),
            LoginLink {
                secret_index: identity.secret_index,
                expires: at + Duration::from_secs(LINK_TTL),
            },
        );
        Ok(code)
    }
    fn redeem_link(&self, code: &str) -> Option<&Secret> {
        if !self.secure || code.len() != 64 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let at = Instant::now();
        links.retain(|_, link| link.expires > at);
        let link = links.remove(&hex(&Sha256::digest(code.as_bytes())))?;
        self.secrets.get(link.secret_index)
    }
    fn session(&self, headers: &HeaderMap) -> serde_json::Value {
        let identity = self.identity(headers);
        json!({"required":self.required,"authenticated":identity.is_some(),"role":identity.map(|i|i.role),"files":identity.is_some_and(|i|i.role.file_read()),"keys_configured":!self.secrets.is_empty(),"session_days":self.session_days,"login_links":self.secure && identity.is_some_and(|i| i.role == Role::Owner)})
    }
}
async fn login(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    Json(input): Json<Login>,
) -> Response {
    if !csrf(&headers) {
        return fail(StatusCode::FORBIDDEN, "Request header required");
    }
    if !auth.admit_attempt() {
        return fail(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many login attempts; try again in one minute",
        );
    }
    let Some(secret) = auth.key(&input.token) else {
        return fail(StatusCode::UNAUTHORIZED, "Invalid access key");
    };
    signed_login(&auth, secret, input.remember)
}
fn signed_login(auth: &Auth, secret: &Secret, remember: bool) -> Response {
    let mut nonce = [0u8; 16];
    if fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut nonce))
        .is_err()
    {
        return fail(StatusCode::SERVICE_UNAVAILABLE, "Session unavailable");
    }
    let seconds = if remember {
        auth.session_days * 86400
    } else {
        86400
    };
    let value = auth.sign(secret, now() + seconds, &hex(&nonce));
    let mut response =
        Json(json!({"authenticated":true,"role":secret.role,"files":secret.role.file_read()}))
            .into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        auth.cookie(&value, remember.then_some(seconds)),
    );
    auth.clear_legacy_cookie(&mut response);
    response
}
async fn issue_link(State(auth): State<Arc<Auth>>, headers: HeaderMap) -> Response {
    let Some(identity) = auth.identity(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "Access key required");
    };
    if identity.cookie && !csrf(&headers) {
        return fail(StatusCode::FORBIDDEN, "Request header required");
    }
    match auth.issue_link(identity) {
        Ok(code) => Json(json!({"code":code,"expires_in":LINK_TTL})).into_response(),
        Err(status) => fail(status, "Sign-in link unavailable"),
    }
}
async fn redeem_link(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    Json(input): Json<Redeem>,
) -> Response {
    if !csrf(&headers) {
        return fail(StatusCode::FORBIDDEN, "Request header required");
    }
    let Some(secret) = auth.redeem_link(&input.code) else {
        return fail(StatusCode::UNAUTHORIZED, "Invalid or expired sign-in link");
    };
    let response = signed_login(&auth, secret, true);
    if response.status().is_success() {
        println!("One-time sign-in link redeemed");
    }
    response
}
async fn session(State(auth): State<Arc<Auth>>, headers: HeaderMap) -> Json<serde_json::Value> {
    Json(auth.session(&headers))
}
async fn logout(State(auth): State<Arc<Auth>>, headers: HeaderMap) -> Response {
    if !csrf(&headers) {
        return fail(StatusCode::FORBIDDEN, "Request header required");
    }
    let mut response = Json(json!({"ok":true})).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, auth.cookie("", Some(0)));
    auth.clear_legacy_cookie(&mut response);
    response
}
pub async fn monitor_guard(
    State(auth): State<Arc<Auth>>,
    request: Request,
    next: Next,
) -> Response {
    if !auth.monitoring_allowed(request.headers()) {
        return fail(StatusCode::UNAUTHORIZED, "Access key required");
    }
    next.run(request).await
}
pub fn router(auth: Arc<Auth>) -> Router {
    Router::new()
        .route("/api/auth/session", get(session))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/link", post(issue_link))
        .route("/api/auth/redeem", post(redeem_link))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(auth)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_session_validated() {
        let mut auth = Auth {
            required: true,
            session_days: 30,
            secure: true,
            cookie_path: "/".into(),
            secrets: vec![
                Secret {
                    id: "owner".into(),
                    role: Role::Owner,
                    token: "a".repeat(64),
                },
                Secret {
                    id: "guest".into(),
                    role: Role::Viewer,
                    token: "b".repeat(64),
                },
            ],
            failed: Mutex::new(VecDeque::new()),
            links: Mutex::new(HashMap::new()),
        };
        let value = auth.sign(&auth.secrets[0], 1100, &"c".repeat(32));
        assert_eq!(auth.verify(&value, 1000).unwrap().role, Role::Owner);
        assert!(auth.verify(&value, 1100).is_none());
        assert!(
            auth.verify(&value.replace("owner", "guest"), 1000)
                .is_none()
        );
        assert!(
            auth.cookie(&value, Some(100))
                .to_str()
                .unwrap()
                .contains("HttpOnly; SameSite=Strict; Secure")
        );
        assert!(!auth.monitoring_allowed(&HeaderMap::new()));
        let owner = auth.verify(&value, 1000).unwrap();
        let guest = Identity {
            role: Role::Viewer,
            cookie: false,
            secret_index: 1,
        };
        assert_eq!(auth.issue_link(guest), Err(StatusCode::FORBIDDEN));
        assert!(auth.confirm_owner(&"a".repeat(64), Some(owner)));
        assert!(!auth.confirm_owner(&"b".repeat(64), Some(owner)));
        assert!(!auth.confirm_owner(&"a".repeat(64), Some(guest)));
        assert!(!auth.confirm_owner(&"b".repeat(64), None));
        let code = auth.issue_link(owner).unwrap();
        assert_eq!(auth.redeem_link(&code).unwrap().id, "owner");
        assert!(auth.redeem_link(&code).is_none());
        let expired = auth.issue_link(owner).unwrap();
        auth.links
            .lock()
            .unwrap()
            .get_mut(&hex(&Sha256::digest(expired.as_bytes())))
            .unwrap()
            .expires = Instant::now();
        assert!(auth.redeem_link(&expired).is_none());
        for _ in 0..MAX_LINKS {
            auth.issue_link(owner).unwrap();
        }
        assert_eq!(auth.issue_link(owner), Err(StatusCode::TOO_MANY_REQUESTS));
        auth.secure = false;
        assert_eq!(auth.issue_link(owner), Err(StatusCode::FORBIDDEN));
        auth.cookie_path = "/server-monitor/".into();
        let mut response = Json(json!({"ok":true})).into_response();
        response
            .headers_mut()
            .insert(header::SET_COOKIE, auth.cookie("", Some(0)));
        auth.clear_legacy_cookie(&mut response);
        let cookies: Vec<_> = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect();
        assert!(
            cookies
                .iter()
                .any(|cookie| cookie.contains("Path=/server-monitor/;"))
        );
        assert!(cookies.iter().any(|cookie| cookie.contains("Path=/;")));
    }
}
