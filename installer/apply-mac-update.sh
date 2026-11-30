#!/bin/bash
set -euo pipefail
archive=$1
digest=$2
size=$3
bundle=$4
desktop=$5
backend=$6
state="$(dirname "$archive")/applying"
failure="$(dirname "$archive")/update-error.txt"
staging=
previous=
committed=no

finish() {
  result=$?
  if [[ $result != 0 ]]; then
    printf '%s\n' 'macOS update failed. Check the updater log.' > "$failure"
    if [[ -n "$previous" && -d "$previous" && ! -e "$bundle" ]]; then /bin/mv "$previous" "$bundle" || true; fi
  fi
  if [[ -n "$staging" && ( ! -d "$previous" || "$committed" == yes ) ]]; then /bin/rm -rf -- "$staging"; fi
  /bin/rm -f -- "$state"
}
trap finish EXIT
printf '%s\n' "$$" > "$state"
for pid in "$desktop" "$backend"; do
  for ((seconds=0; seconds<45; seconds++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 1
  done
  if kill -0 "$pid" 2>/dev/null; then exit 1; fi
done
[[ "$(/usr/bin/stat -f %z "$archive")" == "$size" ]]
[[ "$(/usr/bin/shasum -a 256 "$archive" | /usr/bin/cut -d ' ' -f 1)" == "$digest" ]]
requirement="$(/usr/bin/codesign -d -r- "$bundle" 2>&1 | /usr/bin/sed -n 's/^designated => //p')"
[[ -n "$requirement" ]]
staging="$(/usr/bin/mktemp -d "$(dirname "$bundle")/.lmn-update-XXXXXXXX")"
previous="$staging/previous.app"
/usr/bin/ditto -x -k "$archive" "$staging"
candidate="$staging/Local Meeting Notes.app"
/usr/bin/codesign --verify --strict --deep -R "$requirement" "$candidate"
/usr/sbin/spctl --assess --type execute "$candidate"
/bin/mv "$bundle" "$previous"
/bin/mv "$candidate" "$bundle"
committed=yes
/bin/rm -f -- "$archive" "$failure"
