//! Persistent local threshold alerts and opt-in outbound notification channels.
mod messages;
mod retry;
use crate::{
    auth::{Auth, csrf},
    config::Role,
    now, state_file,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Mutex, Semaphore},
    time::{interval, timeout},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    metric: String,
    enabled: bool,
    #[serde(default)]
    below: bool,
    threshold: f64,
    duration_seconds: u64,
    hysteresis: f64,
}
impl Rule {
    fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !self.metric.is_empty()
            && self.metric.len() <= 256
            && !self.metric.chars().any(char::is_control)
            && self.metric.matches('*').count() <= 1
            && self.threshold.is_finite()
            && self.hysteresis.is_finite()
            && self.hysteresis >= 0.0
            && self.duration_seconds <= 86400
    }
    fn matches(&self, metric: &str) -> bool {
        if let Some((start, end)) = self.metric.split_once('*') {
            metric.len() >= start.len() + end.len()
                && metric.starts_with(start)
                && metric.ends_with(end)
        } else {
            self.metric == metric
        }
    }
    fn triggered(&self, value: f64) -> bool {
        if self.below {
            value <= self.threshold
        } else {
            value >= self.threshold
        }
    }
    fn recovered(&self, value: f64) -> bool {
        if self.below {
            value > self.threshold + self.hysteresis
        } else {
            value < self.threshold - self.hysteresis
        }
    }
}
fn default_rules() -> Vec<Rule> {
    [
        ("cpu-temp", "cpu.temperature", 85., 60, 3., false, true),
        ("gpu-temp", "gpu.*.temperature", 85., 60, 3., false, true),
        ("memory", "memory.usage", 90., 120, 5., false, true),
        (
            "disk-space",
            "filesystem.*.usage",
            90.,
            120,
            3.,
            false,
            true,
        ),
        ("disk-temp", "disk.*.temperature", 65., 60, 3., false, true),
        ("cpu-load", "cpu.usage", 95., 300, 5., false, true),
        ("fan-stop", "fan.*.rpm", 1., 60, 100., true, false),
        ("services", "services.failed", 1., 60, 0., false, true),
        (
            "collector-stale",
            "collector.stale",
            1.,
            60,
            0.,
            false,
            true,
        ),
    ]
    .into_iter()
    .map(
        |(id, metric, threshold, duration_seconds, hysteresis, below, enabled)| Rule {
            id: id.into(),
            metric: metric.into(),
            threshold,
            duration_seconds,
            hysteresis,
            below,
            enabled,
        },
    )
    .collect()
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Telegram {
    enabled: bool,
    token: String,
    chat_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_thread_id: Option<i32>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Webhook {
    enabled: bool,
    url: String,
    format: WebhookFormat,
}
#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WebhookFormat {
    #[default]
    Json,
    Discord,
    Slack,
    Ntfy,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct AlertSettings {
    revision: u64,
    enabled: bool,
    rules: Vec<Rule>,
    telegram: Telegram,
    webhook: Webhook,
}
impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            revision: 0,
            enabled: true,
            rules: default_rules(),
            telegram: Telegram::default(),
            webhook: Webhook::default(),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsInput {
    revision: u64,
    enabled: bool,
    rules: Vec<Rule>,
    telegram: TelegramInput,
    webhook: WebhookInput,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TelegramInput {
    enabled: bool,
    chat_id: String,
    #[serde(default, deserialize_with = "present_topic")]
    message_thread_id: Option<Option<i32>>,
    token: Option<String>,
}
// An omitted topic preserves the route for older clients. Explicit null clears it.
fn present_topic<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<i32>>, D::Error> {
    Option::<i32>::deserialize(deserializer).map(Some)
}
impl TelegramInput {
    fn resolve(self, previous: &Telegram) -> Telegram {
        let topic = self.message_thread_id.unwrap_or_else(|| {
            if self.chat_id == previous.chat_id {
                previous.message_thread_id
            } else {
                None
            }
        });
        Telegram {
            enabled: self.enabled,
            token: self.token.unwrap_or_else(|| previous.token.clone()),
            chat_id: self.chat_id,
            message_thread_id: topic,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WebhookInput {
    enabled: bool,
    format: WebhookFormat,
    url: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Event {
    #[serde(skip)]
    units: Vec<String>,
    timestamp: u64,
    rule: String,
    metric: String,
    value: f64,
    threshold: f64,
    active: bool,
}
#[derive(Clone, Deserialize, Serialize)]
struct Active {
    // Recovery needs fresh evidence after a restart or a missing measurement.
    #[serde(skip)]
    recovering_since: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    units: Vec<String>,
    rule: String,
    metric: String,
    since: u64,
    value: f64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    settings: AlertSettings,
    active: BTreeMap<String, Active>,
    events: VecDeque<Event>,
    last_delivery: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    retries: BTreeMap<String, retry::Retry>,
    #[serde(skip)]
    pending: BTreeMap<String, u64>,
}
struct Alerts {
    auth: Arc<Auth>,
    file: Option<PathBuf>,
    snapshot: PathBuf,
    data: Mutex<Stored>,
    outbound: Semaphore,
}
fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error":code}))).into_response()
}
fn owner(auth: &Auth, headers: &HeaderMap, mutation: bool) -> bool {
    auth.identity(headers)
        .is_some_and(|i| i.role == Role::Owner && (!mutation || !i.cookie || csrf(headers)))
}
fn valid_token(token: &str) -> bool {
    let Some((id, secret)) = token.split_once(':') else {
        return false;
    };
    token.len() <= 200
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_digit())
        && secret.len() >= 15
        && secret
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}
fn valid_webhook(value: &str, format: WebhookFormat) -> bool {
    if value.len() > 2048 {
        return false;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url
            .host_str()
            .is_some_and(|h| h.parse::<IpAddr>().is_ok() || h == "localhost" || !h.contains('.'))
    {
        return false;
    }
    match format {
        WebhookFormat::Discord => {
            url.host_str() == Some("discord.com") && url.path().starts_with("/api/webhooks/")
        }
        WebhookFormat::Slack => {
            url.host_str() == Some("hooks.slack.com") && url.path().starts_with("/services/")
        }
        _ => true,
    }
}
fn valid_settings(s: &AlertSettings) -> bool {
    let mut ids = HashSet::new();
    s.rules.len() <= 32
        && s.rules
            .iter()
            .all(|rule| rule.valid() && ids.insert(&rule.id))
        && (s.telegram.token.is_empty() || valid_token(&s.telegram.token))
        && (s.telegram.chat_id.is_empty() || s.telegram.chat_id.parse::<i64>().is_ok())
        && s.telegram
            .message_thread_id
            .is_none_or(|id| id > 0 && !s.telegram.chat_id.is_empty())
        && (!s.telegram.enabled
            || valid_token(&s.telegram.token) && s.telegram.chat_id.parse::<i64>().is_ok())
        && (s.webhook.url.is_empty() || valid_webhook(&s.webhook.url, s.webhook.format))
        && (!s.webhook.enabled || valid_webhook(&s.webhook.url, s.webhook.format))
}
fn public_settings(s: &AlertSettings) -> Value {
    json!({"revision":s.revision,"enabled":s.enabled,"rules":s.rules,
        "telegram":{"enabled":s.telegram.enabled,"token_configured":!s.telegram.token.is_empty(),"chat_id":s.telegram.chat_id,"message_thread_id":s.telegram.message_thread_id},
        "webhook":{"enabled":s.webhook.enabled,"url_configured":!s.webhook.url.is_empty(),"format":s.webhook.format}})
}
fn persist(state: &Alerts, data: &Stored) -> bool {
    state
        .file
        .as_ref()
        .is_some_and(|file| state_file::save(file, data).is_ok())
}
async fn get_alerts(State(state): State<Arc<Alerts>>, headers: HeaderMap) -> Response {
    if !owner(&state.auth, &headers, false) {
        return error(StatusCode::FORBIDDEN, "accessDenied");
    }
    let data = state.data.lock().await;
    Json(json!({"settings":public_settings(&data.settings),"active":data.active.values().collect::<Vec<_>>(),"events":data.events,"last_delivery":data.last_delivery,"available":state.file.is_some()})).into_response()
}
async fn save_alerts(
    State(state): State<Arc<Alerts>>,
    headers: HeaderMap,
    Json(input): Json<SettingsInput>,
) -> Response {
    if !owner(&state.auth, &headers, true) {
        return error(StatusCode::FORBIDDEN, "accessDenied");
    }
    if state.file.is_none() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    }
    let mut data = state.data.lock().await;
    if input.revision != data.settings.revision {
        return error(StatusCode::CONFLICT, "settingsConflict");
    }
    let next = AlertSettings {
        revision: data.settings.revision.saturating_add(1),
        enabled: input.enabled,
        rules: input.rules,
        telegram: input.telegram.resolve(&data.settings.telegram),
        webhook: Webhook {
            enabled: input.webhook.enabled,
            format: input.webhook.format,
            url: input
                .webhook
                .url
                .unwrap_or_else(|| data.settings.webhook.url.clone()),
        },
    };
    if !valid_settings(&next) {
        return error(StatusCode::BAD_REQUEST, "invalidAlertSettings");
    }
    let old = data.settings.clone();
    let mut updated = data.clone();
    updated.settings = next;
    // A settings revision is a delivery boundary, including topic and token changes.
    updated.retries.clear();
    // Preserve alert state for unchanged rules; changed/disabled rules start a new dwell interval.
    let unchanged: HashSet<_> = updated
        .settings
        .rules
        .iter()
        .filter(|rule| rule.enabled && old.rules.contains(rule))
        .map(|rule| rule.id.clone())
        .collect();
    if !updated.settings.enabled {
        updated.active.clear();
        updated.pending.clear();
    } else {
        updated.active.retain(|_, a| unchanged.contains(&a.rule));
        updated.pending.retain(|key, _| {
            key.split_once('|')
                .is_some_and(|(id, _)| unchanged.contains(id))
        });
    }
    if !persist(&state, &updated) {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "operationFailed");
    }
    *data = updated;
    Json(public_settings(&data.settings)).into_response()
}
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, _, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_broadcast()
                || v.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 192 && b == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(v) => v
            .to_ipv4_mapped()
            .map(|v: Ipv4Addr| public_ip(v.into()))
            .unwrap_or_else(|| {
                let segments = v.segments();
                (segments[0] & 0xe000) == 0x2000 && !(segments[0] == 0x2001 && segments[1] == 0xdb8)
            }),
    }
}
fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
}
async fn webhook_client(url: &Url) -> Result<Client, &'static str> {
    let host = url.host_str().ok_or("invalidWebhook")?;
    let addresses = timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, url.port_or_known_default().unwrap_or(443))),
    )
    .await
    .map_err(|_| "deliveryFailed")?
    .map_err(|_| "deliveryFailed")?
    .take(16)
    .collect::<Vec<_>>();
    if addresses.is_empty() || addresses.iter().any(|a| !public_ip(a.ip())) {
        return Err("invalidWebhook");
    }
    client_builder()
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| "deliveryFailed")
}
#[derive(Debug, PartialEq)]
enum TelegramFailure {
    Invalid,
    Failed,
    Retry(u64),
}

