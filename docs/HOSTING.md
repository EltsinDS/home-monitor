# Hosting and multi-server integration

Home Monitor 0.5 runs as a standalone Linux node dashboard. A hosting provider can already install it on individual servers and integrate the versioned read-only API or scrape the Prometheus endpoint over a private HTTPS network.

## Small fleet and existing hosting panels

Use one viewer access key per server, held by the hosting backend or Prometheus in a secret store. The backend polls /api/info, /api/health and /api/snapshot under the instance's configured base path. To aggregate telemetry into existing monitoring and dashboards, scrape /metrics. The individual node retains its local dashboard, alerts and configured management capabilities.

Example Prometheus job:

```yaml
scrape_configs:
  - job_name: home-monitor
    scheme: https
    metrics_path: /server-monitor/metrics
    scrape_interval: 30s
    authorization:
      type: Bearer
      credentials_file: /etc/prometheus/secrets/node-1-viewer
    static_configs:
      - targets: ["node-1.example.internal"]
```

The stable metric identifier label on home_monitor_metric_value selects a single measurement and its source unit. For example, home_monitor_metric_value{metric="cpu.usage"} selects CPU percentage. Prometheus assigns job and instance labels, making the same metric comparable across hosts. A central system can also detect a node that has gone completely offline, which a local alert worker cannot do.

The hosting dashboard can render its own monitoring cards using the JSON or Prometheus API from a trusted backend. Keep node credentials out of browser storage and avoid embedding an owner session inside an iframe. The HTTP dashboard uses a frame-denying content security policy.

## Future central control plane

For larger fleets, build a separate coordinator instead of expanding a single node process into a multi-tenant web server.

- Enrollment gives each node a random identity and a revocable credential or mutual TLS certificate.
- The node agent initiates an outbound encrypted connection to the coordinator. This works behind NAT and keeps administrative node ports private.
- A central time-series store retains downsampled measurements with explicit limits per tenant and host.
- A central account system scopes each user, API key and operation to an organization, host and role. Audit records include actor, target, operation, result and time.
- The coordinator dispatches only approved, typed operations to the host broker. Preserve host-level restrictions and require short-lived grants for terminal sessions.
- Node heartbeat tracking provides fleet-wide availability and outage notifications. Backups can later be sent to a per-tenant encrypted object storage destination.
- Rolling version compatibility, enrollment revocation and signed updates allow a host to be replaced or disconnected without affecting other tenants.

The present release implements per-node JSON/Prometheus integration, not the coordinator, enrollment protocol, multi-tenant authentication, centralized storage or fleet command execution. Those are independent components for a future hosting deployment.
