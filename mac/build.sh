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
cargo rustc --locked --offline --release --features desktop --lib --crate-type staticlib
mkdir -p "$app/Contents/MacOS"
cp mac/Info.plist "$app/Contents/"
swiftc -import-objc-header mac/Bridge.h -O -parse-as-library mac/App.swift mac/WorkspaceStyle.swift mac/Changes.swift mac/WorkingChanges.swift mac/Objectives.swift mac/Browser.swift mac/Conversations.swift mac/RequestReview.swift mac/Evidence.swift mac/Checks.swift mac/Investigation.swift mac/Plan.swift mac/PausedReview.swift mac/SaveRecovery.swift target/release/libpi_max.a -framework Security -framework SystemConfiguration -o "$app/Contents/MacOS/PiMaxAlpha"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
