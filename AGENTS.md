# Agent guide

Home Monitor is a standalone Linux monitoring and file-management application. The Rust executable provides `agent`, `web`, `check-config` and `--version` commands. Optional `control` and `terminal` modes run on a host using separate Unix sockets. Start with README.md and docs/README.md, then read docs/ARCHITECTURE.md, docs/OPERATIONS.md and docs/API.md as needed. The machine-readable configuration contract is docs/config.schema.json. llms.txt links to stable discovery endpoints and public documentation.

## Build and verification

- `npm ci --prefix frontend --ignore-scripts && npm run check --prefix frontend && npm run build --prefix frontend`
- `cargo fmt --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked`
- `docker build -t home-monitor:local-v2 .`

Linux amd64 and arm64 are tested by CI; the static musl releases are produced by release.yml. Do not copy real host configuration, access tokens, logs, network addresses, SSH keys, or metrics into the repository. Keep the collector separate from the web process. Optional collectors must report a standardized `ok`, `partial`, `unavailable`, or `disabled` state; unsupported values must be `null` rather than invented. New metrics use stable IDs and are documented in the schema. Browser strings belong in all locales in frontend/src/locales.json.
