//! Bounded, owner-only file-root backups. Archives are created by the non-root web account.
mod reports;
use crate::{
    auth::{Auth, csrf},
    config::{Backups as Config, FileRoot, Role},
    files, now, state_file,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use flate2::{Compression, write::GzEncoder};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
        },
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};
use tar::{Builder, EntryType, Header};
use tokio::{
    io::AsyncReadExt,
    sync::{Mutex, Semaphore},
    time::interval,
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    revision: u64,
    enabled: bool,
    interval_hours: u64,
    retain: usize,
    roots: Vec<String>,
}
impl Preferences {
    fn new(roots: Vec<String>) -> Self {
        Self {
            revision: 0,
            enabled: false,
            interval_hours: 24,
            retain: 7,
            roots,
        }
    }
    fn valid(&self, roots: &[FileRoot]) -> bool {
        let mut unique = HashSet::new();
        [6, 12, 24, 48, 168].contains(&self.interval_hours)
            && (1..=30).contains(&self.retain)
            && !self.roots.is_empty()
            && self
                .roots
                .iter()
                .all(|id| roots.iter().any(|r| &r.id == id) && unique.insert(id))
    }
}
#[derive(Clone, Serialize)]
struct Archive {
    root: String,
    name: String,
    timestamp: u64,
    size: u64,
}
#[derive(Deserialize)]
struct RootInput {
    root: String,
}
#[derive(Deserialize)]
struct Location {
    root: String,
    name: String,
}
struct Inner {
    prefs: Preferences,
    running: Option<String>,
    last_result: Option<String>,
    attempts: BTreeMap<String, u64>,
}
struct Backups {
    auth: Arc<Auth>,
    config: Config,
    roots: Vec<FileRoot>,
    state_file: Option<PathBuf>,
    data: Mutex<Inner>,
    permit: Arc<Semaphore>,
    downloads: Arc<Semaphore>,
}
fn failure(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error":code}))).into_response()
}
fn owner(auth: &Auth, headers: &HeaderMap, mutation: bool) -> bool {
    auth.identity(headers)
        .is_some_and(|i| i.role == Role::Owner && (!mutation || !i.cookie || csrf(headers)))
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid backup path")
}
fn quota() -> io::Error {
    io::Error::other("backup storage limit reached")
}
fn root_dir(state: &Backups, id: &str) -> io::Result<PathBuf> {
    if !state.roots.iter().any(|r| r.id == id) {
        return Err(invalid());
    }
    let path = state
        .config
        .directory
        .as_ref()
        .ok_or_else(invalid)?
        .join(id);
    let meta = fs::symlink_metadata(&path);
    match meta {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => return Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::DirBuilder::new().mode(0o700).create(&path)?;
        }
        Err(e) => return Err(e),
    }
    Ok(path)
}
fn timestamp(name: &str) -> Option<u64> {
    let base = name.strip_suffix(".tar.gz")?;
    let (time, nonce) = base.split_once('-')?;
    if nonce.len() != 16
        || !nonce.bytes().all(|b| b.is_ascii_hexdigit())
        || !time.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    time.parse().ok()
}
fn archives(state: &Backups) -> io::Result<Vec<Archive>> {
    let mut list = Vec::new();
    if state.config.directory.is_none() {
        return Ok(list);
    }
    for root in &state.roots {
        for entry in fs::read_dir(root_dir(state, &root.id)?)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(timestamp) = timestamp(&name) else {
                continue;
            };
            let meta = fs::symlink_metadata(entry.path())?;
            if !meta.is_file() || meta.file_type().is_symlink() {
                continue;
            }
            list.push(Archive {
                root: root.id.clone(),
                name,
                timestamp,
                size: meta.len(),
            });
        }
    }
    list.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then(b.name.cmp(&a.name)));
    Ok(list)
}
struct LimitedWriter {
    file: File,
    remaining: u64,
}
impl Write for LimitedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() as u64 > self.remaining {
            return Err(quota());
        }
        let n = self.file.write(buf)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
