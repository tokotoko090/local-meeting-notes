#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "$(uname -s)" != Darwin ]]; then
  echo 'Macのアイコン生成にはmacOSとXcode 26以降が必要です。' >&2
  exit 1
fi
xcrun --find actool >/dev/null
icon_source="$PWD/native/macos/AppIcon.icon"
icon_output="$PWD/build/mac-icon"
if [[ "${1:-}" == --dev ]]; then
  icon_output="$PWD/build/mac-icon-dev"
  icon_source="$PWD/build/mac-icon-dev-source/AppIcon.icon"
  mkdir -p "$icon_source"
  cp -R "$PWD/native/macos/AppIcon.icon/Assets" "$icon_source/"
  node -e 'const fs=require("node:fs"); const icon=JSON.parse(fs.readFileSync(process.argv[1])); icon.fill["linear-gradient"]=["srgb:1,0.68,0.27,1","srgb:0.72,0.25,0.05,1"]; fs.writeFileSync(process.argv[2],JSON.stringify(icon));' \
    "$PWD/native/macos/AppIcon.icon/icon.json" "$icon_source/icon.json"
fi
[[ -f "$icon_source/icon.json" ]] || { echo "Icon Composerファイルが見つかりません: $icon_source" >&2; exit 1; }
mkdir -p "$icon_output"
xcrun actool "$icon_source" \
  --compile "$icon_output" \
  --output-format human-readable-text --notices --warnings \
  --output-partial-info-plist "$icon_output/partial-info.plist" \
  --app-icon AppIcon --include-all-app-icons --target-device mac \
  --minimum-deployment-target 15.0 --platform macosx \
  --standalone-icon-behavior all
[[ -s "$icon_output/Assets.car" && -s "$icon_output/AppIcon.icns" ]] || {
  echo 'レイヤーアイコンまたは旧OS用アイコンが生成されませんでした。' >&2
  exit 1
}
