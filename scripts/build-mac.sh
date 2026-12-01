#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo 'Apple Silicon Macでビルドしてください。' >&2; exit 1
fi
# This deliberately honors Xcode's license gate. Agreement is a user action.
xcrun --find swiftc >/dev/null
helper_plist="$PWD/native/macos/Info.plist"
if [[ $# == 1 && "$1" == --dev ]]; then
  mkdir -p build
  cp "$helper_plist" build/MacDevAudio.plist
  helper_plist="$PWD/build/MacDevAudio.plist"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier com.localmeetingnotes.audio.dev' "$helper_plist"
elif [[ $# != 0 ]]; then
  echo "未知の引数: $1" >&2; exit 1
fi
if [[ ! -x .venv-mlx/bin/python ]]; then
  echo '先に bash scripts/setup-mac.sh を実行してください。' >&2; exit 1
fi
mkdir -p vendor build/mac-module-cache
export PYINSTALLER_CONFIG_DIR="$PWD/build/pyinstaller-cache"
xcrun swiftc -swift-version 5 -parse-as-library -O -target arm64-apple-macos15.0 \
  -module-cache-path "$PWD/build/mac-module-cache" \
  -framework AppKit -framework AVFoundation -framework CoreAudio -framework ScreenCaptureKit \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker "$helper_plist" \
  native/macos/MeetingAudio.swift -o vendor/MeetingAudio
codesign --force --sign - vendor/MeetingAudio
xcrun swiftc -swift-version 5 -O -target arm64-apple-macos15.0 \
  -module-cache-path "$PWD/build/mac-module-cache" native/macos/MeetingUpdate.swift -o vendor/MeetingUpdate
codesign --force --sign - vendor/MeetingUpdate
npm run build
.venv-mlx/bin/python -m PyInstaller --noconfirm --clean --distpath build/mac-backend \
  --workpath build/mac-pyinstaller LocalMeetingNotesMac.spec
node scripts/package-mac.cjs "$@"
