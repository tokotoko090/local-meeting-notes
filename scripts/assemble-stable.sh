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
ffmpeg="ffmpeg-9.1-windows-source.zip"
ffmpeg_inputs="$input/ffmpeg-windows-x64"

mkdir "$output"
output=$(realpath "$output")
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

cp -- "$input/windows-x64-installers/$windows_legacy" "$output/$windows_legacy"
cp -- "$output/$windows_legacy" "$output/$windows_installer"
cp -- "$input/macos-arm64-ci/${mac_update_zip%.zip}.dmg" "$output/$mac_installer"
cp -- "$input/macos-arm64-ci/$mac_update_zip" "$output/$mac_update_zip"
(cd "$ffmpeg_inputs" && sha256sum -c SHA256SUMS)
cp -- "$ffmpeg_inputs"/{ffmpeg-9.1.tar.xz,COPYING.LGPLv2.1,COPYING.LGPLv3,SHA256SUMS} \
  scripts/build-windows-ffmpeg.sh "$scratch/"
(cd "$scratch" && "${LMN_ZIP_PYTHON:-python3}" -m zipfile -c "$output/$ffmpeg" *)
node scripts/sign-mac-update.cjs sign "$version" "$output/$mac_update_zip" "$output/$manifest" "$key"
(cd "$output" && sha256sum -- "$windows_installer" "$mac_installer" "$windows_legacy" "$mac_update_zip" "$manifest" "$ffmpeg" > SHA256SUMS.txt)
