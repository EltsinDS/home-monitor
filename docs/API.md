# Home Monitor API v1

All paths are relative to the configured private HTTP origin. The application returns JSON with `Cache-Control: no-store`; no third-party browser services are required. The server reports its software/API version in the public discovery endpoint.

| Method | Path | Access / purpose |
| --- | --- | --- |
| GET | `/api/info` | Public, software version, API discovery and whether keys are required |
| GET | `/api/config/schema` | Public JSON Schema for administrator-owned config |
| GET | `/llms.txt` | Public project and agent discovery |
| GET | `/api/auth/session` | Current session, required flag, authenticated, role, file access |
| POST | `/api/auth/login` | JSON `{ "token": "...", "remember": true }`, `X-Home-Monitor-Request: 1`; sets HTTP-only session cookie |
| POST | `/api/auth/logout` | Clear browser session; requires `X-Home-Monitor-Request: 1` |
| GET | `/api/health` | Monitoring access; collector freshness and states, HTTP 503 if stale/unavailable |
| GET | `/api/snapshot` | Monitoring access; current hardware, services, Bluetooth and custom metrics |
| GET | `/api/history?minutes=15` | Monitoring access; time window 15, 60, 360 or 1440 minutes |
| GET | `/api/files/roots` | Owner or files_readonly |
| GET | `/api/files/list?root=projects&path=` | Owner or files_readonly; relative slash-separated path |
| GET | `/api/files/download?root=projects&path=file.txt` | Owner or files_readonly; streaming attachment |
| POST | `/api/files/operation` | Owner, writable root; JSON `{root,path,operation,name,new_name?}`; mkdir/rename/delete |
| PUT | `/api/files/upload?root=projects&path=&name=file.txt` | Owner, writable root; raw body <=32 MiB, no overwrite |

## Authorization

Use `Authorization: Bearer <access-key>` for an agent, CLI, or other non-browser client. Never pass keys as URL parameters. If access is required, the snapshot, history, and health endpoints reject unauthenticated callers with HTTP 401. A valid viewer key grants monitoring only; a files_readonly key additionally permits listing and downloading the configured roots; an owner may also mutate writable roots. File endpoints are disabled when no roots are configured. Cookie-authenticated writes require the custom request header `X-Home-Monitor-Request: 1`. An administrator revokes a key and its signed sessions by removing its entry or rotating the secret and restarting the web service. Logging out clears the local browser cookie.

## Snapshot shape

- `timestamp`: Unix seconds of last collection; `sampling_seconds` and `history_days` describe the configured schedule.
- `collectors`: keyed map of feature status objects. `state` is `ok`, `partial`, `unavailable` or `disabled`. Unavailable individual measurements are JSON `null`. The service continues collecting other metrics even if optional programs or hardware are missing.
- `cpu`, `memory`, `gpus`, `disks`, `fans`, `fan_controls`, `network`, `tailscale`, `containers`, `bluetooth`, `custom_metrics`: current values discovered at runtime. Optional disabled or missing services may be `null`; collections may be empty.
- Capacity uses bytes, disk throughput bytes/s, network throughput bits/s, temperatures °C, fan speed RPM and usage percent. Bluetooth battery uses percentage, if exposed by BlueZ.
- `custom_metrics` entries have `id`, `label`, `unit`, `value`, `chart_max`, `state`. History uses `custom.<id>` as the series key.

History is `{start, end, step, series}`. Each series maps a stable metric ID to arrays of `[timestamp, value]`. Unavailable observations are absent; graphs show gaps. Common keys include `cpu.usage`, `cpu.temperature`, `memory.usage`, `gpu.<id>.temperature`, `disk.<device>.read`, `net.<interface>.rx`, `fan.<id>.rpm`, and `custom.<id>`.

## Configuration

`/etc/home-monitor/config.json` (or `HOME_MONITOR_CONFIG`) is administrator-owned and checked at service startup. Use `home-monitor check-config` to validate it. See [config.schema.json](config.schema.json). Built-in collectors may be independently disabled. To extend metrics without code changes, add a numeric virtual file or hwmon selector:

```json
{
  "custom_metrics": [
    {"id":"swappiness","label":"VM swappiness","unit":"","path":"/proc/sys/vm/swappiness","chart_max":200},
    {"id":"cpu-sensor","label":"CPU sensor","unit":"°C","hwmon":{"name":"k10temp","attribute":"temp1_input"},"scale":0.001,"chart_max":100}
  ]
}
```

Use either `path` or `hwmon` for each metric. A hwmon source optionally accepts `device` as the suffix of the canonical kernel device path to distinguish multiple sensors with the same driver. No arbitrary commands are accepted. Missing, unreadable and nonnumeric values report unavailable. The configuration is loaded on restart and is never editable via the public HTTP API.

Fan entries represent tachometer channels confirmed by a positive RPM observation or explicit inclusion. The agent persists the observed fan IDs in its data directory so a previously rotating fan still appears at 0 RPM if it stops. By default unobserved zero-RPM headers are hidden. `fan_visibility.show_unobserved` exposes unconfirmed headers for diagnostics, while `include`/`exclude` lists allow administrator overrides using the API fan IDs. `fan_controls` contains PWM-only outputs with no tachometer and is separate from the detected fan list. PWM is a control duty cycle, not an actual speed.
