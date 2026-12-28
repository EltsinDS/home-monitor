//! Versioned, administrator-owned configuration shared by the collector and web service.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Collectors {
    pub cpu: bool,
    pub memory: bool,
    pub gpu: bool,
    pub disks: bool,
    pub fans: bool,
    pub network: bool,
    pub tailscale: bool,
    pub docker: bool,
    pub bluetooth: bool,
    pub motherboard: bool,
    pub services: bool,
}
impl Default for Collectors {
    fn default() -> Self {
        Self {
            cpu: true,
            memory: true,
            gpu: true,
            disks: true,
            fans: true,
            network: true,
            tailscale: true,
            docker: true,
            bluetooth: true,
            motherboard: true,
            services: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Viewer,
    FilesReadonly,
}
impl Role {
    pub fn file_read(self) -> bool {
        matches!(self, Self::Owner | Self::FilesReadonly)
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub id: String,
    pub role: Role,
    pub file: PathBuf,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Access {
    pub required: bool,
    pub session_days: u64,
    pub secure_cookie: bool,
    pub keys: Vec<Key>,
}
impl Default for Access {
    fn default() -> Self {
        Self {
            required: false,
            session_days: 30,
            secure_cookie: false,
            keys: vec![],
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRoot {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    #[serde(default)]
    pub writable: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HwmonSource {
    pub name: String,
    pub attribute: String,
    #[serde(default)]
    pub device: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomMetric {
    pub id: String,
    pub label: String,
    pub unit: String,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub hwmon: Option<HwmonSource>,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub chart_max: Option<f64>,
}
fn one() -> f64 {
    1.0
}
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WebConfig {
    pub base_path: String,
    pub state_dir: Option<PathBuf>,
}
impl Default for WebConfig {
    fn default() -> Self {
        Self {
            base_path: "/".into(),
            state_dir: None,
        }
    }
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Management {
    pub control_socket: Option<PathBuf>,
    pub terminal_socket: Option<PathBuf>,
    pub bluetooth: bool,
    pub wifi_interface: Option<String>,
    pub terminal_cwd: Option<PathBuf>,
    pub docker: bool,
    pub systemd_units: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backups {
    pub directory: Option<PathBuf>,
    pub roots: Vec<String>,
    pub max_archive_bytes: u64,
    pub max_total_bytes: u64,
    pub exclude_names: Vec<String>,
}
impl Default for Backups {
    fn default() -> Self {
        Self {
            directory: None,
            roots: vec![],
            max_archive_bytes: 1024 * 1024 * 1024,
            max_total_bytes: 5 * 1024 * 1024 * 1024,
            exclude_names: ["node_modules", "target", ".venv", ".cache", "__pycache__"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        }
    }
}
pub fn valid_service(unit: &str) -> bool {
    unit.len() <= 128
        && unit.ends_with(".service")
        && !unit.starts_with('-')
        && unit
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.@:".contains(&c))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FanVisibility {
    /// Show unused/unknown tachometer inputs for hardware diagnostics.
    pub show_unobserved: bool,
    /// Explicitly connected fan IDs, including zero-RPM fans before first rotation.
    pub include: Vec<String>,
    /// Formerly observed but physically removed fans, or unused inputs.
    pub exclude: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(rename = "$schema", default)]
    pub _schema: Option<String>,
    pub version: u32,
    pub sampling_seconds: u64,
    pub history_days: u64,
    pub collectors: Collectors,
    pub fan_visibility: FanVisibility,
    pub web: WebConfig,
    pub management: Management,
    pub backups: Backups,
    pub custom_metrics: Vec<CustomMetric>,
    pub access: Access,
    pub files: Vec<FileRoot>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            _schema: None,
            version: 1,
            sampling_seconds: 5,
            history_days: 2,
            collectors: Collectors::default(),
            fan_visibility: FanVisibility::default(),
            web: WebConfig::default(),
            management: Management::default(),
            backups: Backups::default(),
            custom_metrics: vec![],
            access: Access::default(),
            files: vec![],
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
fn distinct<'a>(ids: impl IntoIterator<Item = &'a str>) -> bool {
    let mut set = HashSet::new();
    ids.into_iter().all(|id| valid_id(id) && set.insert(id))
}
impl Config {
    pub fn load() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let explicit = std::env::var_os("HOME_MONITOR_CONFIG");
        let path = explicit
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/etc/home-monitor/config.json"));
        let mut config = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Self>(&text)
                .map_err(|e| format!("Invalid configuration {}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && explicit.is_none() => {
                let mut legacy = Self::default();
                // Keep the 0.2 deployment usable until its administrator migrates to a config file.
                if let Ok(roots) = std::env::var("HOME_MONITOR_FILES") {
                    legacy.files = serde_json::from_str(&roots)?;
                }
                if !legacy.files.is_empty() {
                    legacy.access.keys.push(Key {
                        id: "owner".into(),
                        role: Role::Owner,
                        file: PathBuf::from(std::env::var("HOME_MONITOR_FILE_TOKEN")?),
                    });
                }
                legacy
            }
            Err(e) => {
                return Err(format!("Cannot read configuration {}: {e}", path.display()).into());
            }
        };
        if let Ok(days) = std::env::var("HOME_MONITOR_HISTORY_DAYS") {
            config.history_days = days.parse()?;
        }
        if config.web.state_dir.is_none() {
            config.web.state_dir = std::env::var_os("HOME_MONITOR_UI_STATE")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
        }
        config.validate()?;
        Ok(config)
    }
    pub fn validate(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.version != 1 {
            return Err("Unsupported configuration version; expected 1".into());
        }
        if !(2..=60).contains(&self.sampling_seconds)
            || !(2..=30).contains(&self.history_days)
            || !(1..=90).contains(&self.access.session_days)
        {
            return Err("Invalid sampling_seconds, history_days or session_days".into());
        }
        let base = &self.web.base_path;
        if base != "/"
            && (!base.starts_with('/')
                || base.ends_with('/')
                || base.len() > 128
                || base[1..].split('/').any(|p| !valid_id(p)))
        {
            return Err(
                "Invalid web.base_path; use / or /path, with ASCII letters, numbers, '-' and '_'"
                    .into(),
            );
        }
        for path in [
            &self.web.state_dir,
            &self.management.control_socket,
            &self.management.terminal_socket,
            &self.management.terminal_cwd,
        ]
        .into_iter()
        .flatten()
        {
            if !path.is_absolute() {
                return Err("Web state and management paths must be absolute".into());
            }
        }
        if let Some(iface) = &self.management.wifi_interface
            && (!valid_id(iface) || iface.len() > 15)
        {
            return Err("Invalid Wi-Fi interface name".into());
        }
        if self.management.systemd_units.len() > 64
            || self
                .management
                .systemd_units
                .iter()
                .any(|unit| !valid_service(unit))
        {
            return Err("Invalid management.systemd_units".into());
        }
        if let Some(directory) = &self.backups.directory
            && (!directory.is_absolute()
                || directory == Path::new("/")
                || self.backups.roots.is_empty()
                || !distinct(self.backups.roots.iter().map(String::as_str))
                || self
                    .backups
                    .roots
                    .iter()
                    .any(|id| !self.files.iter().any(|root| &root.id == id))
                || self.files.iter().any(|root| {
                    root.path.starts_with(directory) || directory.starts_with(&root.path)
                })
                || self.backups.max_archive_bytes < 1024 * 1024
                || self.backups.max_archive_bytes > self.backups.max_total_bytes
                || self.backups.max_total_bytes > 1024_u64.pow(4)
                || self.backups.exclude_names.len() > 64
                || self.backups.exclude_names.iter().any(|name| {
                    name.is_empty()
                        || name == "."
                        || name == ".."
                        || name.contains('/')
                        || name.len() > 255
                }))
        {
            return Err("Invalid backup directory, roots or storage limits".into());
        }
        if self.custom_metrics.len() > 64 || self.files.len() > 32 || self.access.keys.len() > 32 {
            return Err(
                "Configuration exceeds the custom metric, file root or access key limit".into(),
            );
        }
        for ids in [&self.fan_visibility.include, &self.fan_visibility.exclude] {
            if ids.len() > 256
                || ids
                    .iter()
                    .any(|id| id.is_empty() || id.len() > 256 || id.chars().any(char::is_control))
            {
                return Err("Invalid fan visibility ID or too many IDs".into());
            }
        }
        if !distinct(self.custom_metrics.iter().map(|m| m.id.as_str()))
            || !distinct(self.files.iter().map(|m| m.id.as_str()))
            || !distinct(self.access.keys.iter().map(|m| m.id.as_str()))
        {
            return Err(
                "IDs must be unique and contain only ASCII letters, numbers, '-' and '_'".into(),
            );
        }
        if (self.access.required || !self.files.is_empty())
            && !self.access.keys.iter().any(|k| k.role == Role::Owner)
        {
            return Err("At least one owner key is required".into());
        }
        for k in &self.access.keys {
            if !k.file.is_absolute() {
                return Err("Access key files must use absolute paths".into());
            }
        }
        for root in &self.files {
            if !root.path.is_absolute() {
                return Err("File roots must use absolute paths".into());
            }
        }
        for metric in &self.custom_metrics {
            if metric.path.is_some() == metric.hwmon.is_some() {
                return Err("A custom metric must specify exactly one path or hwmon source".into());
            }
            if let Some(path) = &metric.path
                && ((!path.starts_with("/sys") && !path.starts_with("/proc"))
                    || path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir)))
            {
                return Err(
                    "Custom metrics may read numeric Linux /sys or /proc files only".into(),
                );
            }
            if let Some(hwmon) = &metric.hwmon
                && (!valid_id(&hwmon.name) || !valid_id(&hwmon.attribute))
            {
                return Err("Invalid hwmon name or attribute".into());
            }
            if !metric.scale.is_finite()
                || !metric.offset.is_finite()
                || metric.chart_max.is_some_and(|x| !x.is_finite() || x <= 0.0)
            {
                return Err("Invalid custom metric scale or chart maximum".into());
            }
        }
        Ok(())
    }
}
impl CustomMetric {
    pub fn value(&self) -> Option<f64> {
        if let Some(path) = &self.path {
            return custom_value(path, self.scale, self.offset);
        }
        let source = self.hwmon.as_ref()?;
        let mut sensors: Vec<_> = fs::read_dir("/sys/class/hwmon")
            .ok()?
            .filter_map(Result::ok)
            .map(|p| p.path())
            .collect();
        sensors.sort();
        sensors.into_iter().find_map(|sensor| {
            if fs::read_to_string(sensor.join("name")).ok()?.trim() != source.name {
                return None;
            }
            if let Some(device) = &source.device
                && !fs::canonicalize(sensor.join("device"))
                    .ok()?
                    .to_string_lossy()
                    .ends_with(device)
            {
                return None;
            }
            custom_value(&sensor.join(&source.attribute), self.scale, self.offset)
        })
    }
}
/// Linux virtual files are read with a strict size bound. Resolved paths must stay in the virtual filesystems.
pub fn custom_value(path: &Path, scale: f64, offset: f64) -> Option<f64> {
    use std::io::Read;
    let path = fs::canonicalize(path).ok()?;
    if !(path.starts_with("/sys") || path.starts_with("/proc")) || !path.is_file() {
        return None;
    }
    // Avoid blocking on special kernel interfaces; individual values must be small numeric text files.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let mut buffer = String::new();
    file.take(256).read_to_string(&mut buffer).ok()?;
    let value = buffer.trim().parse::<f64>().ok()? * scale + offset;
    value.is_finite().then_some(value)
}
use std::os::unix::fs::OpenOptionsExt;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_config() {
        let c: Config =
            serde_json::from_str(r#"{"collectors":{"bluetooth":false},"sampling_seconds":10}"#)
                .unwrap();
        assert!(!c.collectors.bluetooth && c.collectors.cpu);
        c.validate().unwrap();
        let bad: Config = serde_json::from_str(r#"{"access":{"required":true}}"#).unwrap();
        assert!(bad.validate().is_err());
        assert!(custom_value(Path::new("/etc/passwd"), 1.0, 0.0).is_none());
    }
}
