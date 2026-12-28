# Documentation

Start with the [project README](../README.md) for installation and configuration. This directory contains the English reference documentation for operators, contributors and automated agents.

| Document | Purpose |
| --- | --- |
| [Architecture](ARCHITECTURE.md) | Runtime components, data flow, extension points and trust boundaries |
| [Operations](OPERATIONS.md) | Installation, updates, access, integrations, data retention and troubleshooting |
| [API reference](API.md) | HTTP endpoints, authorization, data contracts and examples |
| [Configuration schema](config.schema.json) | Machine-readable administrator configuration contract |
| [Hosting integration](HOSTING.md) | Current per-server integration APIs and proposed fleet architecture |
| [Security policy](../SECURITY.md) | Security boundaries and vulnerability reporting |
| [Agent guide](../AGENTS.md) | Contributor and agent workflow, checks and conventions |

For a running instance, discover available API paths using `GET /api/info` and the configuration contract using `GET /api/config/schema`. These endpoints respect the configured base path. Use the actual instance configuration to determine which optional features are available.
