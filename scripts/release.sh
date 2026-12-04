#!/bin/bash
# FORK: builds, signs and publishes a Notewright release from this Mac
# (decision D4). See docs/fork/RELEASING.md.
#
#   scripts/release.sh 1.0.0                 a normal release
#   scripts/release.sh 0.9.1 --prerelease    a test release (hidden from the updater's "latest")
#   scripts/release.sh 1.0.0 --build-only    build and sign, publish nothing
#
# Options:
#   --notes "text"        release notes (default: see CHANGELOG)
#   --update-from TAG     build this version so that it looks for its update in
#                         release TAG instead of the latest release. Used to
#                         test the updater with pre-releases.
set -euo pipefail

REPO="Stigwart/notewright"
IDENTITY="Notewright Signing"
KEY_ITEM="notewright-updater-private-key"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Usage: scripts/release.sh X.Y.Z [--prerelease] [--build-only] [--notes TEXT] [--update-from TAG]"; exit 1; }
shift
PRERELEASE=""; BUILD_ONLY=""; NOTES="See docs/fork/CHANGELOG.md"; UPDATE_FROM=""
while [ $# -gt 0 ]; do
  case "$1" in
    --prerelease) PRERELEASE=1 ;;
    --build-only) BUILD_ONLY=1 ;;
    --notes) NOTES="$2"; shift ;;
    --update-from) UPDATE_FROM="$2"; shift ;;
    *) echo "Unknown option: $1"; exit 1 ;;
  esac
  shift
done
TAG="v$VERSION"

say() { printf '\n==> %s\n' "$*"; }
fail() { printf '\nSTOPPED: %s\n' "$*" >&2; exit 1; }

say "Checking this Mac is ready"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
command -v cargo >/dev/null || fail "Rust (cargo) is not installed."
command -v pnpm >/dev/null || fail "pnpm is not installed."
command -v gh >/dev/null || fail "The GitHub CLI (gh) is not installed."
security find-identity -v -p codesigning | grep -q "\"$IDENTITY\"" \
  || fail "The signing certificate \"$IDENTITY\" is missing. Run scripts/fork/make-signing-cert.sh first."
security find-generic-password -s "$KEY_ITEM" >/dev/null 2>&1 \
  || fail "The updater key \"$KEY_ITEM\" is not in the Keychain. See docs/fork/RELEASING.md."
[ -z "$(git status --porcelain)" ] || fail "There are uncommitted changes. Commit or stash them first."
if [ -z "$BUILD_ONLY" ]; then
  gh auth status >/dev/null 2>&1 || fail "Not signed in to GitHub. Run: gh auth login"
  gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1 && fail "Release $TAG already exists."
fi

say "Setting the version to $VERSION"
python3 - "$VERSION" <<'PY'
import re, sys
version = sys.argv[1]
def swap(path, pattern):
    text = open(path).read()
    new, count = re.subn(pattern, lambda m: m.group(1) + version + m.group(2), text, count=1, flags=re.M)
    if count != 1:
        sys.exit(f"Could not find the version in {path}")
    open(path, "w").write(new)
swap("frontend/src-tauri/tauri.conf.json", r'^(\s*"version":\s*")[^"]+(")')
swap("frontend/package.json", r'^(\s*"version":\s*")[^"]+(")')
swap("frontend/src-tauri/Cargo.toml", r'^(version\s*=\s*")[^"]+(")')
PY

say "Reading the updater key from the Keychain (macOS may ask you to allow this)"
TAURI_SIGNING_PRIVATE_KEY="$(security find-generic-password -s "$KEY_ITEM" -w)" \
  || fail "Could not read the updater key from the Keychain."
export TAURI_SIGNING_PRIVATE_KEY
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""

say "Building and signing (about 10 minutes)"
# Build quirk: a stale llama-helper build folder makes the sidecar build fail.
if [ -e target/release/build/llama-helper ]; then
  mv target/release/build/llama-helper "target/release/llama-helper-build.aside.$(date +%s)"
fi
CONFIG='{"bundle":{"macOS":{"signingIdentity":"'"$IDENTITY"'"}}}'
if [ -n "$UPDATE_FROM" ]; then
  CONFIG='{"bundle":{"macOS":{"signingIdentity":"'"$IDENTITY"'"}},"plugins":{"updater":{"endpoints":["https://github.com/'"$REPO"'/releases/download/'"$UPDATE_FROM"'/latest.json"]}}}'
fi
(cd frontend && pnpm tauri build --bundles app,dmg --config "$CONFIG" -- --features metal)

BUNDLE="target/release/bundle"
APP="$BUNDLE/macos/Notewright.app"
ARCHIVE="$BUNDLE/macos/Notewright.app.tar.gz"
DMG="$(ls "$BUNDLE"/dmg/Notewright_"$VERSION"_*.dmg | head -1)"
[ -d "$APP" ] && [ -f "$ARCHIVE" ] && [ -f "$ARCHIVE.sig" ] && [ -f "$DMG" ] \
  || fail "The build did not produce the app, the update archive, its signature and the .dmg."

say "Checking the signature"
codesign --verify --deep --strict "$APP" || fail "The app's signature did not verify."
# Read the details into a variable first: with pipefail, "grep -q" closing the
# pipe early would make a correct signature look like a failure.
SIGNED_BY="$(codesign -dvv "$APP" 2>&1 || true)"
case "$SIGNED_BY" in
  *"Authority=$IDENTITY"*) ;;
  *) fail "The app is not signed with \"$IDENTITY\"." ;;
esac

say "Writing the update manifest"
ARCH="$(uname -m | sed 's/arm64/aarch64/')"
OUT="$BUNDLE/release-$VERSION"
rm -rf "$OUT"; mkdir -p "$OUT"
cp "$DMG" "$OUT/Notewright_${VERSION}_${ARCH}.dmg"
cp "$ARCHIVE" "$OUT/Notewright_${VERSION}_${ARCH}.app.tar.gz"
python3 - "$VERSION" "$NOTES" "$ARCHIVE.sig" "$OUT/latest.json" \
  "https://github.com/$REPO/releases/download/$TAG/Notewright_${VERSION}_${ARCH}.app.tar.gz" "darwin-$ARCH" <<'PY'
import json, sys, datetime
version, notes, sig, out, url, platform = sys.argv[1:7]
manifest = {
    "version": version,
    "notes": notes,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {platform: {"signature": open(sig).read().strip(), "url": url}},
}
json.dump(manifest, open(out, "w"), indent=2)
PY

if [ -n "$BUILD_ONLY" ]; then
  git checkout -- frontend/src-tauri/tauri.conf.json frontend/package.json frontend/src-tauri/Cargo.toml Cargo.lock 2>/dev/null || true
  say "Built only. Files are in $OUT (nothing was published, version files restored)."
  exit 0
fi

say "Committing the version and publishing $TAG"
git add frontend/src-tauri/tauri.conf.json frontend/package.json frontend/src-tauri/Cargo.toml Cargo.lock
git commit -q -m "Release $TAG"
git tag "$TAG"
git push -q origin HEAD "$TAG"
gh release create "$TAG" "$OUT"/* --repo "$REPO" --title "Notewright $VERSION" --notes "$NOTES" ${PRERELEASE:+--prerelease}

say "Published: https://github.com/$REPO/releases/tag/$TAG"
