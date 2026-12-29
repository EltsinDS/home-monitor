# Operations

## Install and update

Follow the [installation instructions](../README.md) for a native Linux or Docker deployment. Verify release checksums before installing. The administrator owns `/etc/home-monitor/config.json` and access-key files. Validate changes with `home-monitor check-config` and restart the affected services. During updates, preserve the configuration, data, UI state and backup directories. Keep a recoverable copy of the previous executable or container image.

## Access

Use an SSH tunnel or private HTTPS proxy. Enable `access.secure_cookie` when the browser accesses HTTPS. A fresh installation generates an owner key. Additional viewer and read-only file roles can be configured explicitly. The **Remember this browser** option persists a signed cookie for the configured session duration. Changing the key and restarting invalidates sessions signed by that key.

With Secure cookies enabled, an authenticated owner can create a one-time sign-in link in Settings. It expires in three minutes, can be redeemed once and grants the same owner access as the issuing key. Share it through a private channel. The browser removes the fragment before exchanging the code for an HttpOnly cookie. Restarting the web process invalidates outstanding links. Use the HTTPS URL rather than an HTTP alias. Agents can issue links via the [API](API.md).

## Integrations

Open Settings → Integrations. For Telegram, create a dedicated bot using BotFather, send it `/start`, enter its token and discover recent chats. Select your chat explicitly and send a test notification. Enable alerts and configure the desired rules in Alerts. For other destinations use a supported HTTPS webhook format. Integration credentials are stored in the dedicated UI state directory; read endpoints omit saved secrets.

### Telegram message details

Set `HOME_MONITOR_TELEGRAM_LANGUAGE=ru` on the web process for Russian notifications. English is the default. Telegram uses separate alert and recovery indicators, metric labels and units. Human-readable cards in Telegram, Slack, Discord and ntfy share a source and host header, status icon, metric, value, threshold where applicable, and observation time in UTC by default. Tests carry a bell icon. Slack, Discord and ntfy use English and omit unit names. The JSON webhook keeps its v1 contract and original message. A shortened card reports the number of omitted events from the batch.

For trusted chats only, set `HOME_MONITOR_TELEGRAM_UNITS=true` to include up to three validated systemd service names when the failed service count triggers an alert. Names can reveal workload identifiers. The initial names stay in private active state across restarts and appear on retries and recovery as historical context. Logs, command lines and descriptions are omitted. An existing incident without names still reports the count. Recovery tracks the configured aggregate threshold. With the default rule, a change from two failures to one does not clear the alert.

For Telegram cards, set `HOME_MONITOR_TELEGRAM_TIME=MSK` for Moscow time or use a signed fixed offset such as `+05:30`. The web process applies the offset to alerts, recoveries, retries and tests. Invalid values fall back to UTC. Fixed offsets do not track daylight saving. Other channels and API timestamps stay unchanged.

With Telegram unit names enabled, `HOME_MONITOR_TELEGRAM_UNIT_LABELS` can explain the purpose of each service. Use semicolon-separated pairs such as `poll.service=Check pull requests;copy.service=Copy archives`. These are operator-provided labels, never inferred causes. Use only text safe for the destination chat. Apply changes by recreating the web container.

An upper threshold on `services.failed` requires 30 seconds of recovery across fresh samples. This filters short transitions when a failed oneshot service retries. A known affected unit still activating postpones recovery. A missing metric, stale snapshot, renewed failure or web restart resets the confirmation window. Other metrics keep their existing recovery behavior.

### Missed Telegram alerts