struct Limits<'a> {
    bytes: u64,
    files: usize,
    excluded: &'a [String],
}
fn append_tree<W: Write>(
    builder: &mut Builder<W>,
    dir: &File,
    prefix: &Path,
    depth: usize,
    limits: &mut Limits<'_>,
) -> io::Result<()> {
    if depth > 64 {
        return Err(quota());
    }
    for entry in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
        let entry = entry?;
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|name| limits.excluded.iter().any(|e| e == name))
        {
            continue;
        }
        let kind = entry.file_type()?;
        if !kind.is_dir() && !kind.is_file() {
            continue;
        }
        let component = CString::new(name.as_bytes()).map_err(|_| invalid())?;
        let file = files::open_at(
            dir,
            &component,
            libc::O_RDONLY | libc::O_NONBLOCK | if kind.is_dir() { libc::O_DIRECTORY } else { 0 },
            0,
        )?;
        let meta = file.metadata()?;
        if !meta.is_dir() && !meta.is_file() {
            continue;
        }
        limits.files += 1;
        if limits.files > 100_000 {
            return Err(quota());
        }
        let path = prefix.join(&name);
        let mut header = Header::new_gnu();
        header.set_mode(meta.permissions().mode() & 0o777);
        header.set_mtime(
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0),
        );
        if meta.is_dir() {
            header.set_entry_type(EntryType::Directory);
            header.set_size(0);
            builder.append_data(&mut header, &path, io::empty())?;
            append_tree(builder, &file, &path, depth + 1, limits)?;
        } else {
            if meta.len() > limits.bytes {
                return Err(quota());
            }
            limits.bytes -= meta.len();
            header.set_entry_type(EntryType::Regular);
            header.set_size(meta.len());
            let mut reader = file.take(meta.len());
            builder.append_data(&mut header, &path, &mut reader)?;
            if reader.limit() != 0 {
                return Err(io::Error::other("source file changed during backup"));
            }
        }
    }
    Ok(())
}
fn archive_path(state: &Backups, location: &Location) -> io::Result<PathBuf> {
    timestamp(&location.name).ok_or_else(invalid)?;
    let path = root_dir(state, &location.root)?.join(&location.name);
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(invalid());
    }
    Ok(path)
}
fn make_backup(state: &Backups, id: &str, retain: usize) -> io::Result<Archive> {
    let root = state
        .roots
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(invalid)?;
    let destination = root_dir(state, id)?;
    let existing = archives(state)?;
    let used = existing
        .iter()
        .map(|a| a.size)
        .fold(0u64, u64::saturating_add);
    let budget = state
        .config
        .max_archive_bytes
        .min(state.config.max_total_bytes.saturating_sub(used));
    if budget < 1024 * 1024 {
        return Err(quota());
    }
    let mut random = [0u8; 8];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let nonce = random
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let time = now();
    let name = format!("{time}-{nonce}.tar.gz");
    let path = destination.join(&name);
    let temporary = destination.join(format!(".{name}.partial"));
    let result = (|| {
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)?;
        let encoder = GzEncoder::new(
            LimitedWriter {
                file,
                remaining: budget,
            },
            Compression::fast(),
        );
        let mut builder = Builder::new(encoder);
        builder.follow_symlinks(false);
        let source = files::directory(root, "")?;
        let mut limits = Limits {
            bytes: state.config.max_archive_bytes,
            files: 0,
            excluded: &state.config.exclude_names,
        };
        append_tree(&mut builder, &source, Path::new(""), 0, &mut limits)?;
        let encoder = builder.into_inner()?;
        let writer = encoder.finish()?;
        writer.file.sync_data()?;
        let size = writer.file.metadata()?.len();
        fs::rename(&temporary, &path)?;
        Ok(Archive {
            root: id.into(),
            name,
            timestamp: time,
            size,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
        return result;
    }
    // Only prune archives from the explicit retention policy, after a successful new archive.
    let all = archives(state)?;
    for archive in all.into_iter().filter(|a| a.root == id).skip(retain) {
        fs::remove_file(destination.join(archive.name))?;
    }
    result
}
fn code(error: &io::Error) -> &'static str {
    if error.to_string().contains("limit reached") {
        "backupQuota"
    } else {
        "backupFailed"
    }
}
async fn launch(state: Arc<Backups>, root: String) -> Result<(), &'static str> {
    if state.config.directory.is_none() || !state.roots.iter().any(|r| r.id == root) {
        return Err("unavailable");
    }
    let permit = state
        .permit
        .clone()
        .try_acquire_owned()
        .map_err(|_| "busy")?;
    let retain = {
        let mut inner = state.data.lock().await;
        inner.running = Some(root.clone());
        inner.last_result = None;
        inner.attempts.insert(root.clone(), now());
        inner.prefs.retain
    };
    tokio::spawn(async move {
        let _permit = permit;
        let worker = state.clone();
        let id = root.clone();
        let result = tokio::task::spawn_blocking(move || make_backup(&worker, &id, retain)).await;
        let mut inner = state.data.lock().await;
        inner.running = None;
        inner.last_result = Some(
            match result {
                Ok(Ok(_)) => "done",
                Ok(Err(e)) => code(&e),
                Err(_) => "backupFailed",
            }
            .into(),
        );
    });
    Ok(())
}
async fn get_backups(State(state): State<Arc<Backups>>, headers: HeaderMap) -> Response {
    if !owner(&state.auth, &headers, false) {
        return failure(StatusCode::FORBIDDEN, "accessDenied");
    }
    let worker = state.clone();
    let (list, reports) = match tokio::task::spawn_blocking(move || {
        archives(&worker).map(|list| {
            let reports = reports::collect(&list, now());
            (list, reports)
        })
    })
    .await
    {
        Ok(Ok(list)) => list,
        _ => return failure(StatusCode::SERVICE_UNAVAILABLE, "backupFailed"),
    };
    let used = list.iter().map(|a| a.size).sum::<u64>();
    let inner = state.data.lock().await;
    Json(json!({"available":state.config.directory.is_some(),"roots":state.roots.iter().map(|r|json!({"id":r.id,"label":r.label})).collect::<Vec<_>>(),
        "preferences":inner.prefs,"replication":reports,"archives":list,"used_bytes":used,"max_total_bytes":state.config.max_total_bytes,
        "max_archive_bytes":state.config.max_archive_bytes,"running":inner.running,"last_result":inner.last_result})).into_response()
}
async fn save_preferences(
    State(state): State<Arc<Backups>>,
    headers: HeaderMap,
    Json(mut input): Json<Preferences>,
) -> Response {
    if !owner(&state.auth, &headers, true) {
        return failure(StatusCode::FORBIDDEN, "accessDenied");
    }
    let Some(file) = &state.state_file else {
        return failure(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    };
    if !input.valid(&state.roots) {
        return failure(StatusCode::BAD_REQUEST, "invalidBackupSettings");
    }
    let mut inner = state.data.lock().await;
    if input.revision != inner.prefs.revision {
        return failure(StatusCode::CONFLICT, "settingsConflict");
    }
    input.revision = input.revision.saturating_add(1);
    if state_file::save(file, &input).is_err() {
        return failure(StatusCode::INTERNAL_SERVER_ERROR, "backupFailed");
    }
    inner.prefs = input;
    Json(&inner.prefs).into_response()
}
async fn create(
    State(state): State<Arc<Backups>>,
    headers: HeaderMap,
    Json(input): Json<RootInput>,
) -> Response {
    if !owner(&state.auth, &headers, true) {
        return failure(StatusCode::FORBIDDEN, "accessDenied");
    }
    match launch(state, input.root).await {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({"ok":true}))).into_response(),
        Err(code) => failure(StatusCode::CONFLICT, code),
    }
}
async fn download(
    State(state): State<Arc<Backups>>,
    headers: HeaderMap,
    Query(location): Query<Location>,
) -> Response {
    if !owner(&state.auth, &headers, false) {
        return failure(StatusCode::FORBIDDEN, "accessDenied");
    }
    let Ok(permit) = state.downloads.clone().try_acquire_owned() else {
        return failure(StatusCode::TOO_MANY_REQUESTS, "busy");
    };
    let Ok(path) = archive_path(&state, &location) else {
        return failure(StatusCode::NOT_FOUND, "backupFailed");
    };
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return failure(StatusCode::NOT_FOUND, "backupFailed");
    };
    let Ok(meta) = file.metadata() else {
        return failure(StatusCode::NOT_FOUND, "backupFailed");
    };
    if !meta.is_file() {
        return failure(StatusCode::BAD_REQUEST, "backupFailed");
    }
    let size = meta.len();
    let reader = tokio::fs::File::from_std(file).take(size);
    let stream =
        futures_util::stream::try_unfold((reader, permit), |(mut reader, permit)| async move {
            let mut buf = vec![0; 64 * 1024];
            let count = reader.read(&mut buf).await?;
            if count == 0 {
                return Ok::<_, io::Error>(None);
            }
            buf.truncate(count);
            Ok(Some((buf, (reader, permit))))
        });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/gzip")
        .header(header::CONTENT_LENGTH, size.to_string())
        .header(
            header::CONTENT_DISPOSITION,
            format!(
                "attachment; filename=\"{}-{}\"",
                location.root, location.name
            ),
        )
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| failure(StatusCode::INTERNAL_SERVER_ERROR, "backupFailed"))
}
async fn remove(
    State(state): State<Arc<Backups>>,
    headers: HeaderMap,
    Json(location): Json<Location>,
) -> Response {
    if !owner(&state.auth, &headers, true) {
        return failure(StatusCode::FORBIDDEN, "accessDenied");
    }
    let Ok(_permit) = state.permit.clone().try_acquire_owned() else {
        return failure(StatusCode::CONFLICT, "busy");
    };
    let Ok(path) = archive_path(&state, &location) else {
        return failure(StatusCode::NOT_FOUND, "backupFailed");
    };
    match fs::remove_file(path) {
        Ok(()) => Json(json!({"ok":true})).into_response(),
        Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "backupFailed"),
    }
}
async fn schedule(state: Arc<Backups>) {
    let mut tick = interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let prefs = state.data.lock().await.prefs.clone();
        if !prefs.enabled {
            continue;
        }
        let worker = state.clone();
        let Ok(Ok(list)) = tokio::task::spawn_blocking(move || archives(&worker)).await else {
            continue;
        };
        let at = now();
        for root in prefs.roots {
            let latest = list
                .iter()
                .find(|archive| archive.root == root)
                .map(|archive| archive.timestamp)
                .unwrap_or(0);
            let attempted = state
                .data
                .lock()
                .await
                .attempts
                .get(&root)
                .copied()
                .unwrap_or(0);
            if at.saturating_sub(latest) >= prefs.interval_hours * 3600
                && at.saturating_sub(attempted) >= 600
                && launch(state.clone(), root).await.is_ok()
            {
                break;
            }
        }
    }
}
pub fn router(config: &crate::config::Config, auth: Arc<Auth>) -> Router {
    let roots: Vec<_> = config
        .files
        .iter()
        .filter(|root| config.backups.roots.contains(&root.id))
        .cloned()
        .collect();
    let file = config
        .web
        .state_dir
        .as_ref()
        .map(|path| path.join("backup-preferences.json"));
    let prefs = file
        .as_ref()
        .and_then(|p| state_file::load::<Preferences>(p))
        .filter(|p| p.valid(&roots))
        .unwrap_or_else(|| Preferences::new(roots.iter().map(|r| r.id.clone()).collect()));
    let state = Arc::new(Backups {
        auth,
        config: config.backups.clone(),
        roots,
        state_file: file,
        data: Mutex::new(Inner {
            prefs,
            running: None,
            last_result: None,
            attempts: BTreeMap::new(),
        }),
        permit: Arc::new(Semaphore::new(1)),
        downloads: Arc::new(Semaphore::new(4)),
    });
    if state.config.directory.is_some() {
        // Remove only abandoned partial files with our own archive naming convention.
        for root in &state.roots {
            if let Ok(dir) = root_dir(&state, &root.id)
                && let Ok(entries) = fs::read_dir(dir)
            {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(name) = name
                        .to_str()
                        .and_then(|s| s.strip_prefix('.'))
                        .and_then(|s| s.strip_suffix(".partial"))
                    else {
                        continue;
                    };
                    if timestamp(name).is_some() {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
        tokio::spawn(schedule(state.clone()));
    }
    Router::new()
        .route("/api/backups", get(get_backups).put(save_preferences))
        .route("/api/backups/create", post(create))
        .route("/api/backups/download", get(download))
        .route("/api/backups/delete", post(remove))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .with_state(state)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_id_rejects_traversal() {
        assert!(timestamp("1770000000-0123456789abcdef.tar.gz").is_some());
        assert!(timestamp("../1770000000-0123456789abcdef.tar.gz").is_none());
    }
    #[test]
    fn limited_writer_bounds_output() {
        let path = std::env::temp_dir().join(format!("hm-backup-limit-{}", std::process::id()));
        let mut writer = LimitedWriter {
            file: File::create(&path).unwrap(),
            remaining: 4,
        };
        assert!(writer.write_all(b"1234").is_ok());
        assert!(writer.write_all(b"5").is_err());
        drop(writer);
        fs::remove_file(path).unwrap();
    }
}
