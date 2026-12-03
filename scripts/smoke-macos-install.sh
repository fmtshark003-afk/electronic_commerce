#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
bundle_root="$repo_root/src-tauri/target/release/bundle"
shopt -s nullglob
set -- "$bundle_root"/dmg/*.dmg
if [ "$#" -ne 1 ]; then echo "Expected exactly one QA DMG; found $#" >&2; exit 1; fi
dmg="$1"

runner_arch="$(uname -m)"
case "$runner_arch" in arm64) expected_arch="arm64" ;; x86_64) expected_arch="x86_64" ;; *) echo "Unsupported architecture: $runner_arch" >&2; exit 1 ;; esac
mountpoint="$(mktemp -d)"
app_install_path=""
installed_by_test=0
mounted=0
cleanup() {
  if [[ "$installed_by_test" -eq 1 && -n "$app_install_path" && -d "$app_install_path" ]]; then sudo rm -rf "$app_install_path"; fi
  if [[ "$mounted" -eq 1 ]]; then hdiutil detach -quiet "$mountpoint" || true; fi
  rmdir "$mountpoint" 2>/dev/null || true
}
trap cleanup EXIT

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mountpoint" "$dmg"
mounted=1
set -- "$mountpoint"/*.app
if [ "$#" -ne 1 ]; then echo "Expected exactly one .app bundle in DMG; found $#" >&2; exit 1; fi
source_app="$1"
app_name="$(basename "$source_app")"
app_install_path="/Applications/$app_name"
if [[ -e "$app_install_path" ]]; then echo "Unexpected pre-existing app: $app_install_path" >&2; exit 1; fi
sudo ditto "$source_app" "$app_install_path"
installed_by_test=1

plist="$app_install_path/Contents/Info.plist"
plutil -lint "$plist"
bundle_id=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")
if [[ "$bundle_id" != "com.electroniccommerce.workbench" ]]; then echo "Unexpected bundle identifier: $bundle_id" >&2; exit 1; fi
executable_name=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")
executable="$app_install_path/Contents/MacOS/$executable_name"
if [[ ! -x "$executable" ]]; then echo "App executable missing: $executable" >&2; exit 1; fi
architectures="$(lipo -archs "$executable")"
if [[ " $architectures " != *" $expected_arch "* ]]; then echo "Architecture mismatch: runner=$expected_arch app=$architectures" >&2; exit 1; fi

app_data_dir="$HOME/Library/Application Support/com.electroniccommerce.workbench"
database_path="$app_data_dir/database/workbench.sqlite"
workspace_dir="$app_data_dir/workspace"
sentinel_path="$workspace_dir/g3-install-smoke-persistence.txt"
sentinel_value="G3-PERSISTENCE-CHECK-20261203"
launch_log="$RUNNER_TEMP/electronic-commerce-app-launch.log"
if [[ -e "$app_data_dir" ]]; then rm -rf "$app_data_dir"; fi

launch_and_assert() {
  label="$1"
  echo "Launching $label: $executable"
  "$executable" >"$launch_log" 2>&1 &
  app_pid=$!
  sleep 8
  if ! kill -0 "$app_pid" 2>/dev/null; then wait "$app_pid" || true; cat "$launch_log" || true; echo "$label exited early" >&2; return 1; fi
  if [[ ! -s "$database_path" ]]; then cat "$launch_log" || true; echo "SQLite database was not created" >&2; kill -TERM "$app_pid" 2>/dev/null || true; wait "$app_pid" || true; return 1; fi
  if [[ ! -d "$workspace_dir" ]]; then echo "Default workspace was not created" >&2; kill -TERM "$app_pid" 2>/dev/null || true; wait "$app_pid" || true; return 1; fi
  if ! grep -R -q '"event"[[:space:]]*:[[:space:]]*"application_started"' "$app_data_dir/logs"; then cat "$launch_log" || true; echo "Startup event missing from log" >&2; kill -TERM "$app_pid" 2>/dev/null || true; wait "$app_pid" || true; return 1; fi
  kill -TERM "$app_pid" 2>/dev/null || true
  for _ in {1..10}; do if ! kill -0 "$app_pid" 2>/dev/null; then break; fi; sleep 1; done
  if kill -0 "$app_pid" 2>/dev/null; then kill -KILL "$app_pid" 2>/dev/null || true; fi
  wait "$app_pid" 2>/dev/null || true
}

launch_and_assert "DMG-installed application"
printf '%s' "$sentinel_value" > "$sentinel_path"
sudo rm -rf "$app_install_path"
installed_by_test=0
if [[ ! -f "$sentinel_path" ]]; then echo "Removing app bundle removed workspace data" >&2; exit 1; fi
sudo ditto "$source_app" "$app_install_path"
installed_by_test=1
launch_and_assert "reinstalled application"

sudo rm -rf "$app_install_path"
installed_by_test=0
if [[ -e "$app_install_path" ]]; then echo "App bundle was not removed" >&2; exit 1; fi
if [[ ! -f "$database_path" || ! -f "$sentinel_path" ]]; then echo "Uninstall removed application or workspace data" >&2; exit 1; fi
if [[ "$(cat "$sentinel_path")" != "$sentinel_value" ]]; then echo "Workspace sentinel changed unexpectedly" >&2; exit 1; fi
echo "PASS: DMG mount/install, launch, architecture, SQLite initialization, app replacement, uninstall and user-data retention."
