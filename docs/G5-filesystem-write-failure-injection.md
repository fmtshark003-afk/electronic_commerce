# G5 filesystem write-failure injection

## Scope

These tests exercise the same atomic-write implementation used by media archiving while injecting deterministic I/O failures at two boundaries:

1. **Partial write / simulated ENOSPC:** the temporary file receives a partial payload, then the injected writer returns an I/O error.
2. **Flush / fsync failure:** all bytes are written to the temporary file, then the injected sync operation returns an I/O error.

## Required invariants

- The final destination must never expose a partial payload.
- A failed replacement must leave the previously committed file byte-for-byte intact.
- Temporary files must be removed when a normal error return unwinds the NamedTempFile guard.
- No database asset row is created by the file-store operation; database commit/rollback is tested separately in PR #12.

## Process-crash temporary-file recovery

- Atomic temp files use the private `.ecom-workbench-atomic-*.tmp` naming pattern.
- Startup scans only the app workspace `assets`, `exports`, and `temp` trees, does not follow symlinked directories, and removes only matching files older than 10 minutes.
- The scan is bounded to 10,000 entries and six directory levels; cleanup is best-effort so a cleanup issue cannot prevent the app from opening. A failed cleanup is not marked complete and can be retried on a later initialization.
- Tests cover stale-file removal, fresh/unrelated-file preservation, symlink non-traversal, startup integration, and a child test process that exits without running destructors to leave a real stale temp file for recovery.

## What this does not prove

This is deterministic unit-level fault injection. It does not fill the runner's physical disk, simulate a real filesystem quota, kill the OS process mid-write, simulate power loss, or prove directory-entry durability across sudden power failure. Those remain separate integration/device tests.

## CI

Run the full Windows x64, macOS ARM64 and macOS Intel matrix. Unix-specific filesystem assertions are compiled on macOS; the generic injected-write/sync failure tests run on all platforms.
