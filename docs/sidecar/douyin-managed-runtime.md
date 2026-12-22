# Douyin managed Sidecar runtime contract

Status: the Rust supervisor and account login/check UI are implemented. The release build now creates a target-specific, relocatable runtime payload before Tauri packaging. Publishing is deliberately disabled.

## Runtime layout

The Tauri host resolves the runtime only beneath:

    resource_dir/sidecars/social-auto-upload/

Expected contents:

- runtime-manifest.json
- A private, relocatable Python 3.12.10 distribution
- The pinned social-auto-upload source modules
- A target-specific site-packages directory populated from the pinned upstream uv.lock
- The matching Patchright Chromium browser payload (without Patchright's separate FFmpeg download, which is not approved for the closed-source installer)
- Chromium `LICENSE` for the exact browser version and a complete `LICENSES.chromium.html` rendered from the bundled browser's own `chrome://credits` page, stored under `third-party-notices/chromium/`

The application does not search the user's PATH for Python, sau, Chromium, Chrome, or Patchright. Missing or invalid files cause an unavailable state; there is no global-executable fallback.

## Build and package

The release CI build runs:

    python scripts/build_social_auto_upload_runtime.py

The builder:

1. Fetches exactly `dreammis/social-auto-upload@ea113097bd14956975129f0008ecccd221d02218`.
2. Uses the single lock artifact produced by a dedicated Ubuntu CI job with pinned uv 0.13.13; local builds can resolve the lock when that artifact is not supplied.
3. Verifies the lock SHA-256 against `upstream-locks/social-auto-upload.uv.lock.sha256` before exporting or installing any dependency.
3. Copies the exact Python 3.12.10 distribution into the Windows payload from the pinned CI interpreter; macOS uses uv 0.13.13 to install the relocatable python-build-standalone distribution.
4. Exports the locked non-development dependencies and installs them into the target-specific site-packages directory.
5. Copies the upstream CLI modules without its Git metadata, tests, docs or developer environment.
6. Installs the target-specific Patchright Chromium payload and removes its separate LGPL FFmpeg download. It fetches the root `LICENSE` from the exact Chromium source tag corresponding to the bundled browser version, then opens that same bundled browser's `chrome://credits` page and saves the full generated credits HTML. The builder validates both notices; it does not silently omit or substitute them.
7. Runs the actual bundled Python module, CLI help and a headless Chromium page smoke test; verifies no FFmpeg executable remains.
8. Generates runtime-manifest.json only after the payload is complete, including SHA-256 values for the Python and Chromium executables.

The Tauri bundle maps `src-tauri/resources/sidecars/social-auto-upload/` to `resource_dir/sidecars/social-auto-upload/`. Windows x64, macOS ARM64 and macOS Intel each build their own native payload; runtimes are not cross-copied between architectures.

## Manifest schema v2

The manifest uses camelCase JSON fields:

```json
{
  "schemaVersion": 2,
  "adapter": "social-auto-upload",
  "upstreamCommit": "ea113097bd14956975129f0008ecccd221d02218",
  "pythonVersion": "3.12.10",
  "browserVersion": "Chromium <target build>",
  "pythonExecutable": "python/python.exe",
  "sitePackages": "site-packages",
  "adapterWorkingDirectory": "adapter",
  "browserRoot": "browser",
  "browserExecutable": "browser/chromium/chrome.exe",
  "sha256": {
    "python/python.exe": "<64 lowercase hex characters>",
    "browser/chromium/chrome.exe": "<64 lowercase hex characters>"
  }
}
```

Paths vary by operating system. macOS uses the actual Python executable under the copied Python distribution and the Chromium executable inside the bundled Chromium.app. The builder records exact relative paths and hashes; the example above is illustrative, not a distributable manifest.

The supervisor validates:

1. The runtime root and every referenced path are real directories/files, not symlinks.
2. Relative paths contain no absolute path, parent traversal, drive prefix, or backslash path ambiguity.
3. Canonical paths remain under the app-managed runtime root.
4. The upstream commit and manifest schema v2 match the pinned revision.
5. Python and bundled Chromium executable hashes match the manifest.
6. The browser executable is inside the declared browser root and its probed version exactly matches the manifest.
7. The process environment points Patchright/Playwright at the bundled browser root; no system Chrome/Edge fallback is used.

The manifest hashes detect accidental or partial payload changes; they are not a cryptographic signature. Installer signing/notarization and the complete payload SBOM remain separate release gates.

## Process contract

The supervisor starts the bundled interpreter directly, not the generated `sau` console-script stub:

- Login: `python -m sau_cli douyin login --account default --headed`
- Read-only check: `python -m sau_cli douyin check --account default`

This avoids a virtualenv console-script shebang or Windows launcher embedding a build-machine path. The process receives an allowlisted environment. `PYTHONPATH` is assembled in this order:

1. The selected account's private config overlay.
2. The bundled site-packages directory.
3. The bundled upstream adapter working directory.

The account alias is a local directory label. The upstream account name remains the constant default because the generated conf.py redirects BASE_DIR to that account's isolated session root.

The child process receives private HOME/USERPROFILE/APPDATA/TEMP directories, the session config overlay, UTF-8 Python settings, the pinned browser path, the runtime's own executable directories and required OS system directories. No cookie, password, token, or browser profile content is returned to the frontend.

Login is always user-initiated and uses a visible browser. A successful CLI exit only means the login flow ended; the UI must then run the read-only check. The upstream check prints valid or invalid, but the pinned upstream implementation catches browser/network exceptions and returns False for them too. Therefore:

- valid is the only positive authenticated result.
- A missing local cookie file is reported as not authenticated without a network request.
- invalid with an existing cookie file is reported as unknown, not definitely logged out.
- Any other exit/output combination is unknown or failed.

No publish command is exposed in this implementation slice. A future publish operation requires an explicit confirmation token bound to the exact media and metadata, plus platform-side result verification; CLI exit code alone must never mean published.

## Process safety

- No shell interpolation; executable and arguments are separate.
- Only one adapter task may run at a time in this initial supervisor.
- Stdout/stderr are drained concurrently and bounded to 16 KiB; long lines are capped.
- Cookie/authorization/token/password lines, private session paths, email/phone-like identifiers and URL query strings are redacted before output reaches the UI.
- Login and check have independent hard timeouts.
- Cancellation, timeout and application-state drop terminate the spawned process tree.
- Windows process-tree termination still needs a real Job Object implementation/acceptance; the current fallback is not the final release gate.

## Acceptance still required

- The installer smoke scripts must locate the resource payload from the installed Windows executable directory and macOS `.app/Contents/Resources`, then run the bundled Python CLI and Chromium verifier without relying on system Python/Node/Java.
- Run the packaged app on a clean Windows x64 machine and both macOS architectures, with no system Python, Node or Java installed.
- Complete visible user-initiated Douyin login and explicit read-only account check on real accounts; do not use CI mock accounts for this gate.
- Verify cancellation, timeout, app shutdown and secret redaction on real Windows.
- Keep Xiaohongshu fail-closed until its separate signing-service boundary is reviewed and accepted.
- Keep publishing controls disabled until platform-side final-result verification and duplicate-submission protection are implemented and accepted.
- Complete payload SBOM, license review, installer signing and macOS notarization before public sale.
