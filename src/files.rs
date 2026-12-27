use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::Arc,
};
use tokio::{io::AsyncReadExt, sync::Semaphore};

const MAX_UPLOAD: usize = 32 * 1024 * 1024;
#[derive(Clone, Deserialize)]
struct Root {
    id: String,
    label: String,
    path: PathBuf,
    #[serde(default)]
    writable: bool,
}
struct Files {
    roots: Vec<Root>,
    token: String,
    permits: Arc<Semaphore>,
}
#[derive(Deserialize)]
struct Location {
    root: String,
    #[serde(default)]
    path: String,
}
#[derive(Deserialize)]
struct Operation {
    root: String,
    #[serde(default)]
    path: String,
    operation: String,
    name: String,
    new_name: Option<String>,
}
#[derive(Deserialize)]
struct Upload {
    root: String,
    #[serde(default)]
    path: String,
    name: String,
}

type ApiError = (StatusCode, Json<Value>);
fn err(status: StatusCode, message: &str) -> ApiError {
    (status, Json(json!({"error":message})))
}
fn io_err(error: io::Error) -> ApiError {
    let status = match error.kind() {
        io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        io::ErrorKind::AlreadyExists => StatusCode::CONFLICT,
        io::ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    // Avoid returning absolute host paths and OS-specific details.
    err(
        status,
        if status == StatusCode::CONFLICT {
            "An entry with this name already exists"
        } else if status == StatusCode::NOT_FOUND {
            "Entry not found"
        } else {
            "File operation failed"
        },
    )
}
fn component(name: &str) -> io::Result<CString> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.len() > 255 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid path component",
        ));
    }
    CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path component"))
}
fn open_at(parent: &File, name: &CString, flags: i32, mode: libc::mode_t) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
fn directory(root: &Root, path: &str) -> io::Result<File> {
    let mut dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&root.path)?;
    if !path.is_empty() {
        for part in path.split('/') {
            dir = open_at(
                &dir,
                &component(part)?,
                libc::O_RDONLY | libc::O_DIRECTORY,
                0,
            )?;
        }
    }
    Ok(dir)
}
fn root<'a>(files: &'a Files, id: &str, write: bool) -> Result<&'a Root, ApiError> {
    let root = files
        .roots
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Unknown file root"))?;
    if write && !root.writable {
        return Err(err(StatusCode::FORBIDDEN, "This directory is read-only"));
    }
    Ok(root)
}
fn valid_token(expected: &str, headers: &HeaderMap) -> bool {
    let Some(actual) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    else {
        return false;
    };
    expected.len() >= 32
        && actual.len() == expected.len()
        && actual
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |a, (b, c)| a | (b ^ c))
            == 0
}
async fn authorize(State(files): State<Arc<Files>>, request: Request, next: Next) -> Response {
    if files.roots.is_empty() {
        return err(
            StatusCode::SERVICE_UNAVAILABLE,
            "File management is disabled",
        )
        .into_response();
    }
    if !valid_token(&files.token, request.headers()) {
        return err(StatusCode::UNAUTHORIZED, "File access token required").into_response();
    }
    let Ok(_permit) = files.permits.clone().try_acquire_owned() else {
        return err(StatusCode::TOO_MANY_REQUESTS, "Too many file operations").into_response();
    };
    next.run(request).await
}
async fn roots(State(files): State<Arc<Files>>) -> Json<Value> {
    Json(json!(
        files
            .roots
            .iter()
            .map(|r| json!({"id":r.id,"label":r.label,"writable":r.writable}))
            .collect::<Vec<_>>()
    ))
}
fn list_entries(root: &Root, path: &str) -> io::Result<Value> {
    let dir = directory(root, path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))?.take(10001) {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let kind = entry.file_type()?;
        let meta = fs::symlink_metadata(entry.path())?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        entries.push(json!({"name":name,"kind":if kind.is_dir(){"directory"}else if kind.is_file(){"file"}else if kind.is_symlink(){"symlink"}else{"other"},"size":if kind.is_file(){Some(meta.len())}else{None},"modified":modified}));
    }
    let truncated = entries.len() > 10000;
    entries.truncate(10000);
    entries.sort_by(|a, b| {
        let a_dir = a["kind"] == "directory";
        let b_dir = b["kind"] == "directory";
        b_dir.cmp(&a_dir).then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or_default().to_lowercase())
        })
    });
    Ok(json!({"path":path,"entries":entries,"writable":root.writable,"truncated":truncated}))
}
async fn list(
    State(files): State<Arc<Files>>,
    Query(location): Query<Location>,
) -> Result<Json<Value>, ApiError> {
    let root = root(&files, &location.root, false)?.clone();
    let data = tokio::task::spawn_blocking(move || list_entries(&root, &location.path))
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "File operation failed"))?
        .map_err(io_err)?;
    Ok(Json(data))
}
fn open_download(root: &Root, path: &str) -> io::Result<(File, String, u64)> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let dir = directory(root, parent)?;
    let file = open_at(
        &dir,
        &component(name)?,
        libc::O_RDONLY | libc::O_NONBLOCK,
        0,
    )?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "regular files only",
        ));
    }
    Ok((file, name.to_owned(), meta.len()))
}
fn attachment(name: &str) -> String {
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename*=UTF-8''{encoded}")
}
async fn download(
    State(files): State<Arc<Files>>,
    Query(location): Query<Location>,
) -> Result<Response, ApiError> {
    let root = root(&files, &location.root, false)?.clone();
    let (file, name, size) = open_download(&root, &location.path).map_err(io_err)?;
    let file = tokio::fs::File::from_std(file).take(size);
    let stream = futures_util::stream::try_unfold(file, |mut file| async move {
        let mut bytes = vec![0; 64 * 1024];
        let read = file.read(&mut bytes).await?;
        if read == 0 {
            return Ok::<_, io::Error>(None);
        }
        bytes.truncate(read);
        Ok(Some((bytes, file)))
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_DISPOSITION, attachment(&name))
        .header(header::CONTENT_LENGTH, size.to_string())
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "Download failed"))
}
fn rename_no_replace(dir: &File, old: &CString, new: &CString) -> io::Result<()> {
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            dir.as_raw_fd(),
            old.as_ptr(),
            dir.as_raw_fd(),
            new.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn operation(root: &Root, op: &Operation) -> io::Result<()> {
    let dir = directory(root, &op.path)?;
    let name = component(&op.name)?;
    match op.operation.as_str() {
        "mkdir" => {
            if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o755) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        "rename" => rename_no_replace(
            &dir,
            &name,
            &component(op.new_name.as_deref().unwrap_or_default())?,
        )?,
        "delete" => {
            let result = unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
            if result < 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::EISDIR) {
                    return Err(e);
                }
                // Only empty directories are removed. A symlink is unlinked as a link.
                if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) } < 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown operation",
            ));
        }
    }
    Ok(())
}
async fn mutate(
    State(files): State<Arc<Files>>,
    Json(op): Json<Operation>,
) -> Result<Json<Value>, ApiError> {
    let root = root(&files, &op.root, true)?.clone();
    tokio::task::spawn_blocking(move || operation(&root, &op))
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "File operation failed"))?
        .map_err(io_err)?;
    Ok(Json(json!({"ok":true})))
}
fn save_upload(root: &Root, upload: &Upload, body: &[u8]) -> io::Result<()> {
    let dir = directory(root, &upload.path)?;
    let name = component(&upload.name)?;
    let mut random = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let temporary = component(&format!(
        ".home-monitor-upload-{}",
        random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ))?;
    let mut file = open_at(
        &dir,
        &temporary,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        0o644,
    )?;
    let result = (|| {
        file.write_all(body)?;
        file.sync_data()?;
        rename_no_replace(&dir, &temporary, &name)
    })();
    if result.is_err() {
        unsafe { libc::unlinkat(dir.as_raw_fd(), temporary.as_ptr(), 0) };
    }
    result
}
async fn upload(
    State(files): State<Arc<Files>>,
    Query(upload): Query<Upload>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let root = root(&files, &upload.root, true)?.clone();
    tokio::task::spawn_blocking(move || save_upload(&root, &upload, &body))
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "Upload failed"))?
        .map_err(io_err)?;
    Ok(Json(json!({"ok":true})))
}

