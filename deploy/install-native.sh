#!/bin/bash
# Install the release binary on a Linux systemd host without Docker or a compiler.
set -euo pipefail
if [[ $(id -u) != 0 ]]; then echo 'Run with sudo.' >&2; exit 1; fi
if [[ $(uname -s) != Linux ]] || ! command -v systemctl >/dev/null; then echo 'Linux with systemd is required.' >&2; exit 1; fi
for cmd in curl sha256sum install groupadd useradd getent od tr; do command -v "$cmd" >/dev/null || { echo "Install $cmd first." >&2; exit 1; }; done
case $(uname -m) in x86_64|amd64) arch=amd64;; aarch64|arm64) arch=arm64;; *) echo 'Supported architectures: amd64, arm64.' >&2; exit 1;; esac
version=${HOME_MONITOR_VERSION:-v0.4.0}
[[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Invalid release version.' >&2; exit 1; }
base="https://github.com/EltsinDS/home-monitor/releases/download/$version"
data=${HOME_MONITOR_HOST_DATA:-/var/lib/home-monitor}
port=${HOME_MONITOR_PORT:-19888}
if [[ -e /opt/home-monitor-v2/compose.yaml && ! -e /etc/home-monitor/native.env ]]; then echo 'A Docker deployment exists. Use its update script or stop it before migrating to native installation.' >&2; exit 1; fi
if [[ -f /etc/home-monitor/native.env ]]; then
  data=$(sed -n 's/^DATA=//p' /etc/home-monitor/native.env);port=$(sed -n 's/^PORT=//p' /etc/home-monitor/native.env)
fi
[[ "$data" =~ ^/[a-zA-Z0-9._/-]+$ && "$port" =~ ^[0-9]+$ ]] && ((port>=1024&&port<=65535)) || { echo 'Invalid data directory or port.' >&2; exit 1; }
work=$(mktemp -d);asset="home-monitor-linux-$arch"
cleanup(){ rm -f -- "$work/$asset" "$work/$asset.sha256"; rmdir "$work"; };trap cleanup EXIT
curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "$base/$asset" -o "$work/$asset"
curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "$base/$asset.sha256" -o "$work/$asset.sha256"
expected=$(awk 'NR==1 {print $1}' "$work/$asset.sha256")
actual=$(sha256sum "$work/$asset" | awk '{print $1}')
[[ "$expected" =~ ^[0-9a-f]{64}$ && "$expected" == "$actual" ]] || { echo 'Release checksum mismatch.' >&2; exit 1; }
chmod 0755 "$work/$asset"
"$work/$asset" --version
if ! getent group home-monitor >/dev/null; then groupadd --system home-monitor; fi
if ! id home-monitor-web >/dev/null 2>&1; then useradd --system --gid home-monitor --no-create-home --shell /usr/sbin/nologin home-monitor-web; fi
install -d -o root -g home-monitor -m 0750 /etc/home-monitor "$data"
install -d -o root -g root -m 0755 /opt/home-monitor-native
install -o root -g root -m 0755 "$work/$asset" /opt/home-monitor-native/home-monitor.new
if [[ ! -e /etc/home-monitor/config.json ]]; then
  if [[ ! -s /etc/home-monitor/file-token ]]; then (umask 027; od -An -N32 -tx1 /dev/urandom | tr -d ' \n' > /etc/home-monitor/file-token; printf '\n' >> /etc/home-monitor/file-token); fi
  chown root:home-monitor /etc/home-monitor/file-token; chmod 0640 /etc/home-monitor/file-token
  cat > /etc/home-monitor/config.json <<'JSON'
{
  "$schema": "https://raw.githubusercontent.com/EltsinDS/home-monitor/main/docs/config.schema.json",
  "version": 1,
  "sampling_seconds": 5,
  "history_days": 2,
  "access": {"required": true, "session_days": 30, "secure_cookie": false, "keys": [{"id": "owner", "role": "owner", "file": "/etc/home-monitor/file-token"}]},
  "web": {"base_path": "/", "state_dir": "/var/lib/home-monitor-ui"},
  "management": {},
  "files": []
}
JSON
  chown root:home-monitor /etc/home-monitor/config.json; chmod 0640 /etc/home-monitor/config.json
fi
/opt/home-monitor-native/home-monitor.new check-config
mv -f /opt/home-monitor-native/home-monitor.new /opt/home-monitor-native/home-monitor
printf 'DATA=%s\nPORT=%s\n' "$data" "$port" > /etc/home-monitor/native.env
chmod 0640 /etc/home-monitor/native.env
cat > /etc/systemd/system/home-monitor-agent.service <<UNIT
[Unit]
Description=Home Monitor Linux collector
After=local-fs.target docker.service tailscaled.service bluetooth.service
RequiresMountsFor=$data
[Service]
User=root
Group=home-monitor
UMask=0027
Environment=HOME_MONITOR_DATA=$data
Environment=PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=/opt/home-monitor-native/home-monitor agent
Restart=on-failure
RestartSec=5
ProtectSystem=strict
ReadWritePaths=$data
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
MemoryMax=128M
TasksMax=128
[Install]
WantedBy=multi-user.target
UNIT
cat > /etc/systemd/system/home-monitor-web.service <<UNIT
[Unit]
Description=Home Monitor dashboard
After=network.target home-monitor-agent.service
RequiresMountsFor=$data
[Service]
User=home-monitor-web
Group=home-monitor
StateDirectory=home-monitor-ui
StateDirectoryMode=0750
UMask=0077
Environment=HOME_MONITOR_DATA=$data
Environment=HOME_MONITOR_BIND=127.0.0.1:$port
Environment=HOME_MONITOR_UI_STATE=/var/lib/home-monitor-ui
ExecStart=/opt/home-monitor-native/home-monitor web
Restart=on-failure
RestartSec=5
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
CapabilityBoundingSet=
MemoryMax=192M
TasksMax=128
[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable home-monitor-agent.service home-monitor-web.service
systemctl restart home-monitor-agent.service home-monitor-web.service
for optional in home-monitor-control.service home-monitor-terminal.service; do
  if systemctl is-enabled "$optional" >/dev/null 2>&1; then systemctl restart "$optional"; fi
done
printf 'Home Monitor: http://127.0.0.1:%s/\nOwner key: sudo cat /etc/home-monitor/file-token\n' "$port"
