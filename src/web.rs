use crate::{
    alerts,
    auth::{self, Auth},
    backups,
    config::Config,
    files, history, management, now, settings, terminal,
};
use axum::{
    Json, Router,
    extract::{Path as AxumPath, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::{fmt::Write as _, path::PathBuf, sync::Arc};
use tokio::sync::Semaphore;

#[derive(Clone)]
struct Web {
    dir: PathBuf,
    history_permits: Arc<Semaphore>,
    config: Arc<Config>,
}
#[derive(Deserialize)]
struct Range {
    minutes: Option<u64>,
    from: Option<u64>,
    to: Option<u64>,
    #[serde(default)]
    detail: bool,
}

impl Range {
    fn window(&self, now: u64) -> Option<(u64, u64)> {
        match (self.from, self.to) {
            (None, None) => {
                let minutes = self
                    .minutes
                    .filter(|n| matches!(n, 15 | 60 | 360 | 1440))
                    .unwrap_or(15);
                Some((now.saturating_sub(minutes * 60), now))
            }
            (Some(start), Some(end))
                if self.minutes.is_none() && start < end && end <= now && end - start <= 86400 =>
            {
                // A chart can be up to one refresh behind the rolling 24-hour boundary.
                let visible_start = start.max(now.saturating_sub(86400));
                (visible_start < end).then_some((visible_start, end))
            }
            _ => None,
        }
    }
}

#[test]
fn bounded_history_window() {
    let mut params = Range {
        minutes: None,
        from: Some(13600),
        to: Some(100000),
        detail: true,
    };
    assert_eq!(params.window(100000), Some((13600, 100000)));
    assert_eq!(params.window(100030), Some((13630, 100000)));
    for (from, to) in [
        (Some(1), Some(500)),
        (None, Some(99000)),
        (Some(0), Some(100000)),
        (Some(99999), Some(100001)),
        (Some(95000), Some(94999)),
        (Some(99999), None),
    ] {
        params.from = from;
        params.to = to;
        assert_eq!(params.window(100000), None);
    }
}
async fn snapshot(State(state): State<Web>) -> Response {
    match tokio::fs::read(state.dir.join("snapshot.json")).await {
        Ok(data) => ([(header::CONTENT_TYPE, "application/json")], data).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"Waiting for the Linux collector"})),
        )
            .into_response(),
    }
}
async fn history_api(State(state): State<Web>, Query(range): Query<Range>) -> Response {
    let Some((start, end)) = range.window(now()) else {
        return (StatusCode::BAD_REQUEST, "Invalid history window").into_response();
    };
    let Ok(permit) = state.history_permits.try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "History busy").into_response();
    };
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        history::query(
            &state.dir,
            start,
            end,
            state.config.sampling_seconds,
            range.detail,
        )
    })
    .await
    {
        Ok(Ok(data)) => Json(data).into_response(),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "History unavailable").into_response(),
    }
}