pub fn router() -> Result<Router, Box<dyn std::error::Error + Send + Sync>> {
    let root_config: Vec<Root> =
        serde_json::from_str(&std::env::var("HOME_MONITOR_FILES").unwrap_or_else(|_| "[]".into()))?;
    for r in &root_config {
        if r.id.is_empty()
            || !r
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || !r.path.is_absolute()
        {
            return Err("Invalid file root configuration".into());
        }
    }
    let token = if root_config.is_empty() {
        String::new()
    } else {
        let path = std::env::var("HOME_MONITOR_FILE_TOKEN")?;
        let token = fs::read_to_string(path)?.trim().to_owned();
        if token.len() < 32 {
            return Err("File token must have at least 32 characters".into());
        }
        token
    };
    let state = Arc::new(Files {
        roots: root_config,
        token,
        permits: Arc::new(Semaphore::new(2)),
    });
    Ok(Router::new()
        .route("/api/files/roots", get(roots))
        .route("/api/files/list", get(list))
        .route("/api/files/download", get(download))
        .route("/api/files/operation", post(mutate))
        .route("/api/files/upload", put(upload))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .with_state(state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn files_stay_in_root_and_never_overwrite() {
        let dir =
            std::env::temp_dir().join(format!("home-monitor-files-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let root = Root {
            id: "test".into(),
            label: "Test".into(),
            path: dir.clone(),
            writable: true,
        };
        symlink("/etc", dir.join("escape")).unwrap();
        assert!(directory(&root, "..").is_err());
        assert!(directory(&root, "escape").is_err());
        assert!(open_download(&root, "escape/passwd").is_err());
        let up = Upload {
            root: "test".into(),
            path: "".into(),
            name: "sample.txt".into(),
        };
        save_upload(&root, &up, b"hello").unwrap();
        assert!(save_upload(&root, &up, b"other").is_err());
        assert_eq!(fs::read(dir.join("sample.txt")).unwrap(), b"hello");
        assert!(list_entries(&root, "").unwrap()["entries"].is_array());
        let op = Operation {
            root: "test".into(),
            path: "".into(),
            operation: "rename".into(),
            name: "sample.txt".into(),
            new_name: Some("renamed.txt".into()),
        };
        operation(&root, &op).unwrap();
        assert!(dir.join("renamed.txt").is_file());
        fs::remove_dir_all(dir).unwrap();
    }
}
