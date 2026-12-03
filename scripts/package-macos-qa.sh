#!/usr/bin/env bash
# Internal unsigned QA image; avoid Finder/AppleScript and mounted-image detach.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)/src-tauri/target/release/bundle"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
shopt -s nullglob
apps=("$root"/macos/*.app)
[[ ${#apps[@]} -eq 1 ]] || { echo 'Expected exactly one app bundle' >&2; exit 1; }
app="${apps[0]}"
plutil -lint "$app/Contents/Info.plist"
version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")
arch="$(uname -m)"
ditto "$app" "$stage/$(basename "$app")"
ln -s /Applications "$stage/Applications"
mkdir -p "$root/dmg"
dmg="$root/dmg/CommerceWorkbench-${version}-${arch}-qa.dmg"
hdiutil create -ov -format UDZO -volname 'Commerce Workbench QA' -srcfolder "$stage" "$dmg"
hdiutil verify "$dmg"
test -s "$dmg"
(cd "$root" && shasum -a 256 "dmg/$(basename "$dmg")") > "$root/SHA256SUMS.txt"
(cd "$root" && shasum -a 256 -c SHA256SUMS.txt)
