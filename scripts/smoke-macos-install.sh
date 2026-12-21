#!/usr/bin/env bash
set -euo pipefail
if [[ "${GITHUB_ACTIONS:-}" != true || "${RUNNER_ENVIRONMENT:-}" != github-hosted ]]; then
  echo "Installer smoke is restricted to disposable GitHub-hosted runners." >&2
  exit 1
fi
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
runtime_root="$app_install_path/Contents/Resources/sidecars/social-auto-upload"
python "$repo_root/scripts/verify_bundled_social_auto_upload_runtime.py" --runtime-root "$runtime_root"

app_data_dir="$HOME/Library/Application Support/com.electroniccommerce.workbench"
database_path="$app_data_dir/database/workbench.sqlite"
workspace_dir="$app_data_dir/workspace"
sentinel_path="$workspace_dir/g3-install-smoke-persistence.txt"
sentinel_value="G3-PERSISTENCE-CHECK-20261203"
launch_log="$RUNNER_TEMP/electronic-commerce-app-launch.log"
if [[ -e "$app_data_dir" ]]; then echo "Unexpected existing application data; refusing deletion." >&2; exit 1; fi
startup_counter="$repo_root/scripts/smoke_startup_events.py"
log_dir="$app_data_dir/logs"

launch_and_assert() {
  label="$1"
  echo "Launching $label: $executable"
  local baseline frontend_baseline current frontend_current initialized app_pid diagnostic_path resolved_app_data_dir diagnostic_summary
  baseline="$(python "$startup_counter" "$log_dir" application_started)"
  frontend_baseline="$(python "$startup_counter" "$log_dir" frontend_ready)"
  diagnostic_path="$RUNNER_TEMP/electronic-commerce-startup-${label// /-}-$$.jsonl"
  ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS="$diagnostic_path" "$executable" >"$launch_log" 2>&1 &
  app_pid=$!
  initialized=0
  for _ in {1..30}; do
    if ! kill -0 "$app_pid" 2>/dev/null; then
      wait "$app_pid" || true
      tail -n 40 "$launch_log" 2>/dev/null || true
      echo "$label exited before local data initialization (PID $app_pid)" >&2
      return 1
    fi
    if [[ -f "$diagnostic_path" ]]; then
      resolved_app_data_dir="$(python - "$diagnostic_path" <<'PY' 2>/dev/null || true
import json
import sys

resolved = ""
try:
    with open(sys.argv[1], encoding="utf-8") as stream:
        for line in stream:
            record = json.loads(line)
            if record.get("stage") == "local_data_initialized" and isinstance(record.get("detail"), str):
                resolved = record["detail"]
except (OSError, ValueError):
    pass
print(resolved)
PY
)"
      if [[ -n "$resolved_app_data_dir" ]]; then
        app_data_dir="$resolved_app_data_dir"
        database_path="$app_data_dir/database/workbench.sqlite"
        workspace_dir="$app_data_dir/workspace"
        sentinel_path="$workspace_dir/g3-install-smoke-persistence.txt"
        log_dir="$app_data_dir/logs"
      fi
    fi
    if [[ -s "$database_path" ]] && current="$(python "$startup_counter" "$log_dir" application_started)" && [[ "$current" -gt "$baseline" ]] && frontend_current="$(python "$startup_counter" "$log_dir" frontend_ready)" && [[ "$frontend_current" -gt "$frontend_baseline" ]]; then
      if kill -0 "$app_pid" 2>/dev/null; then initialized=1; break; fi
    fi
    sleep 1
  done
  if [[ "$initialized" -ne 1 ]]; then
    echo "No mounted packaged Vue frontend (frontend_ready IPC), successful startup event and database within 30 seconds: $database_path" >&2
    echo "HOME=$HOME; expected app-data directory=$app_data_dir" >&2
    ps -p "$app_pid" -o pid=,comm=,etime=,state= || true
    ls -la "$app_data_dir" "$app_data_dir/database" 2>/dev/null || true
    tail -n 60 "$launch_log" 2>/dev/null || true
    if [[ -f "$diagnostic_path" ]]; then
      echo "Startup diagnostics:" >&2
      cat "$diagnostic_path" >&2
    else
      echo "No startup diagnostic file was created; setup hook may not have run." >&2
    fi
    kill -TERM "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
    return 1
  fi

  diagnostic_summary=""
  for _ in {1..50}; do
    if diagnostic_summary="$(python - "$diagnostic_path" "$app_data_dir" <<'PY' 2>/dev/null
