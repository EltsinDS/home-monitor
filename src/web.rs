use crate::{files, history, now};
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
        history::query(&state.dir, minutes, now())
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

pub async fn run(dir: PathBuf) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let state = Web {
        dir,
        history_permits: Arc::new(Semaphore::new(4)),
    };
    let app = Router::new()
        .route("/", get(index))
        .route("/assets/style.css", get(styles))
        .route("/assets/app.js", get(script))
        .route("/assets/files.js", get(files_script))
        .route("/api/snapshot", get(snapshot))
        .route("/api/history", get(history_api))
        .with_state(state)
        .merge(files::router()?)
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
