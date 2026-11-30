#!/usr/bin/env bash
set -euo pipefail

version=9.1
sha=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
dist="$(realpath -m "${1:-vendor/ffmpeg-windows-x64}")"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$dist"
cd "$scratch"
source="ffmpeg-$version.tar.xz"
curl --fail --location --retry 3 --output "$source" "https://ffmpeg.org/releases/$source"
printf '%s  %s\n' "$sha" "$source" | sha256sum --check
tar -xf "$source"
cd "ffmpeg-$version"
./configure --enable-cross-compile --cross-prefix=x86_64-w64-mingw32- --arch=x86_64 --target-os=mingw32 \
  --disable-everything --disable-autodetect --disable-network --disable-doc --disable-debug \
  --disable-ffplay --disable-ffprobe --disable-avdevice --disable-swscale --disable-x86asm \
  --enable-ffmpeg --enable-protocol=file --enable-demuxer=wav --enable-muxer=wav \
  --enable-decoder=pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le,pcm_u8 --enable-encoder=pcm_s16le \
  --enable-filter=aresample,aformat,anull --extra-ldflags=-static
make -j"$(nproc)" ffmpeg.exe
cp ffmpeg.exe COPYING.LGPLv2.1 COPYING.LGPLv3 "$scratch/$source" "$dist/"
cd "$dist"
sha256sum ffmpeg.exe "$source" > SHA256SUMS
