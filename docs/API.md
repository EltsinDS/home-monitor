# Home Monitor API v1

All paths below are relative to the configured private HTTP origin and its optional `web.base_path`. If the base path is `/server-monitor`, use `/server-monitor/api/info`. Discovery returns origin-relative endpoint paths with that prefix. The application returns JSON with `Cache-Control: no-store`; no third-party browser services are required. The server reports its software/API version in the public discovery endpoint.

| Method | Path | Access / purpose |
| --- | --- | --- |
| GET | `/api/info` | Public, software version, API discovery and whether keys are required |
| GET | `/api/config/schema` | Public JSON Schema for administrator-owned config |
| GET | `/llms.txt` | Public project and agent discovery |
| GET | `/api/auth/session` | Current session, required flag, authenticated, role, file access |
| POST | `/api/auth/login` | JSON `{ "token": "...", "remember": true }`, `X-Home-Monitor-Request: 1`; sets HTTP-only session cookie |
| POST | `/api/auth/link` | Owner; Secure-cookie installations only; returns `{ "code": "...", "expires_in": 180 }`. Cookie requests require the custom header. |
| POST | `/api/auth/redeem` | JSON `{ "code": "..." }` with `X-Home-Monitor-Request: 1`; consumes the code and sets a remembered session cookie |
| POST | `/api/auth/logout` | Clear browser session; requires `X-Home-Monitor-Request: 1` |
| GET | `/api/health` | Monitoring access; collector freshness and states, HTTP 503 if stale/unavailable |
| GET | `/api/snapshot` | Monitoring access; current hardware, services, Bluetooth and custom metrics |
| GET | `/metrics` | Monitoring access; Prometheus text 0.0.4 metrics and collector states |
| GET | `/api/alerts` | Owner; alert settings without secrets, active alerts, recent events, channel status |
| PUT | `/api/alerts` | Owner; replace alert settings with matching revision; optional token/URL field updates |
| POST | `/api/alerts/telegram/chats` | Owner; discover chats from recent Telegram updates |
| POST | `/api/alerts/test` | Owner; send a test notification to enabled channels |
| GET | `/api/backups` | Owner; allowed roots, schedule, archives, storage limits and job status |
| PUT | `/api/backups` | Owner; save schedule and retention preferences |
| POST | `/api/backups/create` | Owner; start one archive job, JSON {root} |
| POST | `/api/backups/delete` | Owner; remove an archive, JSON {root,name} |
| GET | `/api/backups/download?root=projects&name=...` | Owner; streaming gzip archive attachment |
| GET | `/api/history?minutes=15` | Monitoring access; time window 15, 60, 360 or 1440 minutes |
| GET | `/api/files/roots` | Owner or files_readonly |
| GET | `/api/files/list?root=projects&path=` | Owner or files_readonly; relative slash-separated path |
| GET | `/api/files/download?root=projects&path=file.txt` | Owner or files_readonly; streaming attachment |
| POST | `/api/files/operation` | Owner, writable root; JSON `{root,path,operation,name,new_name?}`; mkdir/rename/delete |
| PUT | `/api/files/upload?root=projects&path=&name=file.txt` | Owner, writable root; raw body <=32 MiB, no overwrite |
| GET | `/api/settings` | Monitoring access; preferences, editability and optional management availability |
| PUT | `/api/settings` | Owner; replace preferences with matching revision |
| POST | `/api/manage` | Owner; typed host management request |
| POST | `/api/terminal/ticket` | Owner; one-time 30-second WebSocket ticket |
| GET | `/api/terminal/ws?ticket=...` | Owner; WebSocket upgrade using a fresh ticket |

## Authorization

Use `Authorization: Bearer <access-key>` for an agent, CLI, or other non-browser client. Never pass keys as URL parameters. If access is required, the snapshot, history, and health endpoints reject unauthenticated callers with HTTP 401. A valid viewer key grants monitoring only; a files_readonly key additionally permits listing and downloading the configured roots; an owner may also mutate writable roots. File endpoints are disabled when no roots are configured. Cookie-authenticated writes require the custom request header `X-Home-Monitor-Request: 1`. An administrator revokes a key and its signed sessions by removing its entry or rotating the secret and restarting the web service. Logging out clears the local browser cookie.

