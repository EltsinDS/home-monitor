# Home Monitor

A small, self-hosted dashboard for Linux servers, personal labs and development machines. A Rust host collector reads Linux metrics, and a separate Rust web service renders a responsive dashboard with English and Russian interfaces. JavaScript and CSS are bundled locally. No external monitoring database, cloud account or metrics platform is required.

## Features

- CPU usage, temperature, load average and uptime, RAM and swap, compatible DIMM temperature sensors.
- GPUs discovered through DRM/sysfs; NVIDIA usage and temperatures through `nvidia-smi` when installed. Unsupported measurements display as unavailable.
- Physical storage, filesystem capacity, read/write throughput, disk activity, temperature and SMART health where available.
- Fan tachometer RPM and PWM duty cycle through the kernel hwmon interface. Sensors are read-only.
- Network traffic, interface addresses, default route and optional Tailscale peers/exit-node status.
- Optional Docker container status and resource usage.
- Local history graphs for 15 minutes, 1 hour, 6 hours and 24 hours. History is rotated automatically, with two calendar days retained by default and a 64 MiB daily file limit.
- Optional token-protected file manager with explicitly configured roots: browse, preview small text files, download, upload (32 MiB per file), create folders, rename and delete files/empty directories. Uploads and renames refuse to overwrite existing files.

## Install on Linux

Requirements: systemd, Linux with glibc 2.36 or newer (for example Debian 12+ or Ubuntu 24.04+), Docker Engine 28+ with Compose, and `lsblk` from util-linux. The source supports Linux amd64 and arm64; available measurements depend on kernel drivers and hardware. Install `smartmontools`, `pciutils`, `iproute2` and optionally Docker/Tailscale's CLI on the host for their respective integrations. The dashboard can run without those optional integrations.

```sh
git clone https://github.com/EltsinDS/home-monitor.git
cd home-monitor
sudo ./deploy/install.sh
```

Open `http://127.0.0.1:19888/` on the host. For access from your workstation, use an SSH tunnel or an authenticated private network such as Tailscale.

```sh
ssh -L 19888:127.0.0.1:19888 user@server
```

Optional Tailscale forwarding on a server with Tailscale installed:

```sh
sudo tailscale serve --bg --tcp=19888 tcp://127.0.0.1:19888
```

The installer builds the image locally and installs its collector binary as a systemd service. The default data location is `/var/lib/home-monitor`; use a dedicated directory on a larger disk if desired.

```sh
sudo env HOME_MONITOR_HOST_DATA=/srv/home-monitor-data HOME_MONITOR_PORT=19888 ./deploy/install.sh
```

The host agent writes the snapshot and rolling JSON Lines history to that directory. The web service has a read-only mount of the metrics directory. The web port is published on loopback. Keep the port private: monitoring exposes host and device metadata, and the optional file manager accesses configured files. Do not expose it directly to the internet. Prefer a trusted VPN or an authenticated HTTPS reverse proxy with an access policy.

### File manager (opt-in)

By default, the file manager is disabled. Choose directories under a non-root account. Copy the example compose override to the installed directory, edit it and set the service UID/GID in `/opt/home-monitor-v2/.env` to the actual non-root directory owner. Every root has an ID, label, container path and writable flag. The bind mount itself must match the intended mode (`:ro` or `:rw`). The web container should never receive the host root filesystem, privileged sockets, SSH private keys or sensitive service/application data.

```sh
sudo cp /opt/home-monitor-v2/compose.files.example.yaml /opt/home-monitor-v2/compose.files.yaml
sudoedit /opt/home-monitor-v2/compose.files.yaml
sudoedit /opt/home-monitor-v2/.env
sudo sh -c 'umask 027; openssl rand -hex 32 > /etc/home-monitor/file-token'
sudo chown root:home-monitor /etc/home-monitor/file-token
sudo chmod 640 /etc/home-monitor/file-token
cd /opt/home-monitor-v2
sudo docker compose --project-name home-monitor-v2 -f compose.yaml -f compose.files.yaml up -d --force-recreate
```

Read the token from the server with `sudo cat /etc/home-monitor/file-token` and enter it in the Files tab over a trusted connection. It is stored for the browser session. Keep it private; rotate by replacing the token file and recreating the web container. All file endpoints require the token. Path traversal and symlink following are rejected using descriptor-relative Linux file operations. Deletion is explicit and limited to files, symlinks and empty directories; non-empty folders require deleting their contents individually. Downloads use attachment headers; preview renders text as text. No privileged host API is exposed by the file manager.

### Updates and maintenance

Review changes before deployment, then pull and rebuild from the source checkout:

```sh
git pull --ff-only
sudo ./deploy/update.sh
```

Installed `.env` and `compose.files.yaml` are kept. The BuildKit cache speeds up repeated compilation; if dependencies are already cached, set `CARGO_NET_OFFLINE=true` for a completely offline Cargo build. The host collector restarts automatically and the dashboard container uses Docker's restart policy.

To adjust history retention, use `sudo systemctl edit home-monitor-agent.service` and add a `[Service]` section with `Environment=HOME_MONITOR_HISTORY_DAYS=7` (2–30 days), then restart the agent. The API displays at most the last 24 hours. Each day's history file is capped at 64 MiB; container logs rotate at 5 MiB × 2. The metrics directory is independent of project folders.

```sh
sudo systemctl status home-monitor-agent.service
sudo journalctl -u home-monitor-agent.service -n 50
sudo docker compose --project-name home-monitor-v2 -f /opt/home-monitor-v2/compose.yaml ps
```

To stop the installation, stop and disable `home-monitor-agent.service` and run the installed Compose project with `down`. Disable any Tailscale Serve route created for this service. The stored metrics and user files can be retained. No project directory is automatically deleted.

## Development

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets
```

The same binary has `agent` and `web` subcommands. For local, unprivileged Linux development, set `HOME_MONITOR_DATA` to a directory you own, then run `cargo run -- agent` and `cargo run -- web` in two shells. SMART, Docker and some sensors may be unavailable without host permissions. The production web service runs as a non-root user and has no access to the Docker or Tailscale control socket. The production agent is a root-owned systemd service with a fixed set of collection commands and no HTTP listener.

The UI accesses `/api/snapshot`, `/api/history?minutes=15` and the optional `/api/files/…` routes. Data is discovered dynamically; machine names, devices, mountpoints and network addresses are not encoded in the source.

## Troubleshooting sensors

Check `sensors` and `/sys/class/hwmon/`. Fan RPM requires a kernel driver that exposes `fan*_input`; some devices expose just `pwm*`. Load compatible kernel modules according to your motherboard and kernel documentation. The collector does not force unrecognized hardware access, change fan speeds or invent values for absent sensors. DIMM temperature depends on the presence and support of an actual memory temperature sensor. See the [Linux hwmon interface](https://docs.kernel.org/hwmon/sysfs-interface.html).

## License

MIT.
