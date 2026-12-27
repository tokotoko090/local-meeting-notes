#!/usr/bin/env bash
set -euo pipefail

version=$1
files=$(realpath "$2")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$version" == "$(node -p "require('./package.json').version")" ]]
[[ "$GITHUB_REF" == refs/heads/master && "$GITHUB_SHA" =~ ^[0-9a-f]{40}$ && -n "$RELEASE_NOTES" ]]
tag="v$version"
source "$(dirname "${BASH_SOURCE[0]}")/stable-asset-names.sh"
assets=("$windows_installer" "$mac_installer" "$windows_legacy" "$mac_update_zip" macos-update.json SHA256SUMS.txt)
labels=(
  'Windows 用インストーラー (.exe)'
  'Mac 用インストーラー・Apple シリコン (.dmg)'
  'Windows のアプリ内更新用・互換ファイル (.exe)'
  'Mac のアプリ内更新用 (.zip)'
  'Mac の更新ファイルを確認するための情報 (.json)'
  'ダウンロードしたファイルの確認用 (SHA-256)'
)
release_url="https://github.com/$GITHUB_REPOSITORY/releases/download/$tag"
repo="repos/$GITHUB_REPOSITORY"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
notes="$scratch/release-notes.md"
cat > "$notes" <<EOF
## ダウンロード

- **[Windows 版をダウンロード]($release_url/$windows_installer)** — ダウンロードした .exe を実行してください。
- **[Mac 版をダウンロード]($release_url/$mac_installer)** — Apple M1 以降・macOS 15 以降。ダウンロードした .dmg を開き、Local Meeting Notes を「アプリケーション」に入れてください。

初めて使う方は、上のどちらか1つを選んでください。Assets 内の「アプリ内更新用」、ファイルの確認用、ソースコードは、通常のインストールには不要です。

## このバージョンの変更点

$RELEASE_NOTES
EOF
cat >> "$notes" <<'EOF'

<details>
<summary>Mac の初回起動について</summary>

旧開発ビルドを使っていた場合も、上の Mac 版からインストールしてください。Mac 版はアドホック署名です。初回起動や更新後に、macOS の起動確認や録音権限の許可が必要な場合があります。

アプリ内更新では、ダウンロードした ZIP のサイズ、SHA-256、更新用マニフェストの署名を確認します。

</details>
EOF
(cd "$files" && sha256sum --check SHA256SUMS.txt)
cmp -- "$files/$windows_installer" "$files/$windows_legacy"
node scripts/sign-mac-update.cjs verify "$version" "$files/$mac_update_zip" "$files/macos-update.json"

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
  # A newly created draft may not be indexed by the releases endpoint yet.
  for delay in 1 2 4 8 16; do
    draft=$(find_release)
    if [[ "$draft" != '[]' ]]; then break; fi
    sleep "$delay"
  done
fi
draft_id=$(jq -er --arg sha "$GITHUB_SHA" 'select(length == 1 and .[0].draft and .[0].target_commitish == $sha) | .[0].id' <<<"$draft")
for i in "${!assets[@]}"; do
  asset=${assets[i]}
  label=${labels[i]}
  asset_id=$(jq -r --arg name "$asset" '.[0].assets[] | select(.name == $name) | .id' <<<"$draft")
  if [[ -z "$asset_id" ]]; then
    gh release upload "$tag" "$files/$asset#$label" --repo "$GITHUB_REPOSITORY"
  elif ! jq -e --argjson id "$asset_id" --arg label "$label" \
    '.[0].assets[] | select(.id == $id) | .label == $label' <<<"$draft" >/dev/null; then
    gh api --method PATCH "$repo/releases/assets/$asset_id" -f "label=$label" --silent
  fi
done

gh api "$repo/releases/$draft_id" > "$scratch/draft.json"
jq -e --arg sha "$GITHUB_SHA" '.draft and .target_commitish == $sha' "$scratch/draft.json" >/dev/null
diff <(printf '%s\n' "${assets[@]}" | sort) <(jq -r '.assets[].name' "$scratch/draft.json" | sort)
mkdir "$scratch/downloaded"
for i in "${!assets[@]}"; do
  asset=${assets[i]}
  digest=$(sha256sum "$files/$asset" | cut -d ' ' -f 1)
  size=$(wc -c < "$files/$asset")
  jq -e --arg name "$asset" --arg label "${labels[i]}" --arg digest "sha256:$digest" --argjson size "$size" \
    '.assets[] | select(.name == $name) | .label == $label and .size == $size and .digest == $digest' "$scratch/draft.json" >/dev/null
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