fn label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}
async fn prometheus(State(state): State<Web>) -> Response {
    let data = tokio::fs::read(state.dir.join("snapshot.json"))
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let Some(data) = data else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Some(timestamp) = data["timestamp"].as_u64() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    if now().saturating_sub(timestamp) > 30u64.max(state.config.sampling_seconds * 3) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let mut body = String::from(
        "# HELP home_monitor_snapshot_timestamp_seconds Auto-collected snapshot timestamp.\n# TYPE home_monitor_snapshot_timestamp_seconds gauge\n",
    );
    let _ = writeln!(body, "home_monitor_snapshot_timestamp_seconds {timestamp}");
    body.push_str("# HELP home_monitor_metric_value Latest metric value in its documented source unit.\n# TYPE home_monitor_metric_value gauge\n");
    for (key, value) in data["metrics"].as_object().into_iter().flatten() {
        if let Some(value) = value.as_f64()
            && value.is_finite()
        {
            let _ = writeln!(
                body,
                "home_monitor_metric_value{{metric=\"{}\"}} {value}",
                label(key)
            );
        }
    }
    body.push_str("# HELP home_monitor_collector_state Current collector state.\n# TYPE home_monitor_collector_state gauge\n");
    for (key, value) in data["collectors"].as_object().into_iter().flatten() {
        if let Some(status) = value["state"].as_str() {
            let _ = writeln!(
                body,
                "home_monitor_collector_state{{collector=\"{}\",state=\"{}\"}} 1",
                label(key),
                label(status)
            );
        }
    }
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}
async fn headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"));
    response
}
static UI: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/frontend/dist");
async fn index() -> Response {
    match UI.get_file("index.html") {
        Some(file) => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            file.contents(),
        )
            .into_response(),
        None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
async fn asset(AxumPath(path): AxumPath<String>) -> Response {
    let name = format!("assets/{path}");
    let Some(file) = UI.get_file(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = match path.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    ([(header::CONTENT_TYPE, content_type)], file.contents()).into_response()
}

async fn info(State(state): State<Web>) -> Json<serde_json::Value> {
    let base = state.config.web.base_path.trim_end_matches('/');
    let endpoint = |path: &str| format!("{base}/{path}");
    Json(serde_json::json!({
        "name":"Home Monitor","version":env!("CARGO_PKG_VERSION"),"api_version":1,
        "access_required":state.config.access.required,"base_path":state.config.web.base_path,
        "configuration_schema":endpoint("api/config/schema"),
        "documentation":"https://github.com/EltsinDS/home-monitor",
        "health":endpoint("api/health"),"snapshot":endpoint("api/snapshot"),
        "history":endpoint("api/history"),"settings":endpoint("api/settings"),"prometheus":endpoint("metrics"),"alerts":endpoint("api/alerts"),"backups":endpoint("api/backups")
    }))
}
async fn health(State(state): State<Web>) -> Response {
    let data = tokio::fs::read(state.dir.join("snapshot.json"))
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let age = data
        .as_ref()
        .and_then(|d| d["timestamp"].as_u64())
        .map(|t| now().saturating_sub(t));
    let fresh = age.is_some_and(|a| a <= 30u64.max(state.config.sampling_seconds * 3));
    (if fresh{StatusCode::OK}else{StatusCode::SERVICE_UNAVAILABLE},Json(serde_json::json!({"state":if fresh{"ok"}else{"unavailable"},"snapshot_age_seconds":age,"collectors":data.as_ref().map(|d|&d["collectors"])}))).into_response()
}
async fn schema() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/schema+json")],
        include_str!("../docs/config.schema.json"),
    )
}
async fn llms() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        include_str!("../llms.txt"),
    )
}
pub async fn run(
    dir: PathBuf,
    config: Config,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let access = Auth::load_scoped(&config.access, &config.web.base_path)?;
    let file_roots = config.files.clone();
    let state = Web {
        dir,
        history_permits: Arc::new(Semaphore::new(4)),
        config: Arc::new(config),
    };
    let protected = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/metrics", get(prometheus))
        .route("/api/history", get(history_api))
        .route("/api/health", get(health))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(
            access.clone(),
            auth::monitor_guard,
        ));
    let base = state.config.web.base_path.clone();
    let app = Router::new()
        .route("/", get(index))
        .route("/assets/{*path}", get(asset))
        .route("/api/info", get(info))
        .route("/api/config/schema", get(schema))
        .route("/llms.txt", get(llms))
        .with_state(state.clone())
        .merge(protected)
        .merge(auth::router(access.clone()))
        .merge(files::router(file_roots, access.clone()))
        .merge(settings::router(state.config.clone(), access.clone()))
        .merge(alerts::router(&state.config, access.clone(), &state.dir))
        .merge(backups::router(&state.config, access.clone()))
        .merge(management::router(&state.config, access.clone()))
        .merge(terminal::router(&state.config, access));
    let app = if base == "/" {
        app
    } else {
        let redirect = format!("{base}/");
        let root_redirect = redirect.clone();
        let exact = base.clone();
        Router::new()
            .route(
                "/",
                get(move || async move { axum::response::Redirect::temporary(&root_redirect) }),
            )
            .route(&redirect, get(index))
            .nest(&base, app)
            .layer(middleware::from_fn(move |request: Request, next: Next| {
                let exact = exact.clone();
                let redirect = redirect.clone();
                async move {
                    if request.uri().path() == exact && request.method() == axum::http::Method::GET
                    {
                        axum::response::Redirect::temporary(&redirect).into_response()
                    } else {
                        next.run(request).await
                    }
                }
            }))
    };
    let app = app.layer(middleware::from_fn(headers));
    let bind = std::env::var("HOME_MONITOR_BIND").unwrap_or_else(|_| "127.0.0.1:19888".into());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!("Home Monitor listening on {bind}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let mut signal =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("signal handler");
            tokio::select! {_ = signal.recv()=>{},_ = tokio::signal::ctrl_c()=>{}}
        })
        .await?;
    Ok(())
}
