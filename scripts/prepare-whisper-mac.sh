#!/bin/bash
# Build the same whisper.cpp revision as the Windows CLI. No external dylibs,
# model weights or precompiled, machine-specific Metal libraries are shipped.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=b5907
sha=6896da37782405144d9c26160d51bac9eca265dfe6b15c744b25342aa46fd56b
cache="$PWD/build/whisper-$tag"
src="$cache/whisper.cpp-$tag"
dest="$PWD/src-tauri/resources/mac"
mkdir -p "$cache" "$dest"
cd "$cache"
verified() {
  [[ -f "$1" ]] && [[ "$(/usr/bin/shasum -a 256 "$1" | cut -d' ' -f1)" = "$sha" ]]
}
if ! verified source.tar.gz; then
  /usr/bin/curl --proto '=https' --proto-redir '=https' -fsSL --retry 2 \
    -o source.part "https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/refs/tags/$tag"
  verified source.part || { echo 'whisper.cpp SHA-256 mismatch' >&2; exit 1; }
  mv source.part source.tar.gz
fi
/usr/bin/tar -xzf source.tar.gz
# Omit developer account names and local paths from assertion diagnostics.
map="-ffile-prefix-map=\"$src\"=whisper.cpp"
GIT_CEILING_DIRECTORIES="$cache" cmake -S "$src" -B out -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-15.0}" \
  -DCMAKE_C_FLAGS="$map" -DCMAKE_CXX_FLAGS="$map" \
  -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF \
  -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON -DGGML_ACCELERATE=ON \
  -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF
cmake --build out --target whisper-cli --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}"
install -m 755 out/bin/whisper-cli "$dest/whisper-cli"
install -m 644 "$src/LICENSE" "$dest/LICENSE-whisper.cpp.txt"
otool -L "$dest/whisper-cli" | awk 'NR > 1 && $1 !~ /^\/(System\/Library|usr\/lib)\// {print "Unexpected dependency:", $1; exit 1}'
PATH=/usr/bin:/bin "$dest/whisper-cli" --help >help.txt 2>&1
grep -q -- '--output-json' help.txt
grep -q -- '--no-gpu' help.txt
