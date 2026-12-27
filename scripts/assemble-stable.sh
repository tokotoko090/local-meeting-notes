#!/usr/bin/env bash
set -euo pipefail

version=$1
input=$(realpath "$2")
output=$3
key=$(realpath "$4")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$version" == "$(node -p "require('./package.json').version")" ]]
source "$(dirname "${BASH_SOURCE[0]}")/stable-asset-names.sh"
manifest="macos-update.json"

mkdir "$output"
output=$(realpath "$output")

cp -- "$input/windows-x64-installers/$windows_legacy" "$output/$windows_legacy"
cp -- "$output/$windows_legacy" "$output/$windows_installer"
cp -- "$input/macos-arm64-ci/${mac_update_zip%.zip}.dmg" "$output/$mac_installer"
cp -- "$input/macos-arm64-ci/$mac_update_zip" "$output/$mac_update_zip"
for asset in "$windows_installer" "$mac_installer" "$mac_update_zip"; do
  test -s "$output/$asset"
done
node scripts/sign-mac-update.cjs sign "$version" "$output/$mac_update_zip" "$output/$manifest" "$key"
(cd "$output" && sha256sum -- "$windows_installer" "$mac_installer" "$windows_legacy" "$mac_update_zip" "$manifest" > SHA256SUMS.txt)
