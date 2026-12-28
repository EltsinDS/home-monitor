#!/bin/bash
# Optional host brokers for an existing native or Docker Home Monitor installation.
set -euo pipefail

usage() {
  echo "Usage: sudo bash $0 [--terminal] [--bluetooth] [--wifi-interface INTERFACE]"
  echo "Terminal uses a dedicated non-root user's workspace. Wi-Fi uses wpa_supplicant."
}
terminal=false
bluetooth=false
wifi=""
while (($#)); do
  case "$1" in
    --terminal) terminal=true; shift ;;
    --bluetooth) bluetooth=true; shift ;;
    --wifi-interface)
      [[ $# -ge 2 && "$2" =~ ^[a-zA-Z0-9_-]{1,15}$ ]] || { usage; exit 1; }
      wifi=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) usage; exit 1 ;;
  esac
done
if [[ "$terminal" == false && "$bluetooth" == false && -z "$wifi" ]]; then usage; exit 1; fi
if [[ $(id -u) != 0 ]]; then echo "Run with sudo." >&2; exit 1; fi
command -v python3 >/dev/null || { echo "Install Python 3 for configuration setup." >&2; exit 1; }
config=/etc/home-monitor/config.json
[[ -f "$config" ]] || { echo "Install Home Monitor and configure an owner key first." >&2; exit 1; }
docker_mode=false
if [[ -f /etc/home-monitor/native.env && -x /opt/home-monitor-native/home-monitor ]]; then
  bin=/opt/home-monitor-native/home-monitor
elif [[ -f /opt/home-monitor-v2/compose.yaml && -x /opt/home-monitor-v2/home-monitor ]]; then
  bin=/opt/home-monitor-v2/home-monitor
  docker_mode=true
else
  echo "Home Monitor installation not found." >&2; exit 1
fi
case "$("$bin" --version)" in
  "home-monitor 0."[0-3].*) echo "Install Home Monitor 0.4 or newer first." >&2; exit 1 ;;
esac
if [[ -n "$wifi" ]]; then
  [[ -d "/sys/class/net/$wifi" ]] || { echo "Wi-Fi interface not found." >&2; exit 1; }
  for tool in wpa_cli rfkill ip ping; do command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }; done
  [[ "$(wpa_cli -i "$wifi" ping 2>/dev/null)" == PONG ]] || { echo "The interface must be managed by wpa_supplicant with a control socket." >&2; exit 1; }
fi
if [[ "$bluetooth" == true ]]; then
  for tool in busctl bluetoothctl; do command -v "$tool" >/dev/null || { echo "Install BlueZ and systemd tools first." >&2; exit 1; }; done
fi

control=false
if [[ "$bluetooth" == true || -n "$wifi" ]]; then
  control=true
  cat > /etc/systemd/system/home-monitor-control.service <<UNIT
[Unit]
Description=Home Monitor limited host controls
After=network.target bluetooth.service
[Service]
User=root
Group=home-monitor
UMask=0027
RuntimeDirectory=home-monitor-control
RuntimeDirectoryMode=0750
RuntimeDirectoryPreserve=yes
Environment=HOME_MONITOR_CONFIG=$config
Environment=PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=$bin control
Restart=on-failure
RestartSec=3
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
MemoryMax=128M
TasksMax=64
[Install]
WantedBy=multi-user.target
UNIT
fi

if [[ "$terminal" == true ]]; then
  if ! id home-monitor-terminal >/dev/null 2>&1; then
    useradd --system --user-group --create-home --home-dir /var/lib/home-monitor-terminal --shell /bin/bash home-monitor-terminal
  fi
  terminal_home=$(getent passwd home-monitor-terminal | cut -d: -f6)
  [[ "$terminal_home" =~ ^/(var/lib|srv)/[a-zA-Z0-9._/-]+$ ]] || { echo "Unexpected terminal account home." >&2; exit 1; }
  terminal_group=$(id -gn home-monitor-terminal)
  if [[ "$(id -u home-monitor-terminal)" == 0 || "$terminal_group" != home-monitor-terminal || "$(id -G home-monitor-terminal)" != "$(id -g home-monitor-terminal)" ]]; then
    echo "The terminal account must be non-root with its own group only." >&2; exit 1
  fi
  if [[ ! -d "$terminal_home/workspace" ]]; then
    install -d -o home-monitor-terminal -g "$terminal_group" -m 0750 "$terminal_home/workspace"
  fi
  install -d -o root -g "$terminal_group" -m 0750 /etc/home-monitor-terminal
  python3 - "$terminal_home/workspace" <<'PY'
