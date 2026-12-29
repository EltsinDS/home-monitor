use crate::{
    auth::{Auth, csrf},
    config::{Config, Role},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::Mutex;
const SECTIONS: &[&str] = &[
    "overview",
    "hardware",
    "network",
    "devices",
    "containers",
    "services",
    "files",
    "terminal",
    "alerts",
    "backups",
    "settings",
];
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    #[serde(default = "legacy_layout")]
    pub layout_version: u8,
    pub revision: u64,
    pub default_section: String,
    pub sections: Vec<String>,
    pub file_start_root: Option<String>,
    pub aliases: BTreeMap<String, String>,
}
fn legacy_layout() -> u8 {
    1
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            layout_version: 2,
            revision: 0,
            default_section: "overview".into(),
            sections: SECTIONS.iter().map(|s| s.to_string()).collect(),
            file_start_root: None,
            aliases: BTreeMap::new(),
        }
    }
}
struct Settings {
    auth: Arc<Auth>,
    config: Arc<Config>,
    path: Option<PathBuf>,
    prefs: Mutex<Preferences>,
}
impl Preferences {
    fn validate(&self, config: &Config) -> bool {
        let mut unique = HashSet::new();
        self.sections.iter().any(|s| {
            matches!(
                s.as_str(),
                "overview" | "hardware" | "network" | "devices" | "containers" | "services"
            )
        }) && self.sections.iter().any(|s| s == "settings")
            && self
                .sections
                .iter()
                .all(|s| SECTIONS.contains(&s.as_str()) && unique.insert(s))
            && self.sections.contains(&self.default_section)
            && self.aliases.len() <= 256
            && self.aliases.iter().all(|(k, v)| {
                !k.is_empty()
                    && k.len() <= 256
                    && v.len() <= 160
                    && !k.chars().any(char::is_control)
                    && !v.chars().any(char::is_control)
            })
            && self
                .file_start_root
                .as_ref()
                .is_none_or(|id| config.files.iter().any(|r| &r.id == id))
    }
}
fn error(code: StatusCode, text: &str) -> Response {
    (code, Json(serde_json::json!({"error":text}))).into_response()
}
async fn get_settings(State(state): State<Arc<Settings>>, headers: HeaderMap) -> Response {
    if !state.auth.monitoring_allowed(&headers) {
        return error(StatusCode::UNAUTHORIZED, "Access key required");
    }
    let prefs = state.prefs.lock().await.clone();
    let owner = state
        .auth
        .identity(&headers)
        .is_some_and(|i| i.role == Role::Owner);
    let config = &state.config;
    let manage = &config.management;
    let control = manage.control_socket.is_some();
    Json(serde_json::json!({
        "preferences":prefs,
        "editable":state.path.is_some() && owner,
        "management":{
            "terminal": manage.terminal_socket.is_some(),
            "bluetooth":control && manage.bluetooth,
            "wifi":control && manage.wifi_interface.is_some(),
            "docker":control && manage.docker,
            "reboot":owner && crate::management::reboot::enabled(config),
            "systemd":if control {manage.systemd_units.clone()} else {vec![]},
            "alerts":config.web.state_dir.is_some(),
            "backups":config.web.state_dir.is_some() && config.backups.directory.is_some()
        },
        "base_path":config.web.base_path
    }))
    .into_response()
}
async fn save(
    State(state): State<Arc<Settings>>,
    headers: HeaderMap,
    Json(mut prefs): Json<Preferences>,
) -> Response {
    let Some(identity) = state.auth.identity(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "Access key required");
    };
    if identity.role != Role::Owner || identity.cookie && !csrf(&headers) {
        return error(StatusCode::FORBIDDEN, "Owner access required");
    }
    let Some(path) = state.path.as_ref() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Settings persistence is not configured",
        );
    };
    if !prefs.validate(&state.config) {
        return error(StatusCode::BAD_REQUEST, "Invalid settings");
    }
    let mut previous = state.prefs.lock().await;
    if previous.revision != prefs.revision {
        return error(
            StatusCode::CONFLICT,
            "Settings have changed; reload them first",
        );
    }
    prefs.revision = previous.revision.saturating_add(1);
    prefs.layout_version = 2;
    let tmp = path.with_extension("tmp");
    let bytes = match serde_json::to_vec_pretty(&prefs) {
        Ok(bytes) => bytes,
        Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid settings"),
    };
    if tokio::fs::write(&tmp, bytes).await.is_err() || tokio::fs::rename(&tmp, path).await.is_err()
    {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not persist settings",
        );
    }
    *previous = prefs.clone();
    Json(prefs).into_response()
}
pub fn router(config: Arc<Config>, auth: Arc<Auth>) -> Router {
    let path = config
        .web
        .state_dir
        .as_ref()
        .map(|p| p.join("preferences.json"));
    let mut prefs = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Preferences>(&s).ok())
        .unwrap_or_default();
    if prefs.layout_version < 2 {
        let position = prefs
            .sections
            .iter()
            .position(|s| s == "settings")
            .unwrap_or(prefs.sections.len());
        let missing: Vec<_> = ["services", "alerts", "backups"]
            .into_iter()
            .filter(|s| !prefs.sections.iter().any(|section| section == s))
            .map(str::to_owned)
            .collect();
        prefs.sections.splice(position..position, missing);
        prefs.layout_version = 2;
    }
    // A removed file root should reset only the starting folder, preserving other preferences.
    if prefs
        .file_start_root
        .as_ref()
        .is_some_and(|id| !config.files.iter().any(|r| &r.id == id))
    {
        prefs.file_start_root = None;
    }
    if !prefs.sections.iter().any(|s| s == "settings") {
        prefs.sections.push("settings".into());
    }
    if !prefs.validate(&config) {
        prefs = Preferences::default();
    }
    let state = Arc::new(Settings {
        auth,
        config,
        path,
        prefs: Mutex::new(prefs),
    });
    Router::new()
        .route("/api/settings", get(get_settings).put(save))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(state)
}
