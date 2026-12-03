#!/usr/bin/env bash
# FORK: read-only probe for auto-record design. Shows which apps are using the
# microphone, once a second. Records nothing. Stop with Ctrl+C.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck disable=SC1091
[[ -f "$HOME/.cargo/env" ]] && . "$HOME/.cargo/env"
cd "$ROOT/frontend/src-tauri"
cargo build --quiet --example fork_mic_probe 2>/dev/null || cargo build --example fork_mic_probe
exec "$ROOT/target/debug/examples/fork_mic_probe" "$ROOT/target/mic-probe.log"