import json
import pathlib
import sys

records = []
with open(sys.argv[1], encoding="utf-8") as stream:
    for line in stream:
        records.append(json.loads(line))
stages = [record.get("stage") for record in records]
required = {"setup_started", "local_data_initialized", "application_started", "frontend_ready"}
missing = sorted(required.difference(stages))
if missing:
    raise SystemExit("missing startup diagnostic stages: " + ", ".join(missing))
resolved = next(
    (record.get("detail") for record in reversed(records)
     if record.get("stage") == "local_data_initialized" and isinstance(record.get("detail"), str)),
    None,
)
if not resolved:
    raise SystemExit("app did not report its resolved app-data directory")
if pathlib.Path(resolved).resolve() != pathlib.Path(sys.argv[2]).resolve():
    raise SystemExit("resolved app-data directory differs from the validated database path")
print("Resolved app-data directory: " + resolved)
print("Startup diagnostic stages: " + ", ".join(str(stage) for stage in stages))
PY
)"; then
      break
    fi
    sleep 0.1
  done
  if [[ -z "$diagnostic_summary" ]]; then
    echo "$label startup diagnostics did not confirm the validated data directory" >&2
    cat "$diagnostic_path" >&2 2>/dev/null || true
    kill -TERM "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
    return 1
  fi
  echo "$diagnostic_summary"

  # Stop the app and wait for SQLite handles to close before inspecting
  # the database file. This keeps the smoke test independent of OS file-sharing
  # semantics and avoids racing a live SQLite connection.
  kill -TERM "$app_pid" 2>/dev/null || true
  for _ in {1..10}; do if ! kill -0 "$app_pid" 2>/dev/null; then break; fi; sleep 1; done
  if kill -0 "$app_pid" 2>/dev/null; then kill -KILL "$app_pid" 2>/dev/null || true; fi
  wait "$app_pid" 2>/dev/null || true

  sqlite_header="$(od -An -tx1 -N16 "$database_path" | tr -d ' \n')"
  if [[ "$sqlite_header" != "53514c69746520666f726d6174203300" ]]; then
    echo "SQLite database header is invalid: $database_path" >&2
    return 1
  fi
  schema_version="$(python -c 'import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(c.execute("SELECT COALESCE(MAX(version),0) FROM schema_migrations").fetchone()[0])' "$database_path")"
  if [[ "$schema_version" != "7" ]]; then
    echo "Expected SQLite schema version 7; got '$schema_version'" >&2
    return 1
  fi
  if [[ ! -d "$workspace_dir" ]]; then
    echo "Default workspace was not created: $workspace_dir" >&2
    return 1
  fi
  for child in assets exports temp; do
    if [[ ! -d "$workspace_dir/$child" ]]; then
      echo "Default workspace child directory was not created: $workspace_dir/$child" >&2
      kill -TERM "$app_pid" 2>/dev/null || true
      wait "$app_pid" 2>/dev/null || true
      return 1
    fi
  done
  current="$(python "$startup_counter" "$log_dir" application_started)"
  if [[ "$current" -le "$baseline" ]]; then
    tail -n 60 "$launch_log" 2>/dev/null || true
    echo "Fresh startup event missing from log" >&2
    return 1
  fi
  frontend_current="$(python "$startup_counter" "$log_dir" frontend_ready)"
  if [[ "$frontend_current" -le "$frontend_baseline" ]]; then
    tail -n 60 "$launch_log" 2>/dev/null || true
    echo "Packaged Vue frontend did not report frontend_ready through Tauri IPC" >&2
    return 1
  fi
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
