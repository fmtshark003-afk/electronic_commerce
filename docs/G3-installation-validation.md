# G3/G4/G5 combined candidate installation validation

Candidate base: `work/g5-archive-fault-injection` at `d2afdba97594898476ccf1a407a661a3cb5524d3`  
Combined validation branch: `work/g5-g3-combined-acceptance`

This branch brings the G3 installer smoke tests onto the current G4/G5 application candidate. The earlier G3 3/3 pass was on PR #9's P1.1 candidate at `3d16d570b19db9a18845f0744963de9936c0daa3`; it validates that earlier P1.1 code, but it does not validate the later G4/G5 hardening changes and does not substitute for this combined candidate run.

## Automated validation (GitHub-hosted runners)

### Windows x64
- MSI install, first launch, SQLite database initialization and schema version 7.
- Default workspace and startup log creation.
- MSI uninstall removes the program and preserves user data.
- NSIS install, launch, and uninstall; user data remains intact.
- Installer SHA-256 manifest verification.

### macOS ARM64 / Intel x86_64
- DMG mount, single .app bundle, bundle identifier and executable architecture check.
- Install to /Applications and launch.
- SQLite database initialization and schema version 7.
- Default workspace children (assets, exports, temp) and startup log creation.
- Replace the app bundle, relaunch, uninstall, and verify user data remains.
- DMG verification and SHA-256 manifest.

The CI run must pass all three jobs on the same combined candidate SHA. A G3 pass on a different branch or earlier application SHA is not accepted as evidence for this candidate.

## Real-device acceptance (still required)

| ID | Device | Installer | Required checks |
|---|---|---|---|
| G3-HW-01 | Windows 10/11 x64 | MSI or NSIS | Install, launch, schema v7, custom workspace persistence, Credential Manager round-trip, upgrade, uninstall/data retention |
| G3-HW-02 | Apple Silicon Mac | ARM64 DMG | Gatekeeper behavior, launch, schema v7, custom workspace persistence, Keychain round-trip, replacement, uninstall/data retention |
| G3-HW-03 | Intel Mac | Intel DMG | Gatekeeper behavior, launch, schema v7, custom workspace persistence, Keychain round-trip, replacement, uninstall/data retention |

Record OS build, CPU architecture, installer SHA-256, each result, and redacted logs. Do not capture or share actual secrets.

## Release boundary

- Unsigned/unnotarized QA only; do not publish.
- Real TOP credentials must be entered locally in the app. Never put AppSecret, cookies, tokens, signatures or signed URLs in chat, CI logs, Issues or PRs.
- Installer smoke success does not prove live TOP authentication, review retrieval, CDN media download, or G5 fault-injection coverage.
- Keep all stacked PRs Draft until physical-device, live POC, and security recovery gates are independently complete.


## Latest cumulative candidate evidence

The current cumulative stacked candidate was revalidated by PR #17, CI run #266, at commit `a626422ed9ffca383327e4fe6210cb7f24d39eef`.

All three GitHub-hosted jobs passed on that same commit:

- Windows x64: MSI and NSIS install, launch, SQLite schema initialization, uninstall and user-data retention.
- macOS ARM64: DMG mount/install, launch, architecture check, SQLite schema initialization, app replacement, uninstall and user-data retention.
- macOS Intel x64: DMG mount/install, launch, architecture check, SQLite schema initialization, app replacement, uninstall and user-data retention.

The startup diagnostic records confirmed the app-reported data directory and the `setup_started`, `local_data_initialized`, and `application_started` stages for successful launches.

This closes the cloud-runner installer gate for this candidate only. The real-device acceptance matrix below remains open and must not be marked complete based on GitHub-hosted runner results.

## G6.5 privacy fingerprint migration — schema v7 revalidation pending

G6.2 introduced schema v6 to remove buyer nicknames and avatar URLs from persisted review columns and JSON. G6.5 adds a Rust-backed schema v7 migration that rebuilds legacy review fingerprints from the identity-free review payload. Historical duplicate rows and their media references are preserved; subsequent queries use the canonical sanitized fingerprint.

The immediately preceding PR #20 candidate at SHA `2a7493eef4095e8f36d4c02dd50cc2dabcbe4cbf` passed the Windows x64, macOS ARM64 and macOS Intel CI matrix on schema v6 (PR CI run #449). That evidence does **not** validate the v7 migration. The G6.5 candidate must pass migration/deduplication tests plus the full Windows MSI/NSIS and macOS ARM64/Intel DMG installer matrix, with smoke checks requiring schema version 7, before its cloud-runner gate can be marked passed.