import json, sys
from pathlib import Path
path = Path("/etc/home-monitor-terminal/config.json")
path.write_text(json.dumps({"management": {"terminal_socket": "/run/home-monitor-terminal/terminal.sock", "terminal_cwd": sys.argv[1]}}, indent=2) + "\n")
PY
  chown root:"$terminal_group" /etc/home-monitor-terminal/config.json
  chmod 0640 /etc/home-monitor-terminal/config.json
  cat > /etc/systemd/system/home-monitor-terminal.service <<UNIT
[Unit]
Description=Home Monitor non-root terminal broker
After=local-fs.target
RequiresMountsFor=$terminal_home/workspace
[Service]
User=home-monitor-terminal
Group=$terminal_group
UMask=0007
RuntimeDirectory=home-monitor-terminal
RuntimeDirectoryMode=0750
RuntimeDirectoryPreserve=yes
ExecStartPre=+/usr/bin/chgrp home-monitor /run/home-monitor-terminal
ExecStartPre=+/usr/bin/chmod 2750 /run/home-monitor-terminal
Environment=HOME_MONITOR_CONFIG=/etc/home-monitor-terminal/config.json
ExecStart=$bin terminal
Restart=on-failure
RestartSec=3
ProtectSystem=full
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
RestrictSUIDSGID=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
CapabilityBoundingSet=
InaccessiblePaths=-/run/docker.sock -/run/podman/podman.sock -/var/lib/lxd/unix.socket -/var/snap/lxd/common/lxd/unix.socket
MemoryMax=256M
TasksMax=128
[Install]
WantedBy=multi-user.target
UNIT
fi

# Preserve all administrator-managed settings and use an atomic replacement.
temporary=$(mktemp /etc/home-monitor/config.json.XXXXXX)
trap 'rm -f -- "$temporary"' EXIT
python3 - "$config" "$temporary" "$control" "$terminal" "$bluetooth" "$wifi" <<'PY'
import json, sys
from pathlib import Path
source, target, control, terminal, bluetooth, wifi = sys.argv[1:]
data = json.loads(Path(source).read_text())
if not any(key.get("role") == "owner" for key in data.get("access", {}).get("keys", [])):
    raise SystemExit("Configure an owner access key before enabling management.")
management = data.setdefault("management", {})
if control == "true":
    management["control_socket"] = "/run/home-monitor-control/control.sock"
if bluetooth == "true":
    management["bluetooth"] = True
if wifi:
    management["wifi_interface"] = wifi
if terminal == "true":
    management["terminal_socket"] = "/run/home-monitor-terminal/terminal.sock"
Path(target).write_text(json.dumps(data, indent=2) + "\n")
PY
chown root:home-monitor "$temporary"; chmod 0640 "$temporary"
HOME_MONITOR_CONFIG="$temporary" "$bin" check-config
mv -f "$temporary" "$config"
systemctl daemon-reload
if [[ "$control" == true ]]; then systemctl enable --now home-monitor-control.service; systemctl restart home-monitor-control.service; fi
if [[ "$terminal" == true ]]; then systemctl enable --now home-monitor-terminal.service; systemctl restart home-monitor-terminal.service; fi

if [[ "$docker_mode" == true ]]; then
  cd /opt/home-monitor-v2
  python3 - "$config" <<'PY'
import json, sys
from pathlib import Path
management = json.loads(Path(sys.argv[1]).read_text()).get("management", {})
mounts = []
if management.get("control_socket") == "/run/home-monitor-control/control.sock":
    mounts.append("      - /run/home-monitor-control:/run/home-monitor-control:ro")
if management.get("terminal_socket") == "/run/home-monitor-terminal/terminal.sock":
    mounts.append("      - /run/home-monitor-terminal:/run/home-monitor-terminal:ro")
Path("compose.management.yaml").write_text("services:\n  web:\n    volumes:\n" + "\n".join(mounts) + "\n")
PY
  compose=(docker compose --project-name home-monitor-v2 -f compose.yaml)
  if [[ -f compose.files.yaml ]]; then compose+=(-f compose.files.yaml); fi
  compose+=(-f compose.management.yaml)
  "${compose[@]}" up -d --force-recreate
else
  systemctl restart home-monitor-web.service
fi
echo "Management enabled. Open Home Monitor with the owner key."
