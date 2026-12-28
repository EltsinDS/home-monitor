#!/bin/bash
set -euo pipefail
if [[ $(id -u) != 0 ]]; then echo 'Run this installer with sudo.' >&2; exit 1; fi
cd "$(dirname "$0")/.."
if [[ $(uname -s) != Linux ]] || ! command -v systemctl >/dev/null || ! docker compose version >/dev/null; then
  echo 'Linux with systemd, Docker Engine 28+ and Docker Compose is required.' >&2; exit 1
fi
data_dir=${HOME_MONITOR_HOST_DATA:-/var/lib/home-monitor}
port=${HOME_MONITOR_PORT:-19888}
if [[ ! "$data_dir" =~ ^/[a-zA-Z0-9._/-]+$ || ! "$port" =~ ^[0-9]+$ ]] || ((port < 1024 || port > 65535)); then
  echo 'Invalid data directory or port.' >&2; exit 1
fi
existing_config=/opt/home-monitor-v2/.env
if [[ -f "$existing_config" ]]; then
  # Reuse the installed data path and port on updates.
  data_dir=$(sed -n 's/^HOME_MONITOR_HOST_DATA=//p' "$existing_config")
  port=$(sed -n 's/^HOME_MONITOR_PORT=//p' "$existing_config")
  if [[ ! "$data_dir" =~ ^/[a-zA-Z0-9._/-]+$ || ! "$port" =~ ^[0-9]+$ ]]; then echo 'Invalid installed configuration.' >&2; exit 1; fi
fi
if [[ ! -x /usr/bin/lsblk ]] && ! command -v lsblk >/dev/null; then echo 'Install util-linux (lsblk) first.' >&2; exit 1; fi
if ! getent group home-monitor >/dev/null; then groupadd --system home-monitor; fi
install -d -o root -g home-monitor -m 0750 "$data_dir"
install -d -o root -g root -m 0755 /opt/home-monitor-v2
install -d -o root -g home-monitor -m 0750 /etc/home-monitor
# Fresh installs require an owner key. Legacy 0.2 file overrides keep their mode until migrated.
if [[ ! -e /etc/home-monitor/config.json && ! -e /opt/home-monitor-v2/compose.files.yaml ]]; then
  if [[ ! -s /etc/home-monitor/file-token ]]; then
    (umask 027; od -An -N32 -tx1 /dev/urandom | tr -d ' \n' > /etc/home-monitor/file-token; printf '\n' >> /etc/home-monitor/file-token)
  fi
  chown root:home-monitor /etc/home-monitor/file-token
  chmod 0640 /etc/home-monitor/file-token
  install -o root -g home-monitor -m 0640 deploy/config.example.json /etc/home-monitor/config.json
fi
image=home-monitor:local-v2
docker build --build-arg "CARGO_NET_OFFLINE=${CARGO_NET_OFFLINE:-false}" -t "$image" .
container=$(docker create "$image")
cleanup(){ docker rm "$container" >/dev/null 2>&1 || true; }
trap cleanup EXIT
docker cp "$container:/usr/local/bin/home-monitor" /opt/home-monitor-v2/home-monitor.new
chmod 0755 /opt/home-monitor-v2/home-monitor.new
chown root:root /opt/home-monitor-v2/home-monitor.new
/opt/home-monitor-v2/home-monitor.new check-config
mv -f /opt/home-monitor-v2/home-monitor.new /opt/home-monitor-v2/home-monitor
install -m 0644 deploy/compose.yaml /opt/home-monitor-v2/compose.yaml
install -m 0644 deploy/compose.files.example.yaml /opt/home-monitor-v2/compose.files.example.yaml
install -m 0644 deploy/config.example.json /opt/home-monitor-v2/config.example.json
if [[ ! -e "$existing_config" ]]; then
  umask 027
  printf 'HOME_MONITOR_HOST_DATA=%s\nHOME_MONITOR_DATA_GID=%s\nHOME_MONITOR_PORT=%s\nHOME_MONITOR_UID=65534\nHOME_MONITOR_GID=65534\n' "$data_dir" "$(getent group home-monitor | cut -d: -f3)" "$port" > "$existing_config"
fi
ui_state=$(sed -n 's/^HOME_MONITOR_UI_STATE=//p' "$existing_config")
ui_state=${ui_state:-/var/lib/home-monitor-ui}
web_uid=$(sed -n 's/^HOME_MONITOR_UID=//p' "$existing_config")
web_gid=$(sed -n 's/^HOME_MONITOR_GID=//p' "$existing_config")
install -d -o "${web_uid:-65534}" -g "${web_gid:-65534}" -m 0750 "$ui_state"
sed "s|@DATA_DIR@|$data_dir|g" deploy/home-monitor-agent.service.in > /etc/systemd/system/home-monitor-agent.service
chmod 0644 /etc/systemd/system/home-monitor-agent.service
systemctl daemon-reload
systemctl enable home-monitor-agent.service
systemctl restart home-monitor-agent.service
for optional in home-monitor-control.service home-monitor-terminal.service; do
  if systemctl is-enabled "$optional" >/dev/null 2>&1; then systemctl restart "$optional"; fi
done
cd /opt/home-monitor-v2
compose=(docker compose --project-name home-monitor-v2 -f compose.yaml)
if [[ -f compose.files.yaml ]]; then compose+=(-f compose.files.yaml); fi
if [[ -f compose.management.yaml ]]; then compose+=(-f compose.management.yaml); fi
"${compose[@]}" up -d --force-recreate
printf 'Home Monitor: http://127.0.0.1:%s/\n' "$port"
if [[ -f /etc/home-monitor/file-token ]]; then echo 'Owner key: sudo cat /etc/home-monitor/file-token'; fi
