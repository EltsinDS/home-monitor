# Security

Home Monitor is intended for a trusted private network or SSH tunnel. The monitoring dashboard's host and device metadata is visible to anyone allowed to reach the web port. The file manager has separate bearer-token authorization, is disabled by default, and uses explicitly mounted roots. Enable only the access users actually need. Use HTTPS or an encrypted private network. Do not forward the service to the public internet.

The HTTP process runs without root privileges, Linux capabilities or host management sockets; its filesystem is read-only except for explicitly selected writable file roots. The host collector is a separate root-owned process that has no network listener. It queries fixed Linux interfaces and optional CLI tools; only filtered result data reaches the dashboard. Never grant the web container the Docker socket, host root mount or host administrative credentials.

The repository accepts security reports via GitHub private vulnerability reporting when enabled. Please include affected version, reproduction steps and impact, without live credentials or private host data.
