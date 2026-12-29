# Architecture

Home Monitor runs on a single Linux host. The Rust executable contains the host collector, HTTP server and two optional management brokers. The Svelte/TypeScript browser application is compiled into the executable. Native and container installations share the same application and HTTP API.

## Components

| Component | Source | Responsibility |
| --- | --- | --- |
| Agent | `src/agent.rs`, `src/history.rs` | Discover Linux hardware and services, collect snapshots, maintain bounded local history |
| Web | `src/web.rs`, `src/auth.rs` | Serve embedded UI, public discovery, authenticated monitoring and sessions |
| Configuration | `src/config.rs`, `docs/config.schema.json` | Validate administrator-owned installation settings |
| Preferences | `src/settings.rs`, `src/state_file.rs` | Persist aliases, layout and other user preferences with revision checks |
| Files | `src/files.rs` | Restricted file operations under configured roots |
| Management | `src/management.rs`, `src/ipc.rs` | Typed owner-authorized operations via a separate, optional host broker |
| Terminal | `src/terminal.rs` | Owner-authorized interactive shell via an isolated unprivileged broker |
| Alerts | `src/alerts.rs` | Evaluate threshold rules, deliver bounded Telegram and webhook notifications |
| Backups | `src/backups.rs` | Archive eligible roots, enforce quotas and retention |
| Frontend | `frontend/src/` | Svelte components, typed API client, translations and responsive UI |

The collector writes snapshots and history to the data directory. The web server reads that directory and needs write access only to its dedicated state directory, explicitly writable roots and optional backup directory. Management and terminal operations travel over group-restricted Unix sockets. The web server has no root capabilities or Docker socket. See [Security](../SECURITY.md) for the trust model.

## Extending the application

- Use stable metric IDs and explicit units. Missing sensors or services produce `null` values and standardized collector states (`ok`, `partial`, `unavailable`, `disabled`).
- Prefer administrator-configured numeric Linux files or hwmon selectors for simple custom measurements. New collectors belong in the host agent and should use bounded timeouts and output limits.
- Keep browser preferences separate from administrator configuration. Respect role checks and revisions on state-changing endpoints.
- Add UI strings to every supported locale and use existing shared components and styles.
- Update the API and configuration schema when changing their contracts. See [AGENTS.md](../AGENTS.md) for build and CI commands.

The project currently manages one host per installation. Hosting providers can consume its read API and Prometheus metrics over a private authenticated connection. See [Hosting integration](HOSTING.md) for the future multi-node model.

### Reboot boundary

The feature requires independent opt-in by web and control. The web process verifies the owner session and re-entered key before forwarding a typed request over the local protected socket. Control independently checks the owner key. Protect the socket path and restrict its group to trusted principals. Both processes handle the plaintext key transiently. A single monotonic deadline lives only in control. Cancellation and expiry contend for the same lock. The broker can submit one fixed systemd reboot request, with no user-specified arguments. It records transitions without credentials. A process restart loses the countdown by design.
