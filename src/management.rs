//! Explicit, limited host operations, separate from the web process. No shell evaluation.
pub(crate) mod reboot;
use crate::{
    auth::{Auth, csrf},
    config::{Config, Management, Role},
    ipc,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{
    net::{UnixListener, UnixStream},
    process::Command,
    sync::Semaphore,
    time::timeout,
};
#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Reboot {
        key: String,
    },
    RebootStatus,
    RebootCancel,
    WifiStatus,
    WifiScan,
    WifiRadio {
        enabled: bool,
    },
    WifiConnect {
        network_id: u32,
    },
    WifiDisconnect,
    WifiReconnect,
    BluetoothPower {
        adapter: String,
        enabled: bool,
    },
    BluetoothScan {
        adapter: String,
    },
    BluetoothConnect {
        adapter: String,
        address: String,
    },
    BluetoothDisconnect {
        adapter: String,
        address: String,
    },
    BluetoothPair {
        adapter: String,
        address: String,
    },
    Docker {
        id: String,
        operation: ServiceOperation,
    },
    Systemd {
        unit: String,
        operation: ServiceOperation,
    },
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceOperation {
    Start,
    Stop,
    Restart,
}
impl ServiceOperation {
    fn command(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}
pub fn protected_container(name: &str, image: &str, project: &str) -> bool {
    name.trim_start_matches('/').starts_with("home-monitor")
        || project.starts_with("home-monitor")
        || image
            .rsplit('/')
            .next()
            .is_some_and(|part| part.starts_with("home-monitor:"))
}
fn valid_container(id: &str) -> bool {
    (12..=64).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn protected_service(unit: &str) -> bool {
    unit.starts_with("home-monitor-")
        || [
            "home-monitor.service",
            "ssh.service",
            "sshd.service",
            "tailscaled.service",
            "systemd-networkd.service",
            "NetworkManager.service",
            "wpa_supplicant.service",
            "docker.service",
            "containerd.service",
        ]
        .contains(&unit)
        || unit.starts_with("wpa_supplicant@")
}
#[derive(Debug, Serialize, Deserialize)]
struct Reply {
    ok: bool,
    code: String,
    data: Value,
}
impl Reply {
    fn success(data: Value) -> Self {
        Self {
            ok: true,
            code: "ok".into(),
            data,
        }
    }
    fn error(code: &str) -> Self {
        Self {
            ok: false,
            code: code.into(),
            data: Value::Null,
        }
    }
}
async fn process(program: &str, args: &[&str], seconds: u64) -> Result<String, Reply> {
    let mut cmd = Command::new(program);
    cmd.args(args).env("LC_ALL", "C").kill_on_drop(true);
    let output = timeout(Duration::from_secs(seconds), cmd.output())
        .await
        .map_err(|_| Reply::error("timeout"))?
        .map_err(|_| Reply::error("unavailable"))?;
    if !output.status.success() {
        return Err(Reply::error("command_failed"));
    }
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    if out.trim().starts_with("FAIL") {
        return Err(Reply::error("command_failed"));
    }
    Ok(out)
}
async fn wpa(iface: &str, client_dir: &str, args: &[&str]) -> Result<String, Reply> {
    // wpa_supplicant must be able to reach the client's datagram socket.
    // The broker's shared runtime directory works with systemd PrivateTmp.
    let mut command = vec!["-i", iface, "-s", client_dir];
    command.extend_from_slice(args);
    process("wpa_cli", &command, 8).await
}
fn status_fields(text: &str) -> Value {
    let fields: serde_json::Map<String, Value> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(k, _)| {
            [
                "ssid",
                "bssid",
                "wpa_state",
                "id",
                "ip_address",
                "freq",
                "key_mgmt",
            ]
            .contains(k)
        })
        .map(|(k, v)| (k.to_owned(), json!(v)))
        .collect();
    Value::Object(fields)
}
fn profiles(text: &str) -> Vec<Value> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<_> = line.split('\t').collect();
            Some(json!({"id":f.first()?.parse::<u32>().ok()?,"ssid":f.get(1)?,"flags":f.get(3)?}))
        })
        .collect()
}
fn scan_results(text: &str) -> Vec<Value> {
    text.lines().skip(1).filter_map(|line|{let f:Vec<_>=line.splitn(5,'\t').collect();let ssid=*f.get(4)?;if ssid.is_empty(){return None;}Some(json!({"bssid":f.first()?,"frequency":f.get(1)?.parse::<u32>().ok(),"signal":f.get(2)?.parse::<i32>().ok(),"security":f.get(3)?,"ssid":ssid}))}).take(200).collect()
}
async fn wifi_status(iface: &str, client_dir: &str) -> Reply {
    match (
        wpa(iface, client_dir, &["status"]).await,
        wpa(iface, client_dir, &["list_networks"]).await,
    ) {
        (Ok(s), Ok(p)) => Reply::success(
            json!({"interface":iface,"status":status_fields(&s),"profiles":profiles(&p)}),
        ),
        _ => Reply::error("unavailable"),
    }
}
/// Do not disconnect a remotely managed server's only working link. Require a live wired default route.
async fn wired_fallback(iface: &str) -> bool {
    let Ok(result) = process("ip", &["-j", "-4", "route", "show", "default"], 3).await else {
        return false;
    };
    let Ok(routes) = serde_json::from_str::<Vec<Value>>(&result) else {
        return false;
    };
    for route in routes {
        let Some(dev) = route["dev"].as_str() else {
            continue;
        };
        let Some(gateway) = route["gateway"].as_str() else {
            continue;
        };
        if dev == iface
            || dev == "lo"
            || !Path::new("/sys/class/net")
                .join(dev)
                .join("device")
                .exists()
            || Path::new("/sys/class/net")
                .join(dev)
                .join("wireless")
                .exists()
            || Path::new("/sys/class/net")
                .join(dev)
                .join("phy80211")
                .exists()
        {
            continue;
        }
        if std::fs::read_to_string(Path::new("/sys/class/net").join(dev).join("carrier"))
            .ok()
            .is_some_and(|s| s.trim() == "1")
            && process("ping", &["-I", dev, "-c", "1", "-W", "2", gateway], 4)
                .await
                .is_ok()
        {
            return true;
        }
    }
    false
}
fn adapter_path(adapter: &str) -> Option<String> {
    let suffix = adapter.strip_prefix("hci")?;
    (!suffix.is_empty() && suffix.len() <= 4 && suffix.bytes().all(|c| c.is_ascii_digit()))
        .then(|| format!("/org/bluez/{adapter}"))
}
fn device_path(adapter: &str, address: &str) -> Option<String> {
    let path = adapter_path(adapter)?;
    let parts: Vec<_> = address.split(':').collect();
    (parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|c| c.is_ascii_hexdigit())))
    .then(|| {
        format!(
            "{path}/dev_{}",
            address.to_ascii_uppercase().replace(':', "_")
        )
    })
}
async fn bluez(args: &[&str], seconds: u64) -> Reply {
    let mut cmd = vec!["--system", "--auto-start=no", "call", "org.bluez"];
    cmd.extend_from_slice(args);
    match process("busctl", &cmd, seconds).await {
        Ok(_) => Reply::success(json!({})),
        Err(e) => e,
    }
}
async fn handle(config: &Management, power: Option<&reboot::Reboot>, action: Action) -> Reply {
    match action {
        Action::Reboot { key } => match power {
            Some(p) => p.schedule(&key).await,
            None => Reply::error("disabled"),
        },
        Action::RebootStatus => match power {
            Some(p) => p.status().await,
            None => Reply::error("disabled"),
        },
        Action::RebootCancel => match power {
            Some(p) => p.cancel().await,
            None => Reply::error("disabled"),
        },
        Action::Docker { id, operation } if config.docker => {
            if !valid_container(&id) {
                return Reply::error("invalid_device");
            }
            // Only existing containers, never a create/exec operation. Inspect protects the dashboard itself.
            let Ok(info)=process("docker", &["inspect","--type","container","--format", "{{json .Name}}\n{{json .Config.Image}}\n{{json (index .Config.Labels \"com.docker.compose.project\")}}", &id], 5).await else { return Reply::error("unavailable"); };
            let fields: Vec<Value> = info
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .collect();
            if fields.len() != 3
                || !fields[0].is_string()
                || !fields[1].is_string()
                || protected_container(
                    fields[0].as_str().unwrap_or(""),
                    fields[1].as_str().unwrap_or(""),
                    fields[2].as_str().unwrap_or(""),
                )
            {
                return Reply::error("protected_resource");
            }
            match process("docker", &[operation.command(), &id], 25).await {
                Ok(_) => Reply::success(json!({})),
                Err(e) => e,
            }
        }
        Action::Systemd { unit, operation } => {
            if !crate::config::valid_service(&unit)
                || protected_service(&unit)
                || !config.systemd_units.contains(&unit)
            {
                return Reply::error("protected_resource");
            }
            match process("systemctl", &[operation.command(), "--", &unit], 25).await {
                Ok(_) => Reply::success(json!({})),
                Err(e) => e,
            }
        }
        Action::BluetoothPower { adapter, enabled } if config.bluetooth => {
            let Some(path) = adapter_path(&adapter) else {
                return Reply::error("invalid_device");
            };
            bluez(
                &[
                    &path,
                    "org.freedesktop.DBus.Properties",
                    "Set",
                    "ssv",
                    "org.bluez.Adapter1",
                    "Powered",
                    "b",
                    if enabled { "true" } else { "false" },
                ],
                8,
            )
            .await
        }
        Action::BluetoothConnect {
            ref adapter,
            ref address,
        }
        | Action::BluetoothDisconnect {
            ref adapter,
            ref address,
        }
        | Action::BluetoothPair {
            ref adapter,
            ref address,
        } if config.bluetooth => {
            let method = match &action {
                Action::BluetoothConnect { .. } => "Connect",
                Action::BluetoothDisconnect { .. } => "Disconnect",
                _ => "Pair",
            };
            let Some(path) = device_path(adapter, address) else {
                return Reply::error("invalid_device");
            };
            bluez(&[&path, "org.bluez.Device1", method], 25).await
        }
        Action::BluetoothScan { adapter } if config.bluetooth => {
            // bluetoothctl's bounded process owns the discovery session and releases it on exit.
            if adapter_path(&adapter).is_none() {
                return Reply::error("invalid_device");
            }
            let controllers = std::fs::read_dir("/sys/class/bluetooth")
                .map(|r| {
                    r.filter_map(Result::ok)
                        .filter(|e| adapter_path(&e.file_name().to_string_lossy()).is_some())
                        .count()
                })
                .unwrap_or(0);
            if controllers != 1 || !Path::new("/sys/class/bluetooth").join(&adapter).exists() {
                return Reply::error("scan_select_unavailable");
            }
            match process("bluetoothctl", &["--timeout", "12", "scan", "on"], 15).await {
                Ok(_) => Reply::success(json!({})),
                Err(e) => e,
            }
        }
        action => {
            let Some(iface) = config.wifi_interface.as_deref() else {
                return Reply::error("disabled");
            };
            let Some(client_dir) = config
                .control_socket
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::to_str)
            else {
                return Reply::error("unavailable");
            };
            match action {
                Action::WifiStatus => wifi_status(iface, client_dir).await,
                Action::WifiScan => {
                    if let Err(e) = wpa(iface, client_dir, &["scan"]).await {
                        return e;
                    }
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    match wpa(iface, client_dir, &["scan_results"]).await {
                        Ok(s) => Reply::success(json!({"networks":scan_results(&s)})),
                        Err(e) => e,
                    }
                }
                Action::WifiRadio { enabled } => {
                    if !enabled && !wired_fallback(iface).await {
                        return Reply::error("wired_fallback_required");
                    }
                    match process(
                        "rfkill",
                        &[if enabled { "unblock" } else { "block" }, "wlan"],
                        5,
                    )
                    .await
                    {
                        Ok(_) => Reply::success(json!({})),
                        Err(e) => e,
                    }
                }
                Action::WifiDisconnect => {
                    if !wired_fallback(iface).await {
                        return Reply::error("wired_fallback_required");
                    }
                    match wpa(iface, client_dir, &["disconnect"]).await {
                        Ok(_) => Reply::success(json!({})),
                        Err(e) => e,
                    }
                }
                Action::WifiReconnect => {
                    let status = wifi_status(iface, client_dir).await;
                    if status.data["status"]["wpa_state"] == "COMPLETED" {
                        return status;
                    }
                    match wpa(iface, client_dir, &["reconnect"]).await {
                        Ok(_) => Reply::success(json!({})),
                        Err(e) => e,
                    }
                }
                Action::WifiConnect { network_id } => {
                    let status = wifi_status(iface, client_dir).await;
                    let id = network_id.to_string();
                    if status.data["status"]["id"] == id
                        && status.data["status"]["wpa_state"] == "COMPLETED"
                    {
                        return status;
                    }
                    if !status.data["profiles"].as_array().is_some_and(|a| {
                        a.iter()
                            .any(|p| p["id"].as_u64() == Some(u64::from(network_id)))
                    }) {
                        return Reply::error("unknown_profile");
                    }
                    if !wired_fallback(iface).await {
                        return Reply::error("wired_fallback_required");
                    }
                    match wpa(iface, client_dir, &["select_network", &id]).await {
                        Ok(_) => Reply::success(json!({})),
                        Err(e) => e,
                    }
                }
                _ => Reply::error("disabled"),
            }
        }
    }
}
struct WebState {
    auth: Arc<Auth>,
    reboot: bool,
    socket: Option<std::path::PathBuf>,
}
async fn request(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Json(action): Json<Action>,
) -> Response {
    let Some(identity) = state.auth.identity(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if identity.role != Role::Owner || identity.cookie && !csrf(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if matches!(
        action,
        Action::Reboot { .. } | Action::RebootCancel | Action::RebootStatus
    ) && !state.reboot
    {
        return (StatusCode::FORBIDDEN, Json(Reply::error("disabled"))).into_response();
    }
    if let Action::Reboot { key } = &action
        && !state.auth.confirm_owner(key, Some(identity))
    {
        return (StatusCode::FORBIDDEN, Json(Reply::error("invalidKey"))).into_response();
    }
    let Some(socket) = &state.socket else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(Reply::error("disabled")),
        )
            .into_response();
    };
    let result = timeout(Duration::from_secs(30), async {
        let mut stream = UnixStream::connect(socket).await?;
        ipc::write_async(&mut stream, &serde_json::to_vec(&action)?).await?;
        let data = ipc::read_async(&mut stream).await?;
        serde_json::from_slice::<Reply>(&data).map_err(std::io::Error::other)
    })
    .await;
    match result {
        Ok(Ok(reply)) => (
            if reply.ok {
                StatusCode::OK
            } else {
                StatusCode::CONFLICT
            },
            Json(reply),
        )
            .into_response(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(Reply::error("unavailable")),
        )
            .into_response(),
    }
}
pub fn router(config: &Config, auth: Arc<Auth>) -> Router {
    Router::new()
        .route("/api/manage", post(request))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(Arc::new(WebState {
            auth,
            reboot: reboot::enabled(config),
            socket: config.management.control_socket.clone(),
        }))
}
pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = config
        .management
        .control_socket
        .as_ref()
        .ok_or("Control socket not configured")?;
    let listener = ipc::bind(path)?;
    listener.set_nonblocking(true)?;
    let listener = UnixListener::from_std(listener)?;
    let power = Arc::new(reboot::Reboot::from_config(&config)?);
    let config = Arc::new(config.management);
    let semaphore = Arc::new(Semaphore::new(1));
    loop {
        let (mut stream, _) = listener.accept().await?;
        let permit = semaphore.clone().try_acquire_owned();
        let config = config.clone();
        let power = power.clone();
        tokio::spawn(async move {
            let reply = match permit {
                Ok(_permit) => {
                    match timeout(Duration::from_secs(4), ipc::read_async(&mut stream)).await {
                        Ok(Ok(bytes)) => match serde_json::from_slice::<Action>(&bytes) {
                            Ok(action) => handle(&config, power.as_ref().as_ref(), action).await,
                            Err(_) => Reply::error("invalid_request"),
                        },
                        _ => Reply::error("invalid_request"),
                    }
                }
                Err(_) => Reply::error("busy"),
            };
            if let Ok(bytes) = serde_json::to_vec(&reply) {
                let _ = timeout(
                    Duration::from_secs(3),
                    ipc::write_async(&mut stream, &bytes),
                )
                .await;
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn reboot_is_opt_in_and_typed() {
        let config = Management::default();
        for action in [
            Action::RebootStatus,
            Action::RebootCancel,
            Action::Reboot { key: String::new() },
        ] {
            assert_eq!(handle(&config, None, action).await.code, "disabled");
        }
        for raw in [
            r#"{"action":"reboot"}"#,
            r#"{"action":"reboot","key":"demo","delay":0}"#,
            r#"{"action":"poweroff"}"#,
        ] {
            assert!(serde_json::from_str::<Action>(raw).is_err());
        }
    }

    #[test]
    fn validates_device_and_profiles() {
        assert!(device_path("hci0", "00:12:34:56:78:9A").is_some());
        assert!(device_path("../hci0", "00:12:34:56:78:9A").is_none());
        assert!(device_path("hci0", "; bad").is_none());
        assert_eq!(
            profiles("network id / ssid / bssid / flags\n0\tTest\tany\t[CURRENT]")[0]["id"],
            0
        );
    }
}