fn telegram_response(status: StatusCode, data: Value) -> Result<Value, TelegramFailure> {
    let code = data["error_code"].as_u64();
    if status == StatusCode::TOO_MANY_REQUESTS || code == Some(429) {
        return Err(TelegramFailure::Retry(
            data["parameters"]["retry_after"].as_u64().unwrap_or(30),
        ));
    }
    if status.is_server_error() || code.is_some_and(|n| (500..600).contains(&n)) {
        return Err(TelegramFailure::Retry(0));
    }
    if !status.is_success() || data["ok"] != true {
        return Err(TelegramFailure::Failed);
    }
    Ok(data)
}

async fn telegram_call(token: &str, method: &str, body: Value) -> Result<Value, TelegramFailure> {
    use TelegramFailure::{Failed, Invalid, Retry};
    if !valid_token(token) {
        return Err(Invalid);
    }
    let client = client_builder().build().map_err(|_| Failed)?;
    let url = format!("https://api.telegram.org/bot{token}/{method}");
    let mut response = client
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|err| if err.is_connect() { Retry(0) } else { Failed })?;
    let status = response.status();
    if status.is_server_error() {
        return Err(Retry(0));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failed)? {
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return Err(Failed);
        }
        bytes.extend(chunk);
    }
    telegram_response(
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
async fn telegram_chats(State(state): State<Arc<Alerts>>, headers: HeaderMap) -> Response {
    if !owner(&state.auth, &headers, true) {
        return error(StatusCode::FORBIDDEN, "accessDenied");
    }
    let Ok(_permit) = state.outbound.try_acquire() else {
        return error(StatusCode::TOO_MANY_REQUESTS, "busy");
    };
    let token = state.data.lock().await.settings.telegram.token.clone();
    match telegram_call(
        &token,
        "getUpdates",
        json!({"limit":20,"timeout":0,"allowed_updates":["message"]}),
    )
    .await
    {
        Ok(data) => {
            let mut chats = BTreeMap::new();
            for update in data["result"].as_array().into_iter().flatten() {
                let chat = &update["message"]["chat"];
                if let Some(id) = chat["id"].as_i64() {
                    let name = chat["title"]
                        .as_str()
                        .or_else(|| chat["first_name"].as_str())
                        .or_else(|| chat["username"].as_str())
                        .unwrap_or("Telegram");
                    chats.insert(id, json!({"id":id.to_string(),"name":name}));
                }
            }
            Json(json!(chats.into_values().collect::<Vec<_>>())).into_response()
        }
        Err(TelegramFailure::Invalid) => error(StatusCode::BAD_GATEWAY, "invalidAlertSettings"),
        Err(_) => error(StatusCode::BAD_GATEWAY, "deliveryFailed"),
    }
}
fn telegram_message(channel: &Telegram, text: &str) -> Value {
    let mut body = json!({"chat_id":channel.chat_id,"text":text,"disable_web_page_preview":true});
    if let Some(topic) = channel.message_thread_id {
        body["message_thread_id"] = json!(topic);
    }
    body
}

fn alert_payload(hostname: &str, text: &str, events: &[Event], test: bool) -> Value {
    json!({"schema_version":1,"source":"home-monitor","hostname":hostname,
        "test":test,"events":events,"message":text})
}

async fn deliver(
    s: &AlertSettings,
    hostname: &str,
    text: &str,
    events: &[Event],
    test: bool,
) -> (String, Option<u64>) {
    let mut retry_delay = None;
    let mut results = Vec::new();
    let ru = std::env::var("HOME_MONITOR_TELEGRAM_LANGUAGE").as_deref() == Ok("ru");
    if s.telegram.enabled {
        let names = messages::include_names();
        let view = messages::Presentation::telegram(ru, names);
        let notification = messages::card(hostname, events, ru, names, 4000, &view);
        let body = telegram_message(&s.telegram, &notification);
        let result = telegram_call(&s.telegram.token, "sendMessage", body).await;
        if let Err(TelegramFailure::Retry(delay)) = &result {
            retry_delay = Some(*delay);
        }
        results.push(if result.is_ok() {
            "Telegram: OK"
        } else {
            "Telegram: failed"
        });
    }
    if s.webhook.enabled {
        let result=async{
            if !valid_webhook(&s.webhook.url,s.webhook.format){return Err("invalidWebhook")}
            let url=Url::parse(&s.webhook.url).map_err(|_|"invalidWebhook")?;
            let client=webhook_client(&url).await?;
            let request=client.post(url);
            let request=match s.webhook.format{
                WebhookFormat::Json=>request.json(&alert_payload(hostname, text, events, test)),
                WebhookFormat::Discord=>request.json(&json!({"content":messages::render(hostname,events,false,false,1900),"allowed_mentions":{"parse":[]}})),
                WebhookFormat::Slack=>request.json(&json!({"text":messages::render(hostname,events,false,false,4000)})),
                WebhookFormat::Ntfy=>request.body(messages::render(hostname,events,false,false,1000)).header("Content-Type","text/plain"),
            };
            let response=request.send().await.map_err(|_|"deliveryFailed")?;
            if !response.status().is_success(){return Err("deliveryFailed")}
            Ok(())
        }.await;
        results.push(if result.is_ok() {
            "Webhook: OK"
        } else {
            "Webhook: failed"
        });
    }
    let summary = if results.is_empty() {
        "No notification channels".into()
    } else {
        results.join(" · ")
    };
    (summary, retry_delay)
}
async fn test_delivery(State(state): State<Arc<Alerts>>, headers: HeaderMap) -> Response {
    if !owner(&state.auth, &headers, true) {
        return error(StatusCode::FORBIDDEN, "accessDenied");
    }
    let Ok(_permit) = state.outbound.try_acquire() else {
        return error(StatusCode::TOO_MANY_REQUESTS, "busy");
    };
    let settings = state.data.lock().await.settings.clone();
    if !settings.telegram.enabled && !settings.webhook.enabled {
        return error(StatusCode::CONFLICT, "noChannels");
    }
    let hostname = read_snapshot(&state).await["hostname"]
        .as_str()
        .unwrap_or("Home Monitor")
        .to_owned();
    let (result, _) = deliver(
        &settings,
        &hostname,
        &format!("Home Monitor — test notification\n{hostname}"),
        &[],
        true,
    )
    .await;
    let mut data = state.data.lock().await;
    data.last_delivery = Some(result.clone());
    let _ = persist(&state, &data);
    Json(json!({"result":result})).into_response()
}
async fn read_snapshot(state: &Alerts) -> Value {
    tokio::fs::read(&state.snapshot)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}
fn evaluate(data: &mut Stored, snapshot: &Value, at: u64) -> (Vec<Event>, HashSet<String>) {
    if !data.settings.enabled {
        return (vec![], HashSet::new());
    }
    let stale = snapshot["timestamp"].as_u64().is_none_or(|t| {
        at.saturating_sub(t) > 30.max(snapshot["sampling_seconds"].as_u64().unwrap_or(5) * 3)
    });
    let mut metrics: BTreeMap<String, f64> = if stale {
        BTreeMap::new()
    } else {
        snapshot["metrics"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
            .collect()
    };
    metrics.insert("collector.stale".into(), if stale { 1. } else { 0. });
    let mut out = Vec::new();
    let mut observed = HashSet::new();
    for rule in data.settings.rules.iter().filter(|r| r.enabled) {
        for (metric, value) in metrics.iter().filter(|(k, _)| rule.matches(k)).take(128) {
            let key = format!("{}|{}", rule.id, metric);
            observed.insert(key.clone());
            if let Some(active) = data.active.get_mut(&key) {
                active.value = *value;
                if !rule.recovered(*value) {
                    active.recovering_since = None;
                    continue;
                }
                // A failed oneshot leaves the failed state during every retry, even
                // if the new run will fail. Use sample time, not repeated polls.
                if metric == "services.failed" && !rule.below {
                    let sampled = snapshot["timestamp"].as_u64().unwrap_or(at).min(at);
                    if snapshot["services"].as_array().is_some_and(|units| {
                        units.iter().any(|unit| {
                            unit["active"] == "activating"
                                && active.units.iter().any(|name| unit["unit"] == *name)
                        })
                    }) {
                        active.recovering_since = Some(sampled);
                        continue;
                    }
                    let since = active.recovering_since.get_or_insert(sampled);
                    if sampled.saturating_sub(*since) < 30 {
                        continue;
                    }
                }
                let units = active.units.clone();
                data.active.remove(&key);
                data.pending.remove(&key);
                out.push(Event {
                    timestamp: at,
                    rule: rule.id.clone(),
                    metric: metric.clone(),
                    value: *value,
                    threshold: rule.threshold,
                    active: false,
                    units,
                });
            } else if rule.triggered(*value) {
                let since = *data.pending.entry(key.clone()).or_insert(at);
                if at.saturating_sub(since) >= rule.duration_seconds && data.active.len() < 256 {
                    let units = if metric == "services.failed" && messages::include_names() {
                        messages::failed_units(snapshot)
                    } else {
                        Vec::new()
                    };
                    data.active.insert(
                        key.clone(),
                        Active {
                            recovering_since: None,
                            units: units.clone(),
                            rule: rule.id.clone(),
                            metric: metric.clone(),
                            since,
                            value: *value,
                        },
                    );
                    data.pending.remove(&key);
                    out.push(Event {
                        timestamp: at,
                        rule: rule.id.clone(),
                        metric: metric.clone(),
                        value: *value,
                        threshold: rule.threshold,
                        active: true,
                        units,
                    });
                }
            } else {
                data.pending.remove(&key);
            }
        }
    }
    for (key, active) in &mut data.active {
        if !observed.contains(key) {
            active.recovering_since = None;
        }
    }
    data.pending.retain(|key, _| observed.contains(key));
    for event in &out {
        data.events.push_front(event.clone());
    }
    data.events.truncate(200);
    (out, observed)
}
async fn monitor(state: Arc<Alerts>) {
    let mut tick = interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let Ok(_permit) = state.outbound.acquire().await else {
            return;
        };
        let snapshot = read_snapshot(&state).await;
        let (events, settings, attempt) = {
            let mut data = state.data.lock().await;
            let at = now();
            let (events, observed) = evaluate(&mut data, &snapshot, at);
            let before = data.retries.len();
            data.trim_retries(at);
            let (events, attempt) = if events.is_empty() {
                data.take_due(at, &observed)
            } else {
                (events, 0)
            };
            if events.is_empty() {
                if before != data.retries.len() {
                    let _ = persist(&state, &data);
                }
                continue;
            }
            // Remove retries durably before sending so a restart cannot replay a sent batch.
            if !persist(&state, &data) && attempt != 0 {
                continue;
            }
            let mut settings = data.settings.clone();
            if attempt != 0 {
                settings.webhook.enabled = false;
            }
            (events, settings, attempt)
        };
        if !settings.telegram.enabled && !settings.webhook.enabled {
            continue;
        }
        let hostname = snapshot["hostname"].as_str().unwrap_or("Home Monitor");
        let text = format!(
            "Home Monitor — {hostname}\n{}",
            events
                .iter()
                .take(retry::BATCH)
                .map(|event| format!(
                    "{} {}: {:.2} (limit {:.2})",
                    if event.active { "ALERT" } else { "RECOVERED" },
                    event.metric,
                    event.value,
                    event.threshold
                ))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let (result, retry_delay) = deliver(
            &settings,
            hostname,
            &text,
            &events[..events.len().min(32)],
            false,
        )
        .await;
        let mut data = state.data.lock().await;
        if data.settings.revision != settings.revision {
            continue;
        }
        if let Some(delay) = retry_delay {
            data.schedule(&events, attempt, now(), delay);
        }
        data.last_delivery = Some(result);
        let _ = persist(&state, &data);
    }
}
pub fn router(config: &crate::config::Config, auth: Arc<Auth>, data: &std::path::Path) -> Router {
    let file = config
        .web
        .state_dir
        .as_ref()
        .map(|dir| dir.join("alerts.json"));
    let stored = file
        .as_ref()
        .and_then(|path| state_file::load::<Stored>(path))
        .filter(|stored| valid_settings(&stored.settings))
        .unwrap_or_default();
    let enabled = file.is_some();
    let state = Arc::new(Alerts {
        auth,
        file,
        snapshot: data.join("snapshot.json"),
        data: Mutex::new(stored),
        outbound: Semaphore::new(1),
    });
    if enabled {
        tokio::spawn(monitor(state.clone()));
    }
    Router::new()
        .route("/api/alerts", get(get_alerts).put(save_alerts))
        .route("/api/alerts/telegram/chats", post(telegram_chats))
        .route("/api/alerts/test", post(test_delivery))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn telegram_topics_are_optional_and_scoped_to_chat() {
        let old = json!({"enabled":false,"chat_id":"-100123"});
        let channel: Telegram = serde_json::from_value(old.clone()).unwrap();
        assert!(
            telegram_message(&channel, "test")
                .get("message_thread_id")
                .is_none()
        );
        let parse = |v| serde_json::from_value::<TelegramInput>(v).unwrap();
        let topic = parse(json!({"enabled":false,"chat_id":"-100123","message_thread_id":42}))
            .resolve(&channel);
        assert_eq!(telegram_message(&topic, "alert")["message_thread_id"], 42);
        assert_eq!(parse(old).resolve(&topic).message_thread_id, Some(42));
        for change in [
            json!({"enabled":false,"chat_id":"-100123","message_thread_id":null}),
            json!({"enabled":false,"chat_id":"123"}),
        ] {
            assert_eq!(parse(change).resolve(&topic).message_thread_id, None);
        }
    }
    #[test]
    fn telegram_rejects_bad_topics_and_redacts_secrets() {
        let mut settings = AlertSettings::default();
        for id in [-1, 0, 42] {
            settings.telegram.message_thread_id = Some(id);
            assert!(!valid_settings(&settings));
        }
        settings.telegram.chat_id = "123".into();
        assert!(valid_settings(&settings));
        settings.telegram.message_thread_id = Some(0);
        assert!(!valid_settings(&settings));
        settings.telegram.token = "secret".into();
        assert!(
            public_settings(&settings)["telegram"]
                .get("token")
                .is_none()
        );
    }
    #[test]
    fn service_recovery_requires_threshold_and_keeps_context_after_restart() {
        let mut data = Stored::default();
        let sample = |n| json!({"timestamp":100,"metrics":{"services.failed":n}});
        data.settings
            .rules
            .retain(|rule| rule.metric == "services.failed");
        data.settings.rules[0].duration_seconds = 0;
        assert!(evaluate(&mut data, &sample(2), 100).0[0].active);
        data.active.values_mut().next().unwrap().units = vec!["demo.service".into()];
        let mut reloaded: Stored = serde_json::from_value(json!(data)).unwrap();
        assert!(evaluate(&mut reloaded, &sample(1), 110).0.is_empty());
        assert!(evaluate(&mut reloaded, &sample(0), 120).0.is_empty());
        let starting = json!({"timestamp":130,"metrics":{"services.failed":0},
            "services":[{"unit":"demo.service","active":"activating"}]});
        assert!(evaluate(&mut reloaded, &starting, 130).0.is_empty());
        let next = json!({"timestamp":160,"metrics":{"services.failed":0}});
        let e = &evaluate(&mut reloaded, &next, 160).0[0];
        assert!(!e.active);
        assert_eq!(e.units, ["demo.service"]);
    }
    #[test]
    fn transient_service_retry_does_not_clear_or_resend_an_alert() {
        let mut data = Stored::default();
        data.settings.telegram.enabled = true;
        data.settings
            .rules
            .retain(|rule| rule.metric == "services.failed");
        data.settings.rules[0].duration_seconds = 0;
        let sample = |timestamp, n| json!({"timestamp":timestamp,"metrics":{"services.failed":n}});
        let (events, _) = evaluate(&mut data, &sample(100, 1), 100);
        assert!(events[0].active);
        data.schedule(&events, 0, 100, 0);
        let (events, seen) = evaluate(&mut data, &sample(110, 0), 110);
        assert!(events.is_empty());
        assert!(data.take_due(110, &seen).0.is_empty());
        for (at, n) in [(120, 0), (125, 1), (140, 0)] {
            assert!(evaluate(&mut data, &sample(at, n), at).0.is_empty());
        }
        // A repeated snapshot, a missing metric and stale data cannot confirm recovery.
        assert!(evaluate(&mut data, &sample(140, 0), 170).0.is_empty());
        assert!(
            evaluate(&mut data, &json!({"timestamp":171}), 171)
                .0
                .is_empty()
        );
        assert!(evaluate(&mut data, &sample(180, 0), 180).0.is_empty());
        assert!(evaluate(&mut data, &sample(180, 0), 220).0.is_empty());
        for at in [230, 240, 250] {
            assert!(evaluate(&mut data, &sample(at, 0), at).0.is_empty());
        }
        let (events, _) = evaluate(&mut data, &sample(260, 0), 260);
        assert_eq!(events.len(), 1);
        assert!(!events[0].active);
        assert_eq!(data.events.len(), 2);
    }

    #[test]
    fn json_alert_contract() {
        let event = Event {
            units: Vec::new(),
            timestamp: 42,
            rule: "cpu".into(),
            metric: "cpu.temp".into(),
            value: 38.,
            threshold: 85.,
            active: false,
        };
        let payload = alert_payload("host", "recovered", &[event], false);
        assert_eq!(payload["schema_version"], 1);
        assert_eq!(payload["source"], "home-monitor");
        assert_eq!(payload["events"][0]["active"], false);
        assert_eq!(alert_payload("host", "test", &[], true)["test"], true);
    }
    #[test]
    fn alert_dwell_hysteresis_and_recovery() {
        let mut data = Stored::default();
        data.settings.rules = vec![Rule {
            id: "temp".into(),
            metric: "gpu.*.temperature".into(),
            enabled: true,
            below: false,
            threshold: 80.,
            duration_seconds: 10,
            hysteresis: 3.,
        }];
        let snap =
            |v| json!({"timestamp":100,"metrics":{"gpu.card0.temperature":v},"sampling_seconds":5});
        assert!(evaluate(&mut data, &snap(81.), 100).0.is_empty());
        assert_eq!(evaluate(&mut data, &snap(82.), 110).0.len(), 1);
        assert!(evaluate(&mut data, &snap(78.), 111).0.is_empty());
        assert!(!evaluate(&mut data, &snap(76.), 112).0[0].active);
    }
    #[test]
    fn webhook_blocks_private_targets() {
        for value in [
            "127.0.0.1",
            "10.0.0.1",
            "100.73.1.1",
            "169.254.169.254",
            "::1",
            "fc00::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!public_ip(value.parse().unwrap()));
        }
        assert!(public_ip("8.8.8.8".parse().unwrap()));
        assert!(!valid_webhook("http://example.com", WebhookFormat::Json));
        assert!(!valid_webhook("https://127.0.0.1/", WebhookFormat::Json));
    }
}
