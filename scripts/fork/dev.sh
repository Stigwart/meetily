#!/usr/bin/env bash
# FORK: run Meetnote in development mode.
# Builds the llama-helper sidecar first if it is missing (upstream's
# `pnpm tauri:dev` fails without it), then starts the app.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
HELPER="$ROOT/frontend/src-tauri/binaries/llama-helper-$TRIPLE"

if [[ ! -x "$HELPER" || "${REBUILD_HELPER:-0}" == "1" ]]; then
  echo "Building llama-helper sidecar (first run only, a few minutes)..."
  # llama.cpp's bundled HTTP library does not compile against OpenSSL 4 and the
  # helper never uses HTTPS, so build without OpenSSL (same as upstream CI).
  (cd "$ROOT" && CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=TRUE cargo build --release -p llama-helper --features metal)
  mkdir -p "$(dirname "$HELPER")"
  cp "$ROOT/target/release/llama-helper" "$HELPER"
fi

cd "$ROOT/frontend"
[[ -d node_modules ]] || pnpm install --frozen-lockfile
exec pnpm tauri:dev
