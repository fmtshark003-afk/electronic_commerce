# Third-party notices

This directory preserves upstream license and notice texts that must be retained when the corresponding component is included in a distribution.

## social-auto-upload

Pinned upstream: `dreammis/social-auto-upload@ea113097bd14956975129f0008ecccd221d02218`

- `social-auto-upload/LICENSE`: upstream MIT license.
- `social-auto-upload/BAOYU-LICENSE`: MIT license for the baoyu-md article renderer.
- `social-auto-upload/DOOCS-LICENSE`: WTFPL license for code adapted from doocs/md.
- `social-auto-upload/NOTICE.md`: attribution and origin notice.

All four files must be copied unchanged into the installer or its bundled third-party notices.

## Rust dependencies

The current Tauri dependency graph includes five MPL-2.0 crates: `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`, and `selectors`. The full MPL-2.0 license text is preserved as `MPL-2.0.txt`. Python runtime dependencies also use PSF-2.0; its text is preserved as `PSF-2.0.txt`. The build pipeline also generates `rust-third-party-licenses.html` from the locked Cargo graph, including all accepted Rust dependency license texts and the packages using them.

The proprietary host crate is not assigned an open-source license. It is marked `publish = false` and excluded from third-party license acceptance checks as a private workspace package.

## Douyin downloader — reference only, not approved for redistribution yet

Pinned upstream: `jiji262/douyin-downloader@d3a7562b0eb464d32f6edc2f94055ae08bc74dae`

- `douyin-downloader/LICENSE`: upstream MIT license.
- The upstream dependency graph includes `imageio-ffmpeg==0.8.1`; its Python wrapper declares BSD-2-Clause, but its bundled FFmpeg binaries were measured as GPL on Windows x64, macOS Intel and macOS ARM64.
- The graph also includes `gmssl==3.2.2`; PyPI declares only generic BSD and the installed package provides no license text. Its exact BSD variant is not accepted without primary evidence.
- `pycryptodomex==3.24.2` is recorded as BSD-2-Clause plus Unlicense/public-domain code; its upstream `LICENSE.rst` is preserved as `douyin-downloader/PYCRYPTODOMEX-LICENSE.rst`.
- Do not include the downloader or its FFmpeg binary in a proprietary installer until the GPL binary is removed/replaced and the full dependency graph is re-audited.

## Release rule

Do not delete, rename, or overwrite these notices when cleaning upstream branding or source-control metadata. A source project's top-level MIT license does not override the licenses of nested components or bundled executables. The final installer must include the generated Rust license report, the Python license reports, npm notices, Chromium notices if bundled, and any other license materials identified by the final SBOM.
