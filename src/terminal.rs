//! Owner-only browser terminal. A separate, non-root host broker owns the PTY.
use crate::{
    auth::{Auth, csrf},
    config::{Config, Role},
    ipc,
};
use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    os::{fd::RawFd, unix::net::UnixStream as SyncStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::{net::UnixStream, sync::Semaphore, time::timeout};
const MAX_SESSIONS: usize = 2;
struct WebState {
    auth: Arc<Auth>,
    socket: Option<PathBuf>,
    tickets: Mutex<HashMap<String, Instant>>,
    sessions: Arc<Semaphore>,
}
#[derive(Deserialize)]
struct Ticket {
    ticket: String,
}
fn owner(auth: &Auth, headers: &HeaderMap, mutation: bool) -> bool {
    auth.identity(headers)
        .is_some_and(|i| i.role == Role::Owner && (!mutation || !i.cookie || csrf(headers)))
}
async fn ticket(State(state): State<Arc<WebState>>, headers: HeaderMap) -> Response {
    if !owner(&state.auth, &headers, true) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !state.socket.as_ref().is_some_and(|p| p.exists()) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let mut tickets = state.tickets.lock().unwrap_or_else(|e| e.into_inner());
    tickets.retain(|_, when| when.elapsed() < Duration::from_secs(30));
    if tickets.len() >= 32 {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let mut bytes = [0u8; 32];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let value: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    tickets.insert(value.clone(), Instant::now());
    Json(json!({"ticket":value})).into_response()
}
async fn upgrade(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Query(query): Query<Ticket>,
    ws: WebSocketUpgrade,
) -> Response {
    if !owner(&state.auth, &headers, false) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let valid = state
        .tickets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&query.ticket)
        .is_some_and(|t| t.elapsed() < Duration::from_secs(30));
    if !valid {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(path) = state.socket.clone() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(permit) = state.sessions.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            bridge(socket, path).await
        })
}
async fn bridge(mut browser: WebSocket, path: PathBuf) {
    let Ok(Ok(stream)) = timeout(Duration::from_secs(3), UnixStream::connect(path)).await else {
        let _ = browser
            .send(Message::Text("Terminal broker unavailable".into()))
            .await;
        return;
    };
    let (mut read, mut write) = stream.into_split();
    // One session is deliberately bounded; browser closure tears down the host PTY.
    let (mut output, mut input) = browser.split();
    let inbound = async {
        while let Some(Ok(message)) = input.next().await {
            let frame = match message {
                Message::Binary(data) if !data.is_empty() => {
                    let mut frame = vec![b'I'];
                    frame.extend_from_slice(&data);
                    frame
                }
                Message::Text(text) => {
                    let Ok(size) = serde_json::from_str::<[u16; 2]>(&text) else {
                        continue;
                    };
                    let mut frame = vec![b'R'];
                    frame.extend(size[0].to_be_bytes());
                    frame.extend(size[1].to_be_bytes());
                    frame
                }
                Message::Close(_) => break,
                _ => continue,
            };
            if !matches!(
                timeout(
                    Duration::from_secs(15),
                    ipc::write_async(&mut write, &frame)
                )
                .await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    };
    let outbound = async {
        while let Ok(bytes) = ipc::read_async(&mut read).await {
            let message = match bytes[0] {
                b'O' => Message::Binary(bytes[1..].to_vec().into()),
                b'E' => Message::Text(String::from_utf8_lossy(&bytes[1..]).into_owned().into()),
                _ => break,
            };
            if !matches!(
                timeout(Duration::from_secs(15), output.send(message)).await,
                Ok(Ok(()))
            ) {
                break;
            }
            if bytes[0] == b'E' {
                break;
            }
        }
    };
    tokio::select! {_ = tokio::time::sleep(Duration::from_secs(8*3600))=>{},_ = inbound=>{},_ = outbound=>{}}
    let _ = timeout(Duration::from_secs(2), output.send(Message::Close(None))).await;
}
pub fn router(config: &Config, auth: Arc<Auth>) -> Router {
    let state = Arc::new(WebState {
        auth,
        socket: config.management.terminal_socket.clone(),
        tickets: Mutex::new(HashMap::new()),
        sessions: Arc::new(Semaphore::new(MAX_SESSIONS)),
    });
    Router::new()
        .route("/api/terminal/ticket", post(ticket))
        .route("/api/terminal/ws", get(upgrade))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(state)
}
fn nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn write_input(writer: &mut dyn Write, fd: RawFd, mut data: &[u8]) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !data.is_empty() {
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "PTY input blocked"));
        }
        match writer.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let mut poll = libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                if unsafe { libc::poll(&mut poll, 1, 200) } < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    writer.flush()
}

