#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'Apple Silicon Macでビルドしてください。' >&2; exit 1
fi
# This deliberately honors Xcode's license gate. Agreement is a user action.
xcrun --find swiftc >/dev/null
helper_plist="$PWD/native/macos/Info.plist"
export MACOSX_DEPLOYMENT_TARGET=15.0
cargo_flags=(--locked --release)
if [[ $# == 1 && "$1" == --dev ]]; then
  unset LMN_MAC_UPDATE_PUBLIC_KEY LMN_MAC_SIGN_IDENTITY LMN_MAC_NOTARY_PROFILE
  mkdir -p build
  cp "$helper_plist" build/MacDevAudio.plist
  helper_plist="$PWD/build/MacDevAudio.plist"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier com.localmeetingnotes.audio.dev' "$helper_plist"
elif [[ $# != 0 ]]; then
  echo "未知の引数: $1" >&2; exit 1
else
  cargo_flags+=(--features stable)
fi
mkdir -p vendor build/mac-module-cache
bash scripts/build-mac-icon.sh "$@"
bash scripts/prepare-whisper-mac.sh
xcrun swiftc -swift-version 5 -parse-as-library -O -target arm64-apple-macos15.0 \
  -module-cache-path "$PWD/build/mac-module-cache" \
  -framework AppKit -framework AVFoundation -framework CoreAudio -framework ScreenCaptureKit \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker "$helper_plist" \
  native/macos/MeetingAudio.swift -o vendor/MeetingAudio
codesign --force --sign - vendor/MeetingAudio
xcrun swiftc -swift-version 5 -O -target arm64-apple-macos15.0 \
  -module-cache-path "$PWD/build/mac-module-cache" native/macos/MeetingUpdate.swift -o vendor/MeetingUpdate
codesign --force --sign - vendor/MeetingUpdate
npm run build:rust-ui
# Merge only the channel-specific keys, keeping the Windows window options.
TAURI_CONFIG=$(node -e '
  const { name, id } = require("./electron/edition.cjs").edition(process.argv.includes("--dev"));
  const { version } = require("./package.json");
  const { app } = require("./src-tauri/tauri.conf.json");
  app.windows[0].title = name;
  console.log(JSON.stringify({productName: name, identifier: id, version, app: {windows: app.windows}}));
' -- "$@")
export TAURI_CONFIG
cargo build --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target "${cargo_flags[@]}"
binary=$(cargo metadata --manifest-path src-tauri/Cargo.toml --locked --no-deps --format-version 1 |
  node -p 'JSON.parse(require("node:fs").readFileSync(0, "utf8")).packages[0].targets.find(t=>t.kind.includes("bin")).name')
node scripts/package-mac.cjs "src-tauri/target/release/$binary" "$@"
