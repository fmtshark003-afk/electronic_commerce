# Douyin managed Sidecar runtime contract

Status: implementation slice committed on work/g5-g6-douyin-sidecar-supervisor. The supervisor and Tauri login/check commands are implemented, but the runtime payload is **not yet bundled**. The UI must continue to show the runtime as unavailable until a complete, release-matched payload is installed.

## Runtime layout

The Tauri host resolves the runtime only beneath:

    resource_dir/sidecars/social-auto-upload/

Expected contents:

- runtime-manifest.json
- A private, pinned Python runtime (3.12.x)
- The pinned social-auto-upload checkout/install environment
- The installed sau CLI entry point
- The matching Patchright Chromium browser payload

The application does not search the user's PATH for Python, sau, Chromium, Chrome, or Patchright. Missing or invalid files cause an unavailable state; there is no global-executable fallback.

## Manifest schema v1

The manifest uses camelCase JSON fields:

\`\`\`json
{
  "schemaVersion": 1,
  "adapter": "social-auto-upload",
  "upstreamCommit": "ea113097bd14956975129f0008ecccd221d02218",
  "pythonVersion": "3.12.x",
  "browserVersion": "Patchright Chromium <release>",
  "pythonExecutable": "python/python.exe",
  "cliExecutable": "venv/Scripts/sau.exe",
  "adapterWorkingDirectory": "adapter",
  "browserRoot": "browser",
  "browserExecutable": "browser/chromium/chrome.exe",
  "sha256": {
    "python/python.exe": "<64 lowercase hex characters>",
    "venv/Scripts/sau.exe": "<64 lowercase hex characters>",
    "browser/chromium/chrome.exe": "<64 lowercase hex characters>"
  }
}
\`\`\`

This is a schema example, not a distributable manifest. Each target architecture must provide its own exact relative paths and real SHA-256 values. macOS must point to the actual executable inside the bundled Chromium app payload. The runtime builder must generate the manifest only after the payload is finalized.

The supervisor validates:

1. The runtime root and every referenced path are real directories/files, not symlinks.
2. Relative paths contain no absolute path, parent traversal, drive prefix, or backslash path ambiguity.
3. Canonical paths remain under the app-managed runtime root.
4. The upstream commit matches the pinned revision.
5. Python, CLI and browser executable hashes match the manifest.
6. The browser executable is inside the declared browser root.

The manifest's hashes provide integrity checking against accidental or partial payload changes; they are not a cryptographic signature. The final installer signature, notarization, payload SBOM, dependency lock hashes and third-party notices remain separate release gates.

## Process contract

Only two operations are currently exposed:

- Login: sau douyin login --account default --headed
- Read-only check: sau douyin check --account default

The account alias is a local directory label. The upstream account name remains the constant default because the generated conf.py redirects BASE_DIR to that account's isolated session root.

The child process receives an empty inherited environment plus a strict allowlist: private HOME/USERPROFILE/APPDATA/TEMP directories, the session config overlay, UTF-8 Python settings, the pinned browser path, the runtime's own executable directories and required OS system directories. No cookie, password, token, or browser profile content is returned to the frontend.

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
- A cancelled or timed-out publish must never be automatically retried. Publishing is not yet implemented.

## Acceptance still required

- Build and include exact managed Python, adapter venv and Patchright Chromium payload for Windows x64, macOS ARM64 and macOS Intel.
- Add the resource mapping to Tauri packaging and generate release-matched manifests.
- Pass Rust fmt, Clippy and unit tests on all three CI targets.
- Add/verify Windows process-tree termination using a job object or equivalent robust mechanism; Unix process-group handling is covered by the current implementation.
- Verify the login UI, user-visible browser flow, QR/manual interaction, cancellation, timeout, app shutdown and secret-redaction on real Windows.
- Verify a real account's read-only status check without exposing session data.
- Keep XHS fail-closed and keep all publishing controls disabled until separate confirmation and platform-side verification gates are accepted.