When the bot cannot connect, receives a server error or hits a rate limit, the monitor schedules up to three further attempts for active alerts. Delays start at 10, 30 and 90 seconds after each failure. A [Telegram retry delay](https://core.telegram.org/bots/api#responseparameters) can extend the wait. New events take priority on the ten-second evaluation loop.

The monitor rechecks current readings before each attempt. A recovered condition, a saved alert settings change or ten minutes since activation cancels outstanding retries. Missing readings defer an attempt until the signal returns or the entry expires. Retries only target Telegram in the original chat and topic. Test messages, recovery messages and webhook requests are single attempts. A rejected token or destination needs operator action.

The private alerts file stores up to 256 retry entries alongside existing state. Each entry refers to an active metric and carries timing and attempt data. The queue survives a normal restart. Selected retries leave the queue before the request to limit duplicates after a crash. A crash during delivery may lose a message. An upstream failure after accepting a message can also cause a duplicate. Check active alerts in the dashboard when delivery is uncertain.

## Data and maintenance

The host agent maintains bounded local history according to the configured collection and retention limits. UI state contains preferences and integration settings. Scheduled backup archives have explicit root eligibility, per-archive and total size limits and retention settings. Review disk usage and archive status periodically. Keep independent copies of important data. For Docker deployments, preserve bounded container log rotation.

## Troubleshooting

- Check `/api/health` using an authorized key. A stale snapshot means the agent is unavailable or cannot update the data directory.
- Review the agent and web service logs (systemd journal or Docker logs). Check collector status for missing hardware, drivers, optional commands or permissions.
- If browser login fails, open the configured canonical URL and ensure the cookie security setting matches the HTTPS deployment. A used or expired one-time link requires a new link.
- For Telegram chat discovery, send a new `/start` or message to the configured bot and retry. If a chat cannot be selected, inspect the integration status and token configuration.
- If an optional management action is unavailable, verify the corresponding broker, socket permissions and administrator allowlist.

Use the [API reference](API.md) for automated checks and [Security](../SECURITY.md) for deployment boundaries.

## Optional host reboot

The control broker and web process must both have `HOME_MONITOR_REBOOT=true`. Leave it unset to disable this feature. Require a private HTTPS endpoint, `access.required=true`, `access.secure_cookie=true`, a root-controlled socket directory and an owner key. Set the variable on the control service via a systemd override under `[Service]` and on web via its service environment or Compose .env. Reload systemd, restart control and recreate web after verifying both versions. The collector and terminal need no additional rights. Rotate keys in web and control together. Never log request bodies.

Open **Services → Reboot server** in a secure browser context. Verify the hostname and save work. Confirm with the same owner key used to sign in. The broker starts a 60-second countdown. Any authenticated owner can return to Services and cancel it before expiry. Closing the page does not cancel it. A control restart discards pending intent. Loss of connectivity can prevent cancellation. A submitted request cannot be recalled here. The broker asks systemd for a normal reboot once, without force or retries. Inspect the control journal and host uptime after reconnecting. This feature offers no shutdown or remote power-on.

For automatic startup, verify that the host's systemd units are enabled. Docker users should also verify Docker startup and the web container restart policy. Compose defaults to `unless-stopped`. A manually stopped container may need to be started explicitly.

Cloud replication is separate from Home Monitor's local archive feature. Keep provider credentials outside the web container and the selected file roots. Verify each remote object and rehearse a restore independently of local retention.

## Replication reports

Local backup creation and off-host replication are independent. An optional external worker can report the last check for each destination. The dashboard displays results to the owner in Backups. Home Monitor never receives provider credentials and cannot delete or upload cloud objects. This interface does not provision a storage account or supply a transfer driver.

Set `HOME_MONITOR_BACKUP_REPORTS` on web to a comma-separated selection of `yandex,google-drive,s3,sftp,webdav,dropbox`. These IDs label reports only. Each enabled provider needs an independent worker. Mount a dedicated directory containing only reports at `/run/home-monitor-cloud` read-only. Example Compose override for a worker writing yandex.json on the host.

```yaml
services:
  web:
    environment:
      HOME_MONITOR_BACKUP_REPORTS: yandex
    volumes:
      - /var/lib/backup-reports:/run/home-monitor-cloud:ro
```

Write one JSON file per provider by atomic rename on the same filesystem. The filename is its provider ID followed by .json. The worker must compare remote size and checksum with a trusted local record of the uploaded bytes before marking an archive verified. Use Unix seconds for the check finish time and last fully successful run. Retain the previous successful time on partial failure. Report only confirmed IDs from the latest run. Each ID is lowercase SHA-256 hex of the UTF-8 bytes of the local root ID, a slash, and the original local archive filename, without a newline. This identifies an archive for matching and does not verify its contents. No filenames, tokens, buckets, account IDs or free-form messages belong in the report.

```json
{"version":1,"checked":1700000000,"success":null,"failed":true,"verified":[]}
```

Reports have a 128 KiB and 1024-ID limit. Unknown fields, invalid timestamps, symlinks or missing files produce an unavailable status. A report older than two hours is stale. An archive created after the last run appears unconfirmed until the next successful check. Independent restore testing is still necessary.
