# Home Monitor

Lightweight open-source Linux server monitoring and management dashboard for home labs, NAS machines and development servers. A Rust backend serves a responsive Svelte and TypeScript interface. Monitor CPU, RAM, GPU, disk health, fan RPM, motherboard sensors, network interfaces, Tailscale, Docker, systemd and Bluetooth. Optional owner-only management includes Wi-Fi, Bluetooth, existing containers, permitted services, [optional delayed reboot](docs/OPERATIONS.md#optional-host-reboot), file browsing, an interactive browser terminal, scheduled backups and threshold alerts. No external monitoring database or cloud account is required.

Available in English, Russian, Spanish, Simplified Chinese, French, German, Brazilian Portuguese and Japanese.

## Documentation

See the [documentation index](docs/README.md) for architecture, operations, API, configuration and hosting integration. Contributors and agents can start with [AGENTS.md](AGENTS.md) and [llms.txt](llms.txt).

## Install on vanilla Linux

**Native installation (recommended for a fresh server).** Supports Linux amd64 and arm64 with systemd. The release includes a statically linked binary, so Docker, a compiler and a Rust installation are unnecessary. Download and run the release installer, which verifies the binary SHA-256 checksum before installing its two systemd services:

```sh
curl -fL https://github.com/EltsinDS/home-monitor/releases/latest/download/home-monitor-install.sh -o home-monitor-install.sh
curl -fL https://github.com/EltsinDS/home-monitor/releases/latest/download/home-monitor-install.sh.sha256 -o home-monitor-install.sh.sha256
sha256sum -c home-monitor-install.sh.sha256
sudo bash home-monitor-install.sh
```

Choose a dedicated data disk or port with `sudo env HOME_MONITOR_HOST_DATA=/srv/home-monitor-data HOME_MONITOR_PORT=19888 bash home-monitor-install.sh` on the first install. For an update, download the new version's installer and run it again; it preserves existing configuration and data path. See [releases](https://github.com/EltsinDS/home-monitor/releases) for individual binaries and checksums. The binary also supports standalone `agent`, `web`, `check-config` and `--version` commands.

Open `http://127.0.0.1:19888/` on the host. A fresh install creates an owner key. Read it locally using `sudo cat /etc/home-monitor/file-token`, enter it once, and select **Remember this browser**. The private file stays on the server. A browser can retain the signed session cookie for 30 days by default.

For remote access, use an authenticated SSH tunnel or trusted private network such as Tailscale:

```sh
ssh -L 19888:127.0.0.1:19888 user@server
# Optional, on the host with Tailscale already installed:
sudo tailscale serve --bg --tcp=19888 tcp://127.0.0.1:19888
```

On HTTPS installations with `access.secure_cookie: true`, owners can create a three-minute, single-use sign-in link in Settings. It grants owner access and should be shared privately. See [Operations](docs/OPERATIONS.md) for details.

The web service binds to loopback by default. Keep access private; a conventional HTTPS reverse proxy can be used with `secure_cookie: true` and a trusted access policy. When accessing a private WireGuard/Tailscale HTTP address, use `secure_cookie: false` (default) so browsers can store the HTTP-only session. Never expose the dashboard directly to the internet over plain HTTP.

Install optional host tools for enhanced metrics: `util-linux` (`lsblk`), `iproute2`, `smartmontools`, `pciutils`, `bluez` and `busctl` (systemd), Docker and Tailscale. For Ubuntu/Debian, for example:

```sh
sudo apt install util-linux iproute2 smartmontools pciutils bluez
```

All optional measurements degrade gracefully. Missing tools, services, hardware or permissions are reported as unavailable; available metrics keep updating. Bluetooth monitoring reads existing BlueZ adapters and known devices, including paired/connected state and battery when exposed. Active control is opt-in through the separate management broker.

## Docker-based installation

Use this method if you prefer the isolated web container. Requirements: Linux systemd, Docker Engine 28+, Compose, `lsblk`; native agent extracted from the Debian 12-based image requires glibc 2.36+.

```sh
git clone https://github.com/EltsinDS/home-monitor.git
cd home-monitor
sudo ./deploy/install.sh
```

The Rust collector runs as a root-owned systemd service without an HTTP listener. The separate web container runs as non-root, drops capabilities and has a read-only root filesystem, a dedicated preferences directory and administrator-selected mounts. Its sole network listener is published on host loopback. `sudo ./deploy/update.sh` from a reviewed checkout rebuilds and restarts the installation. `CARGO_NET_OFFLINE=true` is available for fully cached Rust builds.

Existing 0.2 Docker installations with legacy environment-based file roots remain compatible. To enable the new full-dashboard authorization, create `/etc/home-monitor/config.json` using the example and existing owner key, then migrate the file roots into `files`. The old `HOME_MONITOR_FILES` and `HOME_MONITOR_FILE_TOKEN` are fallback settings only when no config file exists.

## Flexible configuration

`/etc/home-monitor/config.json` is the versioned administrator-owned config. See [example](deploy/config.example.json), [JSON Schema](docs/config.schema.json) and [API documentation](docs/API.md). Change collector toggles independently, sample interval (2–60 seconds), history retention (2–30 days), roles, file roots and custom numeric metrics. Add `path` for a numeric `/proc` or `/sys` file, or `hwmon` for a driver/attribute selector that survives changing hwmon indices. Missing measurements stay null, and every collector reports one of `ok`, `partial`, `unavailable`, `disabled`.

```json
{
  "$schema": "https://raw.githubusercontent.com/EltsinDS/home-monitor/main/docs/config.schema.json",
  "version": 1,
  "sampling_seconds": 5,
  "history_days": 2,
  "collectors": {"docker": true, "tailscale": true, "bluetooth": true},
  "custom_metrics": [
    {"id":"swappiness","label":"VM swappiness","unit":"","path":"/proc/sys/vm/swappiness","chart_max":200},
    {"id":"cpu-sensor","label":"CPU sensor","unit":"°C","hwmon":{"name":"k10temp","attribute":"temp1_input"},"scale":0.001,"chart_max":100}
  ],
  "access": {
    "required": true,
    "session_days": 30,
    "secure_cookie": false,
    "keys": [{"id":"owner","role":"owner","file":"/etc/home-monitor/file-token"}]
  },
  "files": []
}
```

Config changes take effect after restart. Validate the file with the binary's `check-config` subcommand first. For native installations `sudo /opt/home-monitor-native/home-monitor check-config`, then `sudo systemctl restart home-monitor-agent home-monitor-web`. For Docker installations use `sudo /opt/home-monitor-v2/home-monitor check-config`, restart the agent and recreate the installed Compose web service. `HOME_MONITOR_CONFIG` can point to an alternate file; `HOME_MONITOR_HISTORY_DAYS` is a compatibility override for retention.

### Dashboard preferences and URL

The owner can rename sensors, fans, disks, devices and interfaces in the dashboard. **Settings** controls section order, visibility, default section and the file manager's initial root. Preferences are persisted in the web service's writable state directory. A native install uses `/var/lib/home-monitor-ui`; the Docker container uses `/ui-state` mounted from `/var/lib/home-monitor-ui` by default. Existing configurations without `web.state_dir` use the service's `HOME_MONITOR_UI_STATE` environment setting. Administrator-owned collector, access and mount configuration remains in `config.json`.

`web.base_path` defaults to `/`. Set it to `/server-monitor` to serve the dashboard, assets, API and terminal WebSocket under that prefix. An HTTP reverse proxy must preserve the prefix and support WebSocket upgrades. For Tailscale Serve with HTTPS enabled, for example:

```sh
sudo tailscale serve --bg --https=443 --set-path=/server-monitor http://127.0.0.1:19888/server-monitor
```

Open `https://<server-name>.<tailnet-name>.ts.net/server-monitor/`. Set `access.secure_cookie` to true for an HTTPS-only deployment, restart the web service and sign in again. Tailscale Serve requires the corresponding private-network HTTPS capability. Keep Funnel disabled for this dashboard.

### Owner and guests

Create a separate random key file per person/agent using `openssl rand -hex 32`, owned by `root:home-monitor` with mode 0640, and add an entry in `access.keys`:

- `owner`: monitoring, configured file operations, dashboard preferences and optional host management/terminal.
- `viewer`: monitoring only.
- `files_readonly`: monitoring and reading/downloading the configured roots.

A signed, expiring, host-only `HttpOnly; SameSite=Strict` cookie remembers the browser without exposing the owner key to JavaScript storage. Browser logout clears the local cookie. Remove a key entry or rotate its secret and restart the web service to invalidate the corresponding sessions. API clients use a bearer key directly. Access to the private network and access to the application are separate controls. Do not trust a client-supplied IP address as an identity.

### File manager (opt-in)

By default, file access is disabled. Choose explicit non-root directories and their modes. For Docker, copy and edit `compose.files.example.yaml` to `/opt/home-monitor-v2/compose.files.yaml` to mount the selected directories; set the actual non-root UID/GID in `/opt/home-monitor-v2/.env`; set matching container paths in `files` in config. For native, the web service runs as `home-monitor-web`; grant that account only the permissions it needs and use a systemd service override with `ReadWritePaths` for explicit writable roots (or keep roots read-only). Keep credentials, Docker data, and the host root outside the shared paths.

The file manager starts from a virtual home containing the administrator-configured roots, or the root selected in Settings. An owner can browse, preview small text files, download, upload (32 MiB per file), create folders, rename and delete files/empty directories. Uploads and renames refuse to overwrite existing files. All file endpoints require a permitted role. Path traversal and symlink following are rejected using descriptor-relative Linux file operations. Downloads use attachment headers; preview renders text as text.

### Optional Bluetooth, Wi-Fi and terminal management

Install only the features you need. The default installation monitors hardware and services without starting management brokers. Download the optional setup script from the release (Python 3 and systemd are needed to configure services).

```sh
curl -fL https://github.com/EltsinDS/home-monitor/releases/latest/download/home-monitor-enable-management.sh -o home-monitor-enable-management.sh
curl -fL https://github.com/EltsinDS/home-monitor/releases/latest/download/home-monitor-enable-management.sh.sha256 -o home-monitor-enable-management.sh.sha256
sha256sum -c home-monitor-enable-management.sh.sha256
sudo bash home-monitor-enable-management.sh --terminal --bluetooth
# Optional management of existing containers and explicitly permitted services:
sudo bash home-monitor-enable-management.sh --docker --systemd-unit my-app.service
# For a host managed by wpa_supplicant, inspect the interface first:
ip link
sudo bash home-monitor-enable-management.sh --wifi-interface wlp2s0
```

From a source checkout, use `sudo bash deploy/enable-management.sh` with the same options. The script detects the installed native or Docker deployment, updates its administrator-owned management configuration and starts the requested brokers. To enable Wi-Fi, install `wpasupplicant`, `rfkill`, `iproute2` and `iputils-ping` (Ubuntu/Debian package names). The configured interface must have a working wpa_supplicant control socket. The Bluetooth option requires BlueZ and systemd's `busctl`.

- Bluetooth can power adapters on/off, scan using a single adapter, and request pairing, connect or disconnect for known devices. Devices requiring passkey confirmation may need a local BlueZ pairing agent.
- Wi-Fi can scan, show status, reconnect, switch between existing saved profiles and enable/disable its radio. Changes that would disconnect the active Wi-Fi require a live wired default route verified via a gateway ping. Create new saved profiles using the host's network configuration tools.
- The terminal uses xterm.js with a real Linux PTY. It runs under a dedicated `home-monitor-terminal` account with its own workspace, no administrative groups and `NoNewPrivileges`. Its working directory is normally `/var/lib/home-monitor-terminal/workspace`. Grant selected project permissions with normal filesystem permissions or scoped ACLs. Terminal access is owner-only and limited to two sessions, each up to eight hours. Keep the terminal account out of sudo, Docker, LXD and other administrative groups. The owner can browse the terminal workspace in Files if an administrator explicitly adds it as a file root.
- Docker management supports starting, stopping and restarting existing containers. The dashboard's own containers are protected. The broker does not expose container creation, execution or the Docker socket to the web process.
- The Services tab monitors systemd units. Only units explicitly approved in `management.systemd_units` can be controlled. Essential remote-access and dashboard services are protected.

The web service reaches the approved brokers over group-protected Unix sockets. The control broker uses validated fixed operations and no arbitrary shell commands. The terminal broker runs separately from the root collector and root control broker. To disable a feature, clear its corresponding `management` field in configuration, stop and disable the matching broker when unused, then restart or recreate the web service. Docker socket directory mounts are in `/opt/home-monitor-v2/compose.management.yaml`.

### Alerts and integrations

Open **Alerts** as the owner to enable and customize metric threshold rules. Rules have a comparison direction, threshold, dwell time and hysteresis. Missing readings do not trigger numerical threshold alerts. A collector freshness rule detects when the local agent stops updating while the dashboard is still running. Recent events and active alerts are persisted in the private UI state directory; the recent event list is bounded to 200 entries.

In **Settings → Integrations**, configure Telegram or an HTTPS webhook. For Telegram, create a dedicated bot using BotFather, send `/start` to it, enter the bot token, find your chat, select it, enable notifications, and send a test. Tokens are masked after saving and never returned by the settings API. Webhook formats include generic JSON, Discord, Slack and ntfy. Webhook destinations must resolve to public HTTPS addresses; redirects and private/loopback endpoints are blocked. Only enabled channels receive alerts, and alerts are sent on transitions into and out of the threshold condition. Use the private HTTPS dashboard for entering integration credentials.

### File backups

Optional bounded backups are available after the administrator has configured file roots:

```sh
sudo bash home-monitor-enable-management.sh --backups --backup-root projects
```

Repeat `--backup-root` for each eligible root. If omitted, `--backups` selects writable file roots. By default, backup archives are stored in `/var/lib/home-monitor-backups` on the host. A Docker deployment mounts this directory as `/backups`; set `HOME_MONITOR_BACKUP_DIR` on initial setup to use a dedicated disk. The administrator sets `backups.max_archive_bytes` (default 1 GiB) and `backups.max_total_bytes` (default 5 GiB) in configuration.

The owner may create and download gzip-compressed tar archives, delete an archive with confirmation, select scheduled roots and set an interval and retention count. Scheduling starts when enabled. The worker runs as the non-root web account and backs up regular files and directories only; symlinks, special files and configured build/cache directory names are skipped. The archive is finalized atomically, and retention prunes older archives only after a successful new backup. An archive that would exceed the storage budget fails with an explicit status. These are file-level backups; live databases need application-consistent dumps. For protection against disk or host loss, copy archives to separate encrypted storage.

### Monitoring multiple servers

The versioned API exposes `/metrics` in Prometheus text format under the configured base path. Use a separate `viewer` bearer key per monitored host and scrape over a private HTTPS network. This allows a Prometheus/Grafana installation or a hosting provider's own backend to aggregate metrics from multiple servers. See [hosting integration architecture](docs/HOSTING.md) for a roadmap toward a multi-tenant control plane.

### History and resource maintenance

History is local JSON Lines on the configured disk, capped at 64 MiB per calendar day with automatic file rotation and 2–30 days' retention. The UI displays 15 min, 1 h, 6 h and 24 h. Container logs rotate at 5 MiB × 2. Project files are never automatically deleted. On native installations systemd handles service logs. Use `sudo journalctl -u home-monitor-agent -n 50` to inspect the collector.

Charts show a line for the average or peak and a shaded band between the minimum and maximum. Open **Range statistics** to see the sample-weighted average, minimum, maximum and time of the first peak. Select a peak time or drag across a chart to fetch a finer interval. **Reset zoom** returns to the live range. The expand button opens a full-window view. Close it with Escape or **Close**.

The theme selector next to the language control offers Dark (default), Light, System and dark or light versions of High contrast and Colorblind. Both accessibility modes use solid and dashed lines with matching legend samples for two-series charts. The Colorblind palettes pair blue with orange. Percentages in chart readings and range statistics use up to two decimal places. This affects display only. The browser remembers this setting independently for each device. System follows changes in the operating system’s appearance.

## Development and automation

```sh
npm ci --prefix frontend --ignore-scripts
npm run check --prefix frontend
npm run build --prefix frontend
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

Build the UI with Node.js 26 (the resulting assets are embedded in the Rust binary). The browser fetches metrics from the same origin and loads the terminal module only when needed. For unprivileged Linux development set `HOME_MONITOR_DATA` to a directory you own, then run `cargo run -- agent` and `cargo run -- web` in two shells. The CI validates AMD64/ARM64 builds, tests, lint, dependency vulnerabilities and release binaries. [AGENTS.md](AGENTS.md), [llms.txt](llms.txt), and [API documentation](docs/API.md) describe conventions and stable agent discovery endpoints (`/api/info`, `/api/config/schema`, `/api/health`, `/api/snapshot`, `/api/history`).

## Troubleshooting sensors

Check `sensors` and `/sys/class/hwmon/`. Fan RPM requires kernel driver support for `fan*_input`; some devices expose just `pwm*`. Load compatible kernel modules according to motherboard and kernel documentation. Home Monitor displays confirmed tachometer channels by default and remembers them across restarts, so a stopped fan remains visible. Optional `fan_visibility.include`, `exclude`, and `show_unobserved` settings handle zero-RPM fans and removed headers; PWM-only outputs are exposed separately in the API. The collector does not force unrecognized hardware access, change fan speeds or invent values for absent sensors. DIMM temperature depends on a supported memory sensor. See the [Linux hwmon interface](https://docs.kernel.org/hwmon/sysfs-interface.html).

## License

MIT.