## Snapshot shape

- `timestamp`: Unix seconds of last collection; `sampling_seconds` and `history_days` describe the configured schedule.
- `collectors`: keyed map of feature status objects. `state` is `ok`, `partial`, `unavailable` or `disabled`. Unavailable individual measurements are JSON `null`. The service continues collecting other metrics even if optional programs or hardware are missing.
- `cpu`, `memory`, `gpus`, `disks`, `fans`, `fan_controls`, `network`, `tailscale`, `containers`, `docker_networks`, `bluetooth`, `motherboard`, `custom_metrics`: current values discovered at runtime. Optional disabled or missing services may be `null`; collections may be empty. Motherboard metrics use `board.<id>` series keys. Raw channels may be electrically unused or require board-specific interpretation.
- Capacity uses bytes, disk throughput bytes/s, network throughput bits/s, temperatures °C, fan speed RPM and usage percent. Bluetooth battery uses percentage, if exposed by BlueZ.
- `custom_metrics` entries have `id`, `label`, `unit`, `value`, `chart_max`, `state`. History uses `custom.<id>` as the series key.

History is `{start, end, step, series}`. Each series maps a stable metric ID to arrays of `[timestamp, value]`. Unavailable observations are absent; graphs show gaps. Common keys include `cpu.usage`, `cpu.temperature`, `memory.usage`, `gpu.<id>.temperature`, `disk.<device>.read`, `net.<interface>.rx`, `fan.<id>.rpm`, and `custom.<id>`.

The value in each bucket is the arithmetic mean of available samples. Add `detail=true` to get an additional `stats` object keyed by metric ID. Its entries align by index with that metric’s `series` and contain `[minimum, maximum, first_peak_timestamp, sample_count]`. Weight the means by their counts to aggregate across buckets. Missing buckets have no entry in either array. Times are Unix seconds.

For a closer look, replace `minutes` with both `from` and `to` in Unix seconds, inclusive. The interval must have positive duration, span at most 24 hours and end by server time. The server clips the start to the rolling 24-hour boundary and returns HTTP 400 for empty or invalid intervals. The response includes the effective bounds and bucket size. The minimum bucket size is the greater of five seconds and the configured sampling interval.

## Dashboard preferences

`GET /api/settings` returns `preferences` (revision, default_section, sections, file_start_root and aliases), `editable`, `management`, and `base_path`. Use the latest preferences with `PUT /api/settings`; the server increments the revision and returns the saved document. HTTP 409 means another client has saved a newer revision. Section IDs are overview, hardware, network, devices, containers, services, files, terminal, alerts, backups and settings. Existing saved layouts are migrated once to include the new sections. The Settings section and at least one monitoring section must remain enabled. The owner may select a configured file root or null (virtual home). Aliases map stable metric UI keys such as `fan:<id>`, `disk:<id>`, `gpu:<id>` to display labels. Server-side preferences are shared with authorized clients and stored separately from administrator configuration.

## Host management

An owner can check `management.reboot` in settings. When explicitly enabled, POST `/api/manage` with `{"action":"reboot_status"}`, `{"action":"reboot","key":"<current owner key>"}` or `{"action":"reboot_cancel"}`. Use HTTPS, the normal authenticated session and the request header required for cookie actions. The key is required again for scheduling and checked by both web and control. Never include it in a URL. No custom command, delay or target is accepted. A successful response contains `data.status` (idle, waiting, submitted or failed) and `data.seconds` remaining. HTTP 403 covers disabled web access, insufficient rights or an invalid confirmation key. HTTP 409 can indicate a busy broker, duplicate schedule or expired cancellation. If a response is lost, check status before taking another action. Never retry a reboot automatically.

The optional `POST /api/manage` accepts typed JSON actions. All require an owner key or owner cookie with the request header. Examples:

```json
{"action":"wifi_status"}
```
```json
{"action":"wifi_connect","network_id":0}
```
```json
{"action":"bluetooth_power","adapter":"hci0","enabled":true}
```

