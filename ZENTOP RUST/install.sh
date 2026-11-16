#!/usr/bin/env bash
set -euo pipefail

crate_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
exec bash "$crate_dir/../install.sh" "$@"
