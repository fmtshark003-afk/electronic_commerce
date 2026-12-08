# G3 — Third-party license and SBOM inventory

Date: 2026-12-08  
Status: **IN PROGRESS — R5 candidate blocked; not part of the integrated desktop payload**

## Scope and pinned source revisions

| Component | Pinned source | Declared project license | Lock / inventory source |
|---|---|---|---|
| Desktop host | Current work branch | Host project license is not inferred from dependency licenses | `package-lock.json`, `src-tauri/Cargo.lock` |
| social-auto-upload | `dreammis/social-auto-upload@ea113097bd14956975129f0008ecccd221d02218` | MIT | Upstream `uv.lock`, nested `utils/article_renderer/package-lock.json` |
| douyin-downloader (R5 candidate only) | `jiji262/douyin-downloader@d3a7562b0eb464d32f6edc2f94055ae08bc74dae` | Project MIT; dependency gate blocked | Manual R5 candidate gate; not integrated into the desktop payload |
| imageio-ffmpeg (R5 candidate only) | `0.8.1` in the pinned downloader dependency graph | PyPI metadata says generic BSD; exact package/binary evidence is separate | The wheel carries a platform-specific FFmpeg executable; candidate gate is separate from product SBOM |

The product supply-chain workflow creates CycloneDX JSON SBOMs for the desktop host and the integrated social-auto-upload adapter, captures their Python license texts and runs an evidence-based SPDX audit, audits npm lock metadata, and runs cargo-deny plus cargo-about against the Rust dependency graph. The unintegrated R5 downloader candidate is deliberately excluded from this product payload audit and has its own manual-only workflow (`r5-downloader-license-gate.yml`) so its known blockers remain visible without being misreported as shipped dependencies. The Python runtime graph includes PSF-2.0 packages and certifi under MPL-2.0; both license texts are preserved in third-party notices. The pinned social-auto-upload lock is regenerated with uv 0.13.13 and checked against SHA-256 `7932b5157a261bae691ac561748dedfd063df2d55d6f3a6bb876a927f2f0c626`; the upstream lock in its source commit is stale under that pinned resolver. It pins Syft 1.57.2, cargo-deny 0.22.3, pip-licenses 6.0.1, and uv 0.13.13.

## social-auto-upload notices that must ship if its renderer is distributed

The pinned upstream source is MIT-licensed. Its nested article renderer has additional notices:

- `utils/article_renderer/BAOYU-LICENSE` — MIT license for the baoyu-md component.
- `utils/article_renderer/DOOCS-LICENSE` — WTFPL license for adapted doocs/md code.
- `utils/article_renderer/NOTICE.md` — explains the source and attribution relationship.

The npm lock file does not declare a license string for `baoyu-md@0.1.1`; the inventory therefore applies a documented clarification based on the two upstream license files. Do not remove or rewrite these notices during packaging.

The nested renderer lock also contains `slick@1.12.2`, whose lock metadata declares MIT with a Mootools license URL. This is recorded as MIT in the npm clarification report.

## Critical finding: imageio-ffmpeg is not just a BSD Python wrapper

The pinned downloader's Python project depends on `imageio-ffmpeg`. The Python package itself declares BSD-2-Clause, but its platform wheels contain an FFmpeg executable. The R5 downloader dependency graph also includes `gmssl==3.2.2`. PyPI labels it only as generic `BSD`, while the available package metadata and candidate repository copies do not provide consistent, release-matched license evidence. No exact BSD-2-Clause/BSD-3-Clause license text has been accepted for that release; this remains an unresolved R5 blocker. The wrapper's own source manifest at `imageio/imageio-ffmpeg@26277bb102b64c42d939c3a550301edbe2c81921` identifies these sources:

| Target | FFmpeg binary source in imageio-ffmpeg 0.8.1 | Current status |
|---|---|---|
| Windows x64 | GyanD/codexffmpeg 9.0.2 essentials build | **Observed GPLv3 — blocked for the closed-source installer** |
| macOS Intel | evermeet.cx FFmpeg 9.0.2 | **Observed GPLv3 — blocked for the closed-source installer** |
| macOS ARM64 | osxexperts.net FFmpeg 9.0 | **Observed GPLv2-or-later — blocked for the closed-source installer** |
| Linux x64 / ARM64 | BtbN GPL builds | GPL; not a target desktop platform |
| Windows ARM64 | BtbN GPL build | GPL; not a target desktop platform |

