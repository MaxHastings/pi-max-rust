#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -z "${PI_MAX_CHAT_URL:-}" && -z "${PI_MAX_CHAT_MODEL:-}" ]]; then
    echo "Building for local use without a model." >&2
else
    : "${PI_MAX_CHAT_URL:?Set the trusted chat completions endpoint}"
    : "${PI_MAX_CHAT_MODEL:?Set the Qwen model}"
fi
app="${1:?Specify a new absolute path ending in .app}"
[[ "$app" = /*.app && ! -e "$app" && ! -L "$app" ]] || exit 1
export MACOSX_DEPLOYMENT_TARGET=26.0
# The Rust archive contains this build's profile, endpoint and model.
# Cargo unlocks its output before Swift links. Hold a packaging lock on
# the chosen target directory through signing, including across checkouts.
target="${CARGO_TARGET_DIR:-target}"
host="$(rustc --print host-tuple)"
mkdir -p "$target"
exec 9>>"$target/.pi-max-package.lock"
/usr/bin/lockf 9
cargo rustc --locked --offline --release --features desktop --lib --crate-type staticlib \
    --target-dir "$target" --target "$host"
archive="$target/$host/release/libpi_max.a"
[[ -f "$archive" ]] || exit 1
mkdir -p "$(dirname "$app")"
mkdir "$app"
mkdir -p "$app/Contents/MacOS"
cp mac/Info.plist "$app/Contents/"
swiftc -import-objc-header mac/Bridge.h -O -parse-as-library mac/App.swift mac/WorkspaceStyle.swift mac/Changes.swift mac/WorkingChanges.swift mac/Objectives.swift mac/Browser.swift mac/Conversations.swift mac/RequestReview.swift mac/Evidence.swift mac/Checks.swift mac/Investigation.swift mac/Plan.swift mac/PausedReview.swift mac/SaveRecovery.swift "$archive" -framework Security -framework SystemConfiguration -o "$app/Contents/MacOS/PiMaxAlpha"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