Docker actions use `{"action":"docker","id":"<container-id>","operation":"start"}` and systemd actions use `{"action":"systemd","unit":"my-app.service","operation":"restart"}`. Operations are start, stop and restart. Docker targets must be existing containers and the dashboard is protected. Systemd targets must appear in the administrator allowlist and remote-access services are protected. Available Wi-Fi actions: wifi_status, wifi_scan, wifi_radio (enabled), wifi_connect (network_id), wifi_disconnect, wifi_reconnect. Bluetooth actions: bluetooth_power (adapter, enabled), bluetooth_scan (adapter), bluetooth_pair, bluetooth_connect, bluetooth_disconnect (adapter and address in MAC format). Replies are `{ok, code, data}`. Unavailable or disabled features return explicit errors, and disruptive Wi-Fi actions return `wired_fallback_required` without a verified wired default route.

For the owner terminal, POST an empty JSON object to `/api/terminal/ticket`, then connect to `/api/terminal/ws?ticket=<ticket>` with the owner cookie (or bearer key for non-browser clients). The ticket is single-use, valid for 30 seconds. Access keys must never appear in a URL. Binary WebSocket messages carry UTF-8/terminal bytes in both directions. Text messages from the client carry a JSON array `[columns, rows]`; server text messages report broker errors. Up to two simultaneous sessions, with bounded frames and eight-hour session lifetimes.

## Alerts, integrations and backups

Alert settings are a revisioned owner-only document: enabled, rules (id, metric, enabled, below, threshold, duration_seconds, hysteresis), telegram (enabled, chat_id, message_thread_id, token) and webhook (enabled, format, url). GET returns token_configured and url_configured flags, never the secret values. On PUT, omit token or url to retain it, or send an empty string to remove it. The rule metric can use an exact key or one asterisk. A threshold transition generates one event, and a recovery waits for the hysteresis boundary. The collector.stale synthetic metric is 1 when the snapshot is stale. Use GET /api/alerts with an owner key to inspect active events and delivery state.

Backups require an administrator-configured directory, eligible file roots and quotas. Preferences contain revision, enabled, interval_hours (6, 12, 24, 48, 168), retain (1–30) and roots. The archive job returns HTTP 202; poll GET /api/backups for running, last_result and archives. Archives are gzip tar containing regular files and directories only. The dedicated directory must be outside all configured file roots.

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

## One-time sign-in links

An owner can issue a link through `POST /api/auth/link` using the bearer key or a signed owner cookie. Build the link from the known canonical HTTPS application URL (including trailing slash and base path) and append `#login=<code>`. Never derive the origin from an untrusted request header. The browser clears the fragment before posting the code to `/api/auth/redeem`. The in-memory hashed code expires after 180 seconds and is atomically consumed on redemption. Pending links are bounded to 32 per web process. Restart invalidates them. Treat each link as a temporary owner credential and deliver it privately.

### Telegram topics and JSON notifications

Automatic Telegram retries use the original active alert and current reading. They do not add a new event to the history or resend a webhook. The owner sees the latest attempt in `last_delivery`. A successful settings update cancels queued attempts. See [missed Telegram alerts](OPERATIONS.md#missed-telegram-alerts) for timing and delivery limits.

Set `telegram.message_thread_id` to a positive 32-bit integer to target a topic in a forum supergroup or a bot's private chat with topics enabled. Choose a chat first. Changing chats in the UI clears the previous topic. For API clients, explicit null resets the topic, omission preserves the topic within the same chat and resets it on chat change. Send a test after saving. Delivery uses the saved destination for tests, alerts and recoveries. A failed request is never retried in a different chat or in General. If a separate worker consumes bot updates, enter IDs manually instead of polling for chat discovery.

Generic JSON webhooks carry `schema_version` (1), `source` (home-monitor), `hostname`, `test`, `message` and `events`. Each event has timestamp (Unix seconds), rule, metric, value, threshold and active (true on firing, false on recovery). A test may have no events. Route by trusted integration configuration. Never use payload text as a command, recipient or credential. Receivers should tolerate new fields. No inbound commands are enabled by this feature.

### Optional replication results

The owner-only backup response includes a `replication` array. The default is empty. Each record contains `provider` and `state` (verified, pending, failed, stale, unavailable). Valid reports include Unix seconds `checked`, nullable `success`, and integer counts `verified` and `pending` for current local archives. Missing or invalid reports omit times and counts. See [replication reports](OPERATIONS.md#replication-reports) for the worker contract.
