#!/usr/bin/env bash
set -euo pipefail

version=$1
files=$(realpath "$2")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$version" == "$(node -p "require('./package.json').version")" ]]
[[ "$GITHUB_REF" == refs/heads/master && "$GITHUB_SHA" =~ ^[0-9a-f]{40}$ && -n "$RELEASE_NOTES" ]]
tag="v$version"
mac="LocalMeetingNotes-macos-arm64-$version"
assets=("LocalMeetingNotesSetup-$version.exe" "$mac.dmg" "$mac.zip" macos-update.json ffmpeg-9.1-windows-source.zip SHA256SUMS.txt)
release_url="https://github.com/$GITHUB_REPOSITORY/releases/download/$tag"
repo="repos/$GITHUB_REPOSITORY"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
notes="$scratch/release-notes.md"
printf '%s\n' "$RELEASE_NOTES" > "$notes"
cat >> "$notes" <<'EOF'

### 配布と検証

- Windows は EXE、Apple Silicon Mac は DMG を使用します。Mac が初めての場合や旧開発ビルドを使っていた場合は DMG から導入してください。
- Mac 版はアドホック署名です。初回起動や更新後に、macOS の起動確認や録音権限の許可が必要な場合があります。
- Mac の導入、アプリ内更新、再起動、データ保持は Apple Silicon CI で検証しました。実機での初回起動、録音権限、実音声と Metal/MLX は別途確認が必要です。
EOF
(cd "$files" && sha256sum --check SHA256SUMS.txt)
node scripts/sign-mac-update.cjs verify "$version" "$files/$mac.zip" "$files/macos-update.json"

check_head() {
  [[ "$(gh api "$repo/git/ref/heads/master" --jq '.object.sha')" == "$GITHUB_SHA" ]]
}

find_release() {
  gh api --paginate "$repo/releases?per_page=100" | jq -sc --arg tag "$tag" '[.[][] | select(.tag_name == $tag)]'
}

check_tag() {
  tag_commit=$(gh api "$repo/git/matching-refs/tags/$tag" --jq ".[] | select(.ref == \"refs/tags/$tag\") | .object.sha")
  [[ -z "$tag_commit" || "$tag_commit" == "$GITHUB_SHA" ]]
}

check_head
check_tag
latest=$(gh api "$repo/releases/latest" --jq '.tag_name')
node - "$version" "$latest" <<'NODE'
const [version, latest] = process.argv.slice(2);
if (!/^v\d+\.\d+\.\d+$/.test(latest)) throw new Error('Unexpected version in GitHub Latest');
const right = latest.slice(1).split('.').map(Number);
const order = version.split('.').map(Number).reduce((result, part, i) => result || part - right[i], 0);
if (order <= 0) throw new Error('The new version must be newer than GitHub Latest');
NODE

draft=$(find_release)
if [[ "$draft" == '[]' ]]; then
  if [[ -n "$tag_commit" ]]; then
    echo "Release tag $tag already exists." >&2
    exit 1
  fi
  gh release create "$tag" --repo "$GITHUB_REPOSITORY" --draft --target "$GITHUB_SHA" --title "$tag" --notes-file "$notes"
  draft=$(find_release)
fi
draft_id=$(jq -er --arg sha "$GITHUB_SHA" 'select(length == 1 and .[0].draft and .[0].target_commitish == $sha) | .[0].id' <<<"$draft")
seen=$(jq -r '.[0].assets[].name' <<<"$draft")
for asset in "${assets[@]}"; do
  if ! grep -Fxq "$asset" <<<"$seen"; then
    gh release upload "$tag" "$files/$asset" --repo "$GITHUB_REPOSITORY"
  fi
done

gh api "$repo/releases/$draft_id" > "$scratch/draft.json"
jq -e --arg sha "$GITHUB_SHA" '.draft and .target_commitish == $sha' "$scratch/draft.json" >/dev/null
diff <(printf '%s\n' "${assets[@]}" | sort) <(jq -r '.assets[].name' "$scratch/draft.json" | sort)
mkdir "$scratch/downloaded"
for asset in "${assets[@]}"; do
  digest=$(sha256sum "$files/$asset" | cut -d ' ' -f 1)
  size=$(wc -c < "$files/$asset")
  jq -e --arg name "$asset" --arg digest "sha256:$digest" --argjson size "$size" \
    '.assets[] | select(.name == $name) | .size == $size and .digest == $digest' "$scratch/draft.json" >/dev/null
  gh release download "$tag" --repo "$GITHUB_REPOSITORY" --pattern "$asset" --dir "$scratch/downloaded"
  cmp -- "$files/$asset" "$scratch/downloaded/$asset"
done
check_head
check_tag
gh release edit "$tag" --repo "$GITHUB_REPOSITORY" --draft=false --latest --notes-file "$notes"
[[ "$(gh api "$repo/releases/latest" --jq '.tag_name')" == "$tag" ]]
[[ "$(gh api "$repo/git/ref/tags/$tag" --jq '.object.sha')" == "$GITHUB_SHA" ]]
for asset in "${assets[@]}"; do
  curl --fail --location --retry 3 --silent --show-error --output "$scratch/public" "$release_url/$asset"
  cmp -- "$files/$asset" "$scratch/public"
done
