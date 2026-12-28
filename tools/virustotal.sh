#!/usr/bin/env bash
# Has VirusTotal scan an installer and the programs inside it, says what it found
# and adds the link of the installer to the notes of its release, which can still
# be a draft. Fails if there is no result.
# tools/virustotal.sh <installer> <tag> [program...]
# needs VT_API_KEY, jq, and gh signed in
set -euo pipefail
file=$1 tag=$2
files=("$1" "${@:3}")
page() { echo "https://www.virustotal.com/gui/file/$(sha256sum < "$1" | cut -c1-64)"; }
vt() { curl -sSf --retry 3 -H "x-apikey: $VT_API_KEY" "$@"; }
# On Windows its lines end with a carriage return.
json() { jq -r "$@" | tr -d '\r'; }

# The programs are sent on their own as well: on a PC the virus scanner looks at
# the installed files, and can flag one although the installer is clean.
scans=()
for each in "${files[@]}"; do
  to=https://www.virustotal.com/api/v3/files
  # Files over 32 MB go to an address made for each one.
  if [ "$(wc -c < "$each")" -gt 32000000 ]; then to=$(vt "$to/upload_url" | json .data); fi
  scan=$(vt -F "file=@$each" "$to" | json .data.id)
  scans+=("$scan")
done

# Links from earlier runs go first, so there is only ever one.
notes=$(gh release view "$tag" --json body --jq .body | tr -d '\r' | sed '/^\*\*VirusTotal scan:\*\*/d')
gh release edit "$tag" --notes "$notes"$'\n\n'"**VirusTotal scan:** $(page "$file")"

say() { echo "$1"; echo "$1" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"; }
# 20 minutes at most for all of them. A free key may ask 4 times a minute, so
# they are asked about one after the other.
next=0
for _ in $(seq 40); do
  sleep "${VT_WAIT:-30}"
  result=$(vt "https://www.virustotal.com/api/v3/analyses/${scans[$next]}") || continue
  [ "$(json .data.attributes.status <<< "$result")" = completed ] || continue
  name=$(basename "${files[$next]}") link=$(page "${files[$next]}")
  found=$(json '.data.attributes.results | to_entries[] | select(.value.category == "malicious" or .value.category == "suspicious") | "- \(.key): \(.value.result)"' <<< "$result")
  if [ -z "$found" ]; then
    say "VirusTotal: nothing found in $name. $link"
  else
    echo "::warning::VirusTotal found something in $name of $tag, see the summary of this run"
    say "VirusTotal found something in $name. Scan it once more before you publish it. $link"
    say ""
    say "$found"
  fi
  say ""
  next=$((next + 1))
  [ "$next" -lt "${#files[@]}" ] || exit 0
done
echo "::error::VirusTotal is not done yet. Do not publish $tag before it is: $(page "${files[$next]}")"
say "VirusTotal is not done yet. Do not publish this before it is: $(page "${files[$next]}")"
exit 1