fn session(
    mut stream: SyncStream,
    cwd: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let pair = native_pty_system().openpty(PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    })?;
    let shell = if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    };
    let mut command = CommandBuilder::new(shell);
    command.arg("-l");
    command.cwd(cwd);
    command.env("TERM", "xterm-256color");
    let master_fd = pair.master.as_raw_fd().ok_or("PTY handle unavailable")?;
    nonblocking(master_fd)?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut outbound = stream.try_clone()?;
    outbound.set_write_timeout(Some(Duration::from_secs(15)))?;
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let output = thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        while !cancelled.load(Ordering::Acquire) {
            {
                let mut poll = libc::pollfd {
                    fd: master_fd,
                    events: libc::POLLIN | libc::POLLHUP,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut poll, 1, 250) };
                if ready == 0 {
                    continue;
                }
                if ready < 0 {
                    break;
                }
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(_) => break,
            };
            if n == 0 {
                break;
            }
            let mut bytes = Vec::with_capacity(n + 1);
            bytes.push(b'O');
            bytes.extend_from_slice(&buf[..n]);
            if ipc::write_sync(&mut outbound, &bytes).is_err() {
                break;
            }
        }
        let _ = outbound.shutdown(std::net::Shutdown::Both);
    });
    while let Ok(bytes) = ipc::read_sync(&mut stream) {
        match bytes[0] {
            b'I' => {
                if write_input(writer.as_mut(), master_fd, &bytes[1..]).is_err() {
                    break;
                }
            }
            b'R' if bytes.len() == 5 => {
                let cols = u16::from_be_bytes([bytes[1], bytes[2]]).clamp(2, 400);
                let rows = u16::from_be_bytes([bytes[3], bytes[4]]).clamp(2, 200);
                let _ = pair.master.resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
            _ => break,
        }
    }
    stop.store(true, Ordering::Release);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    drop(writer);
    let _ = child.kill();
    let _ = output.join();
    drop(pair.master);
    let _ = child.wait();
    Ok(())
}
struct Count(Arc<AtomicUsize>);
impl Drop for Count {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
pub fn run(config: Config) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if unsafe { libc::geteuid() } == 0 {
        return Err("Terminal broker must run as a non-root account".into());
    }
    let path = config
        .management
        .terminal_socket
        .as_ref()
        .ok_or("Terminal socket not configured")?;
    let cwd = config
        .management
        .terminal_cwd
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"));
    if !cwd.is_dir() {
        return Err("Terminal working directory unavailable".into());
    }
    let listener = ipc::bind(path)?;
    let active = Arc::new(AtomicUsize::new(0));
    for connection in listener.incoming() {
        let mut stream = connection?;
        if active.fetch_add(1, Ordering::SeqCst) >= MAX_SESSIONS {
            active.fetch_sub(1, Ordering::SeqCst);
            let _ = ipc::write_sync(&mut stream, b"EToo many terminal sessions");
            continue;
        }
        let guard = Count(active.clone());
        let cwd = cwd.clone();
        thread::spawn(move || {
            let _guard = guard;
            let _ = session(stream, &cwd);
        });
    }
    Ok(())
}