Evidence:
- imageio-ffmpeg pinned binary manifest: https://github.com/imageio/imageio-ffmpeg/blob/26277bb102b64c42d939c3a550301edbe2c81921/tools/ffmpeg-sources.json
- imageio-ffmpeg source documentation: https://github.com/imageio/imageio-ffmpeg/tree/26277bb102b64c42d939c3a550301edbe2c81921
- Gyan's FFmpeg build page states that its static Windows builds are GPLv3: https://www.gyan.dev/ffmpeg/builds/
- PyPI confirms that the imageio-ffmpeg platform wheels contain the FFmpeg executable: https://pypi.org/project/imageio-ffmpeg/0.8.1/

The Windows x64, macOS Intel and macOS ARM64 `imageio-ffmpeg` target binaries were executed in CI. Their actual `ffmpeg -L` and `ffmpeg -buildconf` output confirms GPL licensing on all three platforms. A permissive Python wrapper license does not change the license of the bundled FFmpeg executable. The R5 evidence is retained in the manual `r5-downloader-license-gate` artifacts. A separate LGPL-only FFmpeg candidate passed technical execution and AAC/M4A smoke tests on all three platforms, but LGPL remains excluded by the current closed-source product policy and is not approved for distribution.

### Required remediation

1. Do not bundle the current imageio-ffmpeg binary in a proprietary installer.
2. Keep transcription/audio extraction out of the default downloadable feature set until a compliant runtime is selected.
3. Preferred path: remove imageio-ffmpeg from the downloader's default dependency set and make FFmpeg a user-provided/system executable for the optional transcription feature, or build and verify a separate LGPL-only FFmpeg runtime with corresponding source and notice materials.
4. Verify the exact license for `gmssl==3.2.2` from the release's own license text. If the exact SPDX license cannot be evidenced, replace the package with a clearly licensed SM3 implementation and add known-vector regression tests before shipping.
4. Re-run the platform license matrix after the change. Do not mark G3 complete based on the Python package metadata alone.

## Chromium / Patchright

The social-auto-upload adapter installs Chromium through Patchright for browser login. The SBOM workflow inventories the downloaded browser payload. Before shipping Chromium inside an installer, copy its `LICENSE` and `LICENSES.chromium.html` third-party notice bundle into the product's third-party notices directory and retain the browser version and download provenance.

## Policy

- Unknown, GPL, AGPL, LGPL, SSPL, EUPL, CDDL, or proprietary licenses are not accepted into the closed-source installer.
- MPL-2.0 is allowed only as an unmodified weak-copyleft dependency with its full license text and package notices preserved. The Python inventory currently identifies `certifi` as MPL-2.0; its license text is covered by `third-party-notices/MPL-2.0.txt`.
- Build-only dependencies are inventoried separately from runtime dependencies. Their presence in a developer lock file does not mean they are shipped in the installer.
- Dual-license expressions are reviewed as expressions; a permissive choice must be documented rather than inferred from a package name.
- Preserve original license and NOTICE files. Do not remove upstream attribution when removing source-control branding.
- The Rust dependency graph contains the following MPL-2.0 crates through Tauri's DOM/CSS parsing stack: `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`, and `selectors`. MPL-2.0 is approved as a weak-copyleft dependency only with its license text preserved and no local modifications to those covered files. The desktop crate is marked `publish = false`; this does not assign an open-source license to the proprietary host application.

The CI inventory is evidence, not a substitute for legal review of the final installer payload.

## G3 exit criteria

- [ ] Desktop, Python, Rust, npm and Chromium payloads included in the actual installer have separate, reproducible SBOM evidence. R5 remains excluded until its separate candidate gate passes.
- [ ] No unknown or prohibited license remains in the shipped runtime payload.
- [ ] All required LICENSE, NOTICE and corresponding-source materials are included in the distribution.
- [ ] FFmpeg target binaries are either removed, replaced with a compliant build, or the product licensing model is explicitly changed and approved.
- [ ] Windows x64, macOS Intel and macOS ARM64 license matrix passes.
