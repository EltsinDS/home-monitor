use crate::{
    config::{Config, FanVisibility},
    history::{self, Sample},
    now,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ffi::CString,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{process::Command, time::timeout};

type Metrics = BTreeMap<String, f64>;

fn read(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}
fn number(path: impl AsRef<Path>) -> Option<f64> {
    read(path)?.parse::<f64>().ok().filter(|n| n.is_finite())
}
fn children(path: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut list: Vec<_> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|p| p.path())
        .collect();
    list.sort();
    list
}
fn basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn metric(metrics: &mut Metrics, key: impl Into<String>, value: Option<f64>) -> Option<f64> {
    if let Some(value) = value.filter(|v| v.is_finite()) {
        metrics.insert(key.into(), value);
    }
    value
}
fn ratio(numerator: f64, denominator: f64) -> Option<f64> {
    (denominator > 0.0).then(|| (100.0 * numerator / denominator).clamp(0.0, 100.0))
}
fn temp(path: &Path) -> Option<f64> {
    number(path)
        .map(|v| v / 1000.0)
        .filter(|v| (-40.0..=200.0).contains(v))
}
fn hwmon_temp(path: &Path) -> Option<f64> {
    temp(&path.join("temp1_input"))
}

async fn command(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args).kill_on_drop(true).env("LC_ALL", "C");
    let output = timeout(Duration::from_secs(8), command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() && program != "smartctl" {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}
async fn command_json(program: &str, args: &[&str]) -> Option<Value> {
    serde_json::from_str(&command(program, args).await?).ok()
}

#[derive(Default)]
struct Counters {
    cpu: Option<(u64, u64)>,
    disk: HashMap<String, (u64, u64, u64)>,
    net: HashMap<String, (u64, u64)>,
    last: Option<Instant>,
}
fn cpu_ticks() -> Option<(u64, u64)> {
    let stat = read("/proc/stat")?;
    let ticks: Vec<u64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|s| s.parse().ok())
        .collect();
    if ticks.len() < 5 {
        return None;
    }
    Some((ticks.iter().sum(), ticks[3] + ticks[4]))
}
fn cpu_temperature(hwmon: &[PathBuf]) -> Option<f64> {
    for sensor in hwmon {
        let name = read(sensor.join("name")).unwrap_or_default();
        if [
            "k10temp",
            "coretemp",
            "zenpower",
            "cpu_thermal",
            "cpu-thermal",
            "soc_thermal",
            "acpitz",
        ]
        .contains(&name.as_str())
        {
            let inputs = children(sensor)
                .into_iter()
                .filter(|p| basename(p).ends_with("_input") && basename(p).starts_with("temp"));
            if let Some(value) = inputs.filter_map(|p| temp(&p)).max_by(f64::total_cmp) {
                return Some(value);
            }
        }
    }
    children("/sys/class/thermal").into_iter().find_map(|p| {
        let name = read(p.join("type"))?.to_lowercase();
        (name.contains("cpu") || name.contains("soc"))
            .then(|| temp(&p.join("temp")))
            .flatten()
    })
}
fn cpu_info() -> (String, usize) {
    let info = read("/proc/cpuinfo").unwrap_or_default();
    let model = info
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| ["model name", "Hardware", "Processor"].contains(&k.trim()))
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_else(|| "CPU".into());
    let threads = info
        .lines()
        .filter(|l| {
            l.split_once(':')
                .is_some_and(|(k, _)| k.trim() == "processor")
        })
        .count();
    (model, threads.max(1))
}
fn cpu(previous: &Counters, current: &Counters, hwmon: &[PathBuf], metrics: &mut Metrics) -> Value {
    let usage = previous
        .cpu
        .zip(current.cpu)
        .and_then(|((old, old_idle), (new, new_idle))| {
            let total = new.checked_sub(old)?;
            let idle = new_idle.checked_sub(old_idle)?;
            ratio(total.saturating_sub(idle) as f64, total as f64)
        });
    let (model, threads) = cpu_info();
    let load: Vec<f64> = read("/proc/loadavg")
        .unwrap_or_default()
        .split_whitespace()
        .take(3)
        .filter_map(|v| v.parse().ok())
        .collect();
    let uptime =
        read("/proc/uptime").and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok());
    json!({"model":model,"threads":threads,"usage":metric(metrics,"cpu.usage",usage),"temperature":metric(metrics,"cpu.temperature",cpu_temperature(hwmon)),"load":load,"uptime":uptime})
}
fn memory(hwmon: &[PathBuf], metrics: &mut Metrics) -> Value {
    let text = read("/proc/meminfo").unwrap_or_default();
    let info: HashMap<&str, u64> = text
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k, v.split_whitespace().next()?.parse::<u64>().ok()? * 1024))
        })
        .collect();
    let total = *info.get("MemTotal").unwrap_or(&0);
    let available = *info
        .get("MemAvailable")
        .or_else(|| info.get("MemFree"))
        .unwrap_or(&0);
    let used = total.saturating_sub(available);
    let swap_total = *info.get("SwapTotal").unwrap_or(&0);
    let swap_used = swap_total.saturating_sub(*info.get("SwapFree").unwrap_or(&0));
    let sensors: Vec<Value> = hwmon
        .iter()
        .filter_map(|path| {
            let name = read(path.join("name"))?;
            if !["jc42", "spd5118", "dimmtemp", "ts5111", "ts5118"].contains(&name.as_str())
                && !name.contains("dimm")
            {
                return None;
            }
            let value = hwmon_temp(path)?;
            Some(json!({"name":format!("{} ({})",name,basename(path)),"temperature":value}))
        })
        .collect();
    let temperature = sensors
        .iter()
        .filter_map(|s| s["temperature"].as_f64())
        .max_by(f64::total_cmp);
    json!({"total":total,"used":used,"available":available,"usage":metric(metrics,"memory.usage",ratio(used as f64,total as f64)),"temperature":metric(metrics,"memory.temperature",temperature),"sensors":sensors,"swap_total":swap_total,"swap_used":swap_used})
}
/// A zero tachometer reading alone cannot distinguish an unplugged header from a stalled fan.
/// Remember channels that have reported real rotation; allow administrators to override them.
fn fan_visible(
    seen: &mut BTreeSet<String>,
    visibility: &FanVisibility,
    id: &str,
    rpm: Option<f64>,
) -> bool {
    if visibility.exclude.iter().any(|v| v == id) {
        return false;
    }
    let rotating = rpm.is_some_and(|v| v > 0.0);
    if rotating && seen.len() < 256 {
        seen.insert(id.to_owned());
    }
    rotating
        || visibility.show_unobserved
        || seen.contains(id)
        || visibility.include.iter().any(|v| v == id)
}
fn load_fan_inventory(dir: &Path) -> BTreeSet<String> {
    fs::read_to_string(dir.join("fan-inventory.json"))
        .ok()
        .and_then(|v| serde_json::from_str::<BTreeSet<String>>(&v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|id| id.len() <= 256)
        .take(256)
        .collect()
}
fn save_fan_inventory(dir: &Path, seen: &BTreeSet<String>) -> std::io::Result<()> {
    let temporary = dir.join("fan-inventory.tmp");
    let file = fs::File::create(&temporary)?;
    serde_json::to_writer(file, seen)?;
    fs::rename(temporary, dir.join("fan-inventory.json"))
}
fn fans(
    hwmon: &[PathBuf],
    metrics: &mut Metrics,
    seen: &mut BTreeSet<String>,
    visibility: &FanVisibility,
) -> (Vec<Value>, Vec<Value>) {
    let mut result = Vec::new();
    let mut controls = Vec::new();
    for sensor in hwmon {
        let name = read(sensor.join("name")).unwrap_or_else(|| basename(sensor));
        let device = fs::canonicalize(sensor.join("device"))
            .ok()
            .map(|p| basename(&p))
            .unwrap_or_else(|| basename(sensor));
        for path in children(sensor) {
            let file = basename(&path);
            let Some(index) = file
                .strip_prefix("fan")
                .and_then(|s| s.strip_suffix("_input"))
            else {
                continue;
            };
            if index.is_empty() || !index.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let id = format!("{name}.{device}.fan{index}");
            let rpm = number(&path).filter(|n| *n >= 0.0);
            if !fan_visible(seen, visibility, &id, rpm) {
                continue;
            }
            let label = read(sensor.join(format!("fan{index}_label")))
                .unwrap_or_else(|| format!("Fan {index}"));
            let pwm = number(sensor.join(format!("pwm{index}")))
                .map(|n| (n / 255.0 * 100.0).clamp(0.0, 100.0));
            let confirmed = seen.contains(&id)
                || visibility.include.contains(&id)
                || rpm.is_some_and(|v| v > 0.0);
            let state = if !confirmed {
                "unconfirmed"
            } else if rpm.is_none() {
                "unavailable"
            } else if rpm == Some(0.0) {
                "stopped"
            } else {
                "running"
            };
            result.push(json!({"id":id,"sensor":name,"label":label,"state":state,"rpm":metric(metrics,format!("fan.{id}.rpm"),rpm),"pwm":pwm}));
        }
        // PWM-only outputs do not establish that a physical fan or tachometer is attached.
        for path in children(sensor) {
            let file = basename(&path);
            let Some(index) = file.strip_prefix("pwm") else {
                continue;
            };
            if index.is_empty()
                || !index.chars().all(|c| c.is_ascii_digit())
                || sensor.join(format!("fan{index}_input")).exists()
            {
                continue;
            }
            if let Some(pwm) = number(&path).map(|n| (n / 255.0 * 100.0).clamp(0.0, 100.0)) {
                controls.push(json!({"id":format!("{name}.{device}.pwm{index}"),"sensor":name,"label":format!("PWM {index}"),"pwm":pwm}));
            }
        }
    }
    (result, controls)
}
/// Expose motherboard channels by their kernel labels. Auxiliary/voltage mappings are often board-specific.
fn motherboard(hwmon: &[PathBuf], metrics: &mut Metrics) -> Vec<Value> {
    let mut result = Vec::new();
    for sensor in hwmon {
        let name = read(sensor.join("name")).unwrap_or_default();
        if !(name.starts_with("nct")
            || name.starts_with("it87")
            || name.starts_with("asus")
            || name.starts_with("gigabyte")
            || name.starts_with("w836")
            || name.starts_with("w837"))
        {
            continue;
        }
        let device = fs::canonicalize(sensor.join("device"))
            .ok()
            .map(|p| basename(&p))
            .unwrap_or_else(|| basename(sensor));
        for path in children(sensor) {
            let file = basename(&path);
            let Some(channel) = file.strip_suffix("_input") else {
                continue;
            };
            let (kind, unit, scale) = if channel
                .strip_prefix("temp")
                .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            {
                ("temperature", "°C", 0.001)
            } else if channel
                .strip_prefix("in")
                .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            {
                ("voltage", "V", 0.001)
            } else {
                continue;
            };
            let id = format!("{name}.{device}.{channel}");
            let label =
                read(sensor.join(format!("{channel}_label"))).unwrap_or_else(|| channel.to_owned());
            let value = number(&path).map(|v| v * scale);
            let alarm = number(sensor.join(format!("{channel}_alarm"))).map(|v| v != 0.0);
            // Raw channels need board-specific mapping; do not identify an auxiliary input as a component.
            let verified = kind == "temperature"
                && [
                    "CPUTIN",
                    "CPU",
                    "CPU Temperature",
                    "Motherboard",
                    "System",
                    "MB",
                ]
                .iter()
                .any(|v| label.eq_ignore_ascii_case(v));
            result.push(json!({"id":id,"sensor":name,"label":label,"kind":kind,"unit":unit,"value":metric(metrics,format!("board.{id}"),value),"alarm":alarm,"verified":verified}));
        }
    }
    result
}
async fn docker_networks() -> Value {
    let Some(text) = command("docker", &["network", "ls", "--format", "{{json .}}"]).await else {
        return Value::Null;
    };
    let list: Vec<_> = json_lines(&text)
        .iter()
        .map(|v| fields(v, &["ID", "Name", "Driver", "Scope"]))
        .collect();
    json!(list)
}
fn disk_counters() -> HashMap<String, (u64, u64, u64)> {
    read("/proc/diskstats")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let f: Vec<_> = line.split_whitespace().collect();
            Some((
                f.get(2)?.to_string(),
                (
                    f.get(5)?.parse().ok()?,
                    f.get(9)?.parse().ok()?,
                    f.get(12)?.parse().ok()?,
                ),
            ))
        })
        .collect()
}
fn network_counters() -> HashMap<String, (u64, u64)> {
    read("/proc/net/dev")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (name, values) = line.split_once(':')?;
            let f: Vec<_> = values.split_whitespace().collect();
            Some((
                name.trim().to_owned(),
                (f.first()?.parse().ok()?, f.get(8)?.parse().ok()?),
            ))
        })
        .collect()
}
fn fs_space(mount: &str) -> Option<Value> {
    let path = CString::new(Path::new(mount).as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    let stat = unsafe { stat.assume_init() };
    let total = stat.f_blocks.saturating_mul(stat.f_frsize);
    let used = stat
        .f_blocks
        .saturating_sub(stat.f_bfree)
        .saturating_mul(stat.f_frsize);
    let available = stat.f_bavail.saturating_mul(stat.f_frsize);
    Some(
        json!({"mount":mount,"total":total,"used":used,"available":available,"usage":ratio(used as f64,total as f64)}),
    )
}
fn mountpoints(node: &Value, mounts: &mut Vec<String>) {
    if let Some(items) = node["mountpoints"].as_array() {
        for mount in items.iter().filter_map(Value::as_str) {
            if mount.starts_with('/') && !mounts.iter().any(|m| m == mount) {
                mounts.push(mount.into());
            }
        }
    }
    if let Some(children) = node["children"].as_array() {
        for child in children {
            mountpoints(child, mounts);
        }
    }
}
async fn block_devices() -> Vec<Value> {
    command_json(
        "lsblk",
        &[
            "-J",
            "-b",
            "-o",
            "NAME,KNAME,PATH,TYPE,SIZE,MODEL,TRAN,MOUNTPOINTS",
        ],
    )
    .await
    .and_then(|v| v["blockdevices"].as_array().cloned())
    .unwrap_or_default()
}
async fn smart_info(devices: &[Value]) -> HashMap<String, Value> {
    let mut tasks = tokio::task::JoinSet::new();
    for disk in devices.iter().filter(|d| d["type"] == "disk") {
        let Some(name) = disk["kname"].as_str().map(str::to_owned) else {
            continue;
        };
        let Some(path) = disk["path"].as_str().map(str::to_owned) else {
            continue;
        };
        if !path.starts_with("/dev/") {
            continue;
        }
        tasks.spawn(async move {
            let result=command_json("smartctl",&["-j","-H","-A","-n","standby",&path]).await;
            (name,result.filter(|data|data["smart_status"]["passed"].is_boolean()||data["temperature"]["current"].is_number()).map(|data|json!({"timestamp":now(),"passed":data["smart_status"]["passed"],"temperature":data["temperature"]["current"],"hours":data["power_on_time"]["hours"],"wear":data["nvme_smart_health_information_log"]["percentage_used"]})))
        });
    }
    let mut result = HashMap::new();
    while let Some(task) = tasks.join_next().await {
        if let Ok((name, Some(value))) = task {
            result.insert(name, value);
        }
    }
    result
}
fn disk_temp(name: &str, hwmon: &[PathBuf]) -> Option<f64> {
    let sys = fs::canonicalize(Path::new("/sys/class/block").join(name)).ok()?;
    for h in hwmon {
        let device = fs::canonicalize(h.join("device")).ok();
        if let Some(device) = device
            && (sys.starts_with(&device) || device.starts_with(&sys))
            && let Some(t) = hwmon_temp(h)
        {
            return Some(t);
        }
    }
    None
}
fn disks(
    devices: &[Value],
    smart: &HashMap<String, Value>,
    hwmon: &[PathBuf],
    old: &Counters,
    new: &Counters,
    elapsed: Option<f64>,
    metrics: &mut Metrics,
) -> Vec<Value> {
    let mut result = Vec::new();
    for disk in devices
        .iter()
        .filter(|d| d["type"] == "disk" || d["type"] == "mpath")
    {
        let Some(name) = disk["kname"].as_str() else {
            continue;
        };
        let rate = old
            .disk
            .get(name)
            .zip(new.disk.get(name))
            .zip(elapsed)
            .and_then(|(((r0, w0, u0), (r1, w1, u1)), s)| {
                Some((
                    r1.checked_sub(*r0)? as f64 * 512.0 / s,
                    w1.checked_sub(*w0)? as f64 * 512.0 / s,
                    (u1.checked_sub(*u0)? as f64 / 10.0 / s).clamp(0., 100.),
                ))
            });
        let temperature =
            disk_temp(name, hwmon).or_else(|| smart.get(name)?.get("temperature")?.as_f64());
        let mut mounts = Vec::new();
        mountpoints(disk, &mut mounts);
        mounts.sort_by_key(|m| (m.len(), m.clone()));
        let mut seen = HashSet::new();
        let filesystems: Vec<_> = mounts
            .iter()
            .filter_map(|m| {
                let dev = fs::metadata(m).ok()?.dev();
                if seen.insert(dev) { fs_space(m) } else { None }
            })
            .collect();
        let key = format!("disk.{name}");
        result.push(json!({"id":name,"model":disk["model"].as_str().map(str::trim),"transport":disk["tran"],"size":disk["size"],"filesystems":filesystems,"temperature":metric(metrics,format!("{key}.temperature"),temperature),"read":metric(metrics,format!("{key}.read"),rate.map(|r|r.0)),"write":metric(metrics,format!("{key}.write"),rate.map(|r|r.1)),"usage":metric(metrics,format!("{key}.usage"),rate.map(|r|r.2)),"smart":smart.get(name)}));
    }
    // Virtual hosts may have a root filesystem with no visible physical device.
    if !result.iter().any(|d| {
        d["filesystems"]
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f["mount"] == "/"))
    }) && let Some(root) = fs_space("/")
    {
        result.push(json!({"id":"root","model":"Root filesystem","filesystems":[root]}));
    }
    result
}
async fn gpus(metrics: &mut Metrics) -> Vec<Value> {
    let nvidia = command(
        "nvidia-smi",
        &[
            "--query-gpu=pci.bus_id,name,utilization.gpu,temperature.gpu",
            "--format=csv,noheader,nounits",
        ],
    )
    .await
    .unwrap_or_default();
    let pci = command("lspci", &["-mm"]).await.unwrap_or_default();
    let cards = children("/sys/class/drm");
    let mut result = Vec::new();
    for card in cards {
        let name = basename(&card);
        if !name
            .strip_prefix("card")
            .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        {
            continue;
        }
        let device = card.join("device");
        if !device.exists() {
            continue;
        }
        let bus = fs::canonicalize(&device)
            .ok()
            .map(|p| basename(&p))
            .unwrap_or_else(|| name.clone());
        let short = bus.split_once(':').map(|(_, b)| b).unwrap_or(&bus);
        let model = pci
            .lines()
            .find(|line| line.starts_with(&format!("{short} ")))
            .and_then(|line| {
                let q: Vec<_> = line.split('"').collect();
                Some(format!("{} {}", q.get(3)?, q.get(5)?))
            })
            .unwrap_or_else(|| format!("GPU {bus}"));
        let mut usage = number(device.join("gpu_busy_percent"));
        let mut temperature = children(device.join("hwmon"))
            .iter()
            .find_map(|h| hwmon_temp(h));
        let mut model = model;
        for line in nvidia.lines() {
            let f: Vec<_> = line.split(',').map(str::trim).collect();
            if f.len() == 4 && f[0].to_lowercase().ends_with(&short.to_lowercase()) {
                model = f[1].into();
                usage = f[2].parse().ok();
                temperature = f[3].parse().ok();
            }
        }
        let key = format!("gpu.{name}");
        result.push(json!({"id":name,"model":model,"driver":fs::canonicalize(device.join("driver")).ok().map(|p|basename(&p)),"usage":metric(metrics,format!("{key}.usage"),usage),"temperature":metric(metrics,format!("{key}.temperature"),temperature)}));
    }
    // NVIDIA compute-only devices may have no DRM card.
    for line in nvidia.lines() {
        let f: Vec<_> = line.split(',').map(str::trim).collect();
        if f.len() != 4 {
            continue;
        }
        let short = f[0].split_once(':').map(|(_, b)| b).unwrap_or(f[0]);
        // A DRM card has a PCI device matching this NVIDIA entry.
        if children("/sys/class/drm").iter().any(|p| {
            fs::canonicalize(p.join("device"))
                .ok()
                .is_some_and(|d| basename(&d).to_lowercase().ends_with(&short.to_lowercase()))
        }) {
            continue;
        }
        let id = f[0].to_lowercase();
        let key = format!("gpu.{id}");
        result.push(json!({"id":id,"model":f[1],"usage":metric(metrics,format!("{key}.usage"),f[2].parse().ok()),"temperature":metric(metrics,format!("{key}.temperature"),f[3].parse().ok())}));
    }
    result
}
async fn network(
    old: &Counters,
    new: &Counters,
    elapsed: Option<f64>,
    metrics: &mut Metrics,
) -> Value {
    let (addresses, routes, links) = tokio::join!(
        command_json("ip", &["-j", "addr", "show"]),
        command_json("ip", &["-j", "-4", "route", "show", "default"]),
        command_json("ip", &["-d", "-j", "link", "show"])
    );
    let mut interfaces = Vec::new();
    let mut names: Vec<_> = new.net.keys().filter(|n| n.as_str() != "lo").collect();
    names.sort();
    for name in names {
        let (rx, tx) = new.net[name];
        let rate = old.net.get(name).zip(elapsed).and_then(|((r, t), s)| {
            Some((
                rx.checked_sub(*r)? as f64 * 8.0 / s,
                tx.checked_sub(*t)? as f64 * 8.0 / s,
            ))
        });
        let interface = addresses
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|i| i["ifname"] == name.as_str()));
        let ips: Vec<_> = interface
            .and_then(|i| i["addr_info"].as_array())
            .into_iter()
            .flatten()
            .filter(|a| a["scope"] == "global")
            .filter_map(|a| a["local"].as_str())
            .collect();
        let state = read(Path::new("/sys/class/net").join(name).join("operstate"));
        let sys = Path::new("/sys/class/net").join(name);
        let kind = links
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|i| i["ifname"] == name.as_str()))
            .and_then(|i| i["linkinfo"]["info_kind"].as_str())
            .unwrap_or_default();
        let group = if name == "tailscale0"
            || ["tun", "wireguard", "vti", "vti6", "gre", "ip6gre"].contains(&kind)
        {
            "vpn"
        } else if sys.join("wireless").exists() || sys.join("phy80211").exists() {
            "wifi"
        } else if sys.join("device").exists() {
            "ethernet"
        } else if name == "docker0" || kind == "veth" || name.starts_with("br-") {
            "container"
        } else {
            "virtual"
        };
        let key = format!("net.{name}");
        interfaces.push(json!({"id":name,"kind":kind,"group":group,"state":state,"addresses":ips,"rx":metric(metrics,format!("{key}.rx"),rate.map(|r|r.0)),"tx":metric(metrics,format!("{key}.tx"),rate.map(|r|r.1)),"rx_bytes":rx,"tx_bytes":tx}));
    }
    let default_route = routes
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|r| r.first())
        .map(|r| json!({"device":r["dev"],"gateway":r["gateway"]}));
    json!({"interfaces":interfaces,"default_route":default_route})
}
fn fields(value: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| value.get(key).map(|v| (key.to_owned(), v.clone())))
            .collect(),
    )
}
async fn tailscale() -> Value {
    let Some(value) = command_json("tailscale", &["status", "--json"]).await else {
        return Value::Null;
    };
    let keys = [
        "HostName",
        "OS",
        "Online",
        "Active",
        "TailscaleIPs",
        "RxBytes",
        "TxBytes",
        "ExitNodeOption",
        "ExitNode",
        "Relay",
    ];
    let mut peers: Vec<Value> = value["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|p| p.values())
        .map(|p| {
            let mut peer = fields(p, &keys);
            peer["Direct"] = json!(p["CurAddr"].as_str().is_some_and(|x| !x.is_empty()));
            peer
        })
        .collect();
    peers.sort_by_key(|p| p["HostName"].as_str().unwrap_or_default().to_lowercase());
    json!({"state":value["BackendState"],"self":fields(&value["Self"],&keys),"peers":peers})
}
fn json_lines(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
async fn docker() -> Value {
    let Some(text) = command("docker", &["ps", "-a", "--format", "{{json .}}"]).await else {
        return Value::Null;
    };
    let mut list: Vec<_> = json_lines(&text)
        .iter()
        .map(|v| fields(v, &["ID", "Names", "Image", "State", "Status", "Ports"]))
        .collect();
    let mut args = vec!["stats", "--no-stream", "--format", "{{json .}}"];
    args.extend(
        list.iter()
            .filter(|c| c["State"] == "running")
            .filter_map(|c| c["ID"].as_str()),
    );
    let stats = if args.len() > 4 {
        command("docker", &args)
            .await
            .map(|s| json_lines(&s))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for item in &mut list {
        item["protected"] = json!(crate::management::protected_container(
            item["Names"].as_str().unwrap_or(""),
            item["Image"].as_str().unwrap_or(""),
            ""
        ));
        if let Some(row) = stats.iter().find(|v| v["ID"] == item["ID"]) {
            for (key, value) in fields(row, &["CPUPerc", "MemUsage", "MemPerc", "NetIO", "BlockIO"])
                .as_object()
                .unwrap()
            {
                item[key] = value.clone();
            }
        }
    }
    json!(list)
}

async fn services() -> Value {
    let Some(value) = command_json(
        "systemctl",
        &[
            "list-units",
            "--type=service",
            "--all",
            "--output=json",
            "--no-pager",
        ],
    )
    .await
    else {
        return Value::Null;
    };
    let Some(units) = value.as_array() else {
        return Value::Null;
    };
    json!(
        units
            .iter()
            .take(512)
            .map(|unit| fields(unit, &["unit", "load", "active", "sub", "description"]))
            .collect::<Vec<_>>()
    )
}

fn property(interface: &Value, key: &str) -> Value {
    interface[key]["data"].clone()
}
fn parse_bluetooth(value: &Value) -> Option<Value> {
    let objects = value["data"].get(0)?.as_object()?;
    let mut adapters = Vec::new();
    let mut devices = Vec::new();
    for (path, interfaces) in objects {
        if let Some(adapter) = interfaces.get("org.bluez.Adapter1") {
            adapters.push(json!({"id":path.rsplit('/').next(),"name":property(adapter,"Alias"),"address":property(adapter,"Address"),"powered":property(adapter,"Powered"),"discoverable":property(adapter,"Discoverable"),"pairable":property(adapter,"Pairable")}));
        }
        if let Some(device) = interfaces.get("org.bluez.Device1") {
            let battery = interfaces
                .get("org.bluez.Battery1")
                .map(|v| property(v, "Percentage"));
            devices.push(json!({"name":property(device,"Alias"),"address":property(device,"Address"),"paired":property(device,"Paired"),"connected":property(device,"Connected"),"trusted":property(device,"Trusted"),"rssi":property(device,"RSSI"),"battery":battery,"adapter":property(device,"Adapter").as_str().and_then(|v|v.rsplit('/').next())}));
        }
    }
    Some(
        json!({"state":if adapters.is_empty(){"no_adapter"}else{"ok"},"adapters":adapters,"devices":devices}),
    )
}
async fn bluetooth() -> Value {
    let result = command_json(
        "busctl",
        &[
            "--system",
            "--auto-start=no",
            "--json=short",
            "call",
            "org.bluez",
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
        ],
    )
    .await
    .and_then(|v| parse_bluetooth(&v));
    result.unwrap_or_else(||json!({"state":"unavailable","adapters":children("/sys/class/bluetooth").iter().map(|p|json!({"id":basename(p)})).collect::<Vec<_>>(),"devices":[]}))
}
fn status(enabled: bool, available: bool, partial: bool) -> Value {
    let state = if !enabled {
        "disabled"
    } else if !available {
        "unavailable"
    } else if partial {
        "partial"
    } else {
        "ok"
    };
    json!({"state":state})
}

pub async fn run(
    dir: PathBuf,
    config: Config,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fs::create_dir_all(&dir)?;
    let mut old = Counters::default();
    let mut devices = Vec::new();
    let mut smart = HashMap::new();
    let mut last_scan = 0;
    let mut pruned_day = 0;
    let mut seen_fans = load_fan_inventory(&dir);
    let mut persisted_fan_count = seen_fans.len();
    let mut timer = tokio::time::interval(Duration::from_secs(config.sampling_seconds));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let enabled = &config.collectors;
    loop {
        timer.tick().await;
        let timestamp = now();
        let instant = Instant::now();
        let current = Counters {
            cpu: enabled.cpu.then(cpu_ticks).flatten(),
            disk: if enabled.disks {
                disk_counters()
            } else {
                HashMap::new()
            },
            net: if enabled.network {
                network_counters()
            } else {
                HashMap::new()
            },
            last: Some(instant),
        };
        let elapsed = old
            .last
            .map(|t| instant.duration_since(t).as_secs_f64())
            .filter(|s| *s > 0.0);
        let hwmon = children("/sys/class/hwmon");
        let mut metrics = Metrics::new();
        if enabled.disks && timestamp.saturating_sub(last_scan) >= 60 {
            devices = block_devices().await;
            smart.extend(smart_info(&devices).await);
            smart.retain(|name, data| {
                timestamp.saturating_sub(data["timestamp"].as_u64().unwrap_or(0)) <= 300
                    && devices.iter().any(|d| d["kname"] == name.as_str())
            });
            last_scan = timestamp;
        }
        let cpu = if enabled.cpu {
            cpu(&old, &current, &hwmon, &mut metrics)
        } else {
            Value::Null
        };
        let memory = if enabled.memory {
            memory(&hwmon, &mut metrics)
        } else {
            Value::Null
        };
        let disks = if enabled.disks {
            disks(
                &devices,
                &smart,
                &hwmon,
                &old,
                &current,
                elapsed,
                &mut metrics,
            )
        } else {
            Vec::new()
        };
        let (fans, fan_controls) = if enabled.fans {
            fans(&hwmon, &mut metrics, &mut seen_fans, &config.fan_visibility)
        } else {
            (Vec::new(), Vec::new())
        };
        if seen_fans.len() != persisted_fan_count {
            match save_fan_inventory(&dir, &seen_fans) {
                Ok(()) => persisted_fan_count = seen_fans.len(),
                Err(e) => eprintln!("write fan inventory: {e}"),
            }
        }
        let mut gpu_metrics = Metrics::new();
        let mut network_metrics = Metrics::new();
        let motherboard_data = if enabled.motherboard {
            motherboard(&hwmon, &mut metrics)
        } else {
            Vec::new()
        };
        let (gpu_data, network_data, tail, containers, bluetooth_data, docker_net, service_data) = tokio::join!(
            async {
                if enabled.gpu {
                    gpus(&mut gpu_metrics).await
                } else {
                    Vec::new()
                }
            },
            async {
                if enabled.network {
                    network(&old, &current, elapsed, &mut network_metrics).await
                } else {
                    Value::Null
                }
            },
            async {
                if enabled.tailscale {
                    tailscale().await
                } else {
                    Value::Null
                }
            },
            async {
                if enabled.docker {
                    docker().await
                } else {
                    Value::Null
                }
            },
            async {
                if enabled.bluetooth {
                    bluetooth().await
                } else {
                    Value::Null
                }
            },
            async {
                if enabled.docker {
                    docker_networks().await
                } else {
                    Value::Null
                }
            },
            async {
                if enabled.services {
                    services().await
                } else {
                    Value::Null
                }
            }
        );
        metrics.extend(gpu_metrics);
        metrics.extend(network_metrics);
        let custom:Vec<_>=config.custom_metrics.iter().map(|m|{
            let value=m.value();
            metric(&mut metrics,format!("custom.{}",m.id),value);
            json!({"id":m.id,"label":m.label,"unit":m.unit,"value":value,"chart_max":m.chart_max,"state":if value.is_some(){"ok"}else{"unavailable"}})
        }).collect();
        for disk in &disks {
            for fs in disk["filesystems"].as_array().into_iter().flatten() {
                if let Some(mount) = fs["mount"].as_str() {
                    metric(
                        &mut metrics,
                        format!("filesystem.{mount}.usage"),
                        fs["usage"].as_f64(),
                    );
                }
            }
        }
        if let Some(units) = service_data.as_array() {
            metric(
                &mut metrics,
                "services.failed",
                Some(
                    units
                        .iter()
                        .filter(|unit| unit["active"] == "failed")
                        .count() as f64,
                ),
            );
            for unit in units {
                if let Some(name) = unit["unit"].as_str()
                    && config
                        .management
                        .systemd_units
                        .iter()
                        .any(|allowed| allowed == name)
                {
                    metric(
                        &mut metrics,
                        format!("service.{name}.failed"),
                        Some(if unit["active"] == "failed" { 1.0 } else { 0.0 }),
                    );
                }
            }
        }
        let states = json!({
          "cpu":status(enabled.cpu,!cpu.is_null()&&current.cpu.is_some(),cpu["temperature"].is_null()),
          "memory":status(enabled.memory,memory["total"].as_u64().is_some_and(|v|v>0),memory["temperature"].is_null()),
          "gpu":status(enabled.gpu,!gpu_data.is_empty(),gpu_data.iter().any(|g|g["usage"].is_null()||g["temperature"].is_null())),
          "disks":status(enabled.disks,!disks.is_empty(),disks.iter().any(|d|d["temperature"].is_null()||d["smart"].is_null())),
          "fans":status(enabled.fans,!fans.is_empty(),fans.iter().any(|f|f["rpm"].is_null())),
          "network":status(enabled.network,network_data["interfaces"].as_array().is_some_and(|a|!a.is_empty()),false),
          "tailscale":status(enabled.tailscale,!tail.is_null(),tail["state"]!="Running"),
          "docker":status(enabled.docker,!containers.is_null(),containers.as_array().is_some_and(|a|a.iter().any(|d|d["State"]=="running"&&d["MemUsage"].is_null()))),
          "bluetooth":status(enabled.bluetooth,bluetooth_data["state"]=="ok",false),"motherboard":status(enabled.motherboard,!motherboard_data.is_empty(),false),"services":status(enabled.services,!service_data.is_null(),false)
        });
        let snapshot = json!({"timestamp":timestamp,"hostname":read("/proc/sys/kernel/hostname"),"kernel":read("/proc/sys/kernel/osrelease"),"cpu":cpu,"memory":memory,"gpus":gpu_data,"fans":fans,"fan_controls":fan_controls,"motherboard":motherboard_data,"disks":disks,"network":network_data,"tailscale":tail,"containers":containers,"docker_networks":docker_net,"services":service_data,"bluetooth":bluetooth_data,"custom_metrics":custom,"metrics":metrics,"collectors":states,"sampling_seconds":config.sampling_seconds,"history_days":config.history_days});
        if let Err(e) = history::write_snapshot(&dir, &snapshot, &Sample { timestamp, metrics }) {
            eprintln!("write metrics: {e}");
        }
        let day = timestamp / 86400;
        if day != pruned_day {
            if let Err(e) = history::prune(&dir, day, config.history_days) {
                eprintln!("prune history: {e}");
            }
            pruned_day = day;
        }
        old = current;
    }
}

#[cfg(test)]
mod bluetooth_tests {
    use super::*;
    #[test]
    fn parses_bluez_and_no_adapter() {
        let raw = json!({"data":[{"/org/bluez/hci0":{"org.bluez.Adapter1":{"Powered":{"data":true},"Alias":{"data":"Adapter"}}},"/org/bluez/hci0/dev_TEST":{"org.bluez.Device1":{"Alias":{"data":"Keyboard"},"Connected":{"data":true},"Paired":{"data":true}},"org.bluez.Battery1":{"Percentage":{"data":90}}}}]});
        let parsed = parse_bluetooth(&raw).unwrap();
        assert_eq!(parsed["state"], "ok");
        assert_eq!(parsed["devices"][0]["battery"], 90);
        assert_eq!(
            parse_bluetooth(&json!({"data":[{}]})).unwrap()["state"],
            "no_adapter"
        );
        assert!(parse_bluetooth(&Value::Null).is_none());
    }
}

#[cfg(test)]
mod fan_tests {
    use super::*;
    #[test]
    fn detects_rotating_fans_and_preserves_known_stopped_fans() {
        let mut seen = BTreeSet::new();
        let default = FanVisibility::default();
        assert!(!fan_visible(&mut seen, &default, "unused", Some(0.0)));
        assert!(!fan_visible(&mut seen, &default, "unknown", None));
        assert!(fan_visible(&mut seen, &default, "fan1", Some(1200.0)));
        assert!(fan_visible(&mut seen, &default, "fan1", Some(0.0)));
        assert!(fan_visible(&mut seen, &default, "fan1", None));
        let overrides = FanVisibility {
            include: vec!["fan2".into()],
            exclude: vec!["fan1".into()],
            show_unobserved: false,
        };
        assert!(fan_visible(&mut seen, &overrides, "fan2", Some(0.0)));
        assert!(!fan_visible(&mut seen, &overrides, "fan1", Some(1200.0)));
        assert!(!fan_visible(&mut seen, &overrides, "unused", Some(0.0)));
    }

    #[test]
    fn hardware_channels_and_pwm_only_outputs_are_separate() {
        let path =
            std::env::temp_dir().join(format!("home-monitor-fan-test-{}", std::process::id()));
        let sensor = path.join("hwmon-test");
        let gpu = path.join("gpu-test");
        fs::create_dir_all(&sensor).unwrap();
        fs::create_dir_all(&gpu).unwrap();
        fs::write(sensor.join("name"), "test-controller").unwrap();
        for (index, rpm) in [(1, 1000), (2, 1200), (3, 800), (4, 0), (5, 0)] {
            fs::write(sensor.join(format!("fan{index}_input")), rpm.to_string()).unwrap();
        }
        fs::write(gpu.join("name"), "test-gpu").unwrap();
        fs::write(gpu.join("pwm1"), "128").unwrap();
        let hwmon = [sensor.clone(), gpu];
        let mut seen = BTreeSet::new();
        let mut metrics = Metrics::new();
        let (detected, controls) = fans(&hwmon, &mut metrics, &mut seen, &FanVisibility::default());
        assert_eq!(detected.len(), 3);
        assert_eq!(controls.len(), 1);
        assert_eq!(metrics.len(), 3);
        save_fan_inventory(&path, &seen).unwrap();
        let mut restored = load_fan_inventory(&path);
        fs::write(sensor.join("fan2_input"), "0").unwrap();
        let (detected, _) = fans(
            &hwmon,
            &mut metrics,
            &mut restored,
            &FanVisibility::default(),
        );
        assert_eq!(detected.len(), 3);
        assert!(
            detected
                .iter()
                .any(|f| f["state"] == "stopped" && f["rpm"].as_f64() == Some(0.0))
        );
        fs::remove_dir_all(path).unwrap();
    }
}
