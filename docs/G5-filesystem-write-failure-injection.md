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

## What this does not prove

This is deterministic unit-level fault injection. It does not fill the runner's physical disk, simulate a real filesystem quota, kill the OS process mid-write, simulate power loss, or prove directory-entry durability across sudden power failure. Those remain separate integration/device tests.

## CI

Run the full Windows x64, macOS ARM64 and macOS Intel matrix. Unix-specific filesystem assertions are compiled on macOS; the generic injected-write/sync failure tests run on all platforms.
