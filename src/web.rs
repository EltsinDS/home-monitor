use crate::{
    auth::{self, Auth},
    config::Config,
    files, history, now,
};
use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc};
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
    let minutes = range
        .minutes
        .filter(|n| matches!(n, 15 | 60 | 360 | 1440))
        .unwrap_or(15);
    let Ok(permit) = state.history_permits.try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "History busy").into_response();
    };
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        history::query(&state.dir, minutes, now(), state.config.sampling_seconds)
    })
    .await
    {
        Ok(Ok(data)) => Json(data).into_response(),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "History unavailable").into_response(),
    }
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
async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}
async fn styles() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../static/style.css"),
    )
}
async fn script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../static/app.js"),
    )
}
async fn files_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../static/files.js"),
    )
}

async fn info(State(state): State<Web>) -> Json<serde_json::Value> {
    Json(
        serde_json::json!({"name":"Home Monitor","version":env!("CARGO_PKG_VERSION"),"api_version":1,"access_required":state.config.access.required,"configuration_schema":"/api/config/schema","documentation":"https://github.com/EltsinDS/home-monitor","health":"/api/health","snapshot":"/api/snapshot","history":"/api/history"}),
    )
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
async fn i18n() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../static/i18n.js"),
    )
}
async fn auth_script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../static/auth.js"),
    )
}

pub async fn run(
    dir: PathBuf,
    config: Config,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let access = Auth::load(&config.access)?;
    let file_roots = config.files.clone();
    let state = Web {
        dir,
        history_permits: Arc::new(Semaphore::new(4)),
        config: Arc::new(config),
    };
    let protected = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/history", get(history_api))
        .route("/api/health", get(health))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(
            access.clone(),
            auth::monitor_guard,
        ));
    let app = Router::new()
        .route("/", get(index))
        .route("/assets/style.css", get(styles))
        .route("/assets/app.js", get(script))
        .route("/assets/files.js", get(files_script))
        .route("/assets/i18n.js", get(i18n))
        .route("/assets/auth.js", get(auth_script))
        .route("/api/info", get(info))
        .route("/api/config/schema", get(schema))
        .route("/llms.txt", get(llms))
        .with_state(state)
        .merge(protected)
        .merge(auth::router(access.clone()))
        .merge(files::router(file_roots, access))
        .layer(middleware::from_fn(headers));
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
