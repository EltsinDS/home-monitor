#!/bin/bash
set -euo pipefail
# Build and deploy the reviewed checkout. Run as sudo after fetching/reviewing changes.
exec "$(dirname "$0")/install.sh"
