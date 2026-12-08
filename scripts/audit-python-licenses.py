#!/usr/bin/env python3
"""Audit pip-licenses v6 JSON using SPDX expressions and evidence-backed clarifications."""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ALLOWED = {
    "0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0",
    "CC0-1.0", "ISC", "MIT", "MIT-0", "MPL-2.0", "PSF-2.0",
    "Python-2.0", "Unlicense", "WTFPL", "Zlib",
}
NOTICE_REQUIRED = {"MPL-2.0", "CC0-1.0", "Python-2.0", "WTFPL"}
FORBIDDEN = {
    "AGPL-1.0", "AGPL-3.0", "CDDL-1.0", "CDDL-1.1", "EPL-1.0",
    "EPL-2.0", "EUPL-1.1", "EUPL-1.2", "GPL-1.0", "GPL-2.0",
    "GPL-3.0", "LGPL-2.0", "LGPL-2.1", "LGPL-3.0", "SSPL-1.0",
}
CLARIFICATIONS = {
    "loguru@0.7.3": ("MIT", "Upstream Delgan/loguru 0.7.3 LICENSE file"),
    "pycryptodomex@3.24.2": ("BSD-2-Clause AND Unlicense", "Upstream PyCryptodome LICENSE.rst: public-domain PyCrypto code plus BSD 2-Clause direct contributions"),
    "opencv-python@4.13.0.92": ("MIT AND Apache-2.0", "Wheel contains MIT wrapper license and Apache-2.0 OpenCV license text"),
    "qrcode@8.2": ("BSD-3-Clause", "Upstream lincolnloop/python-qrcode v8.2 LICENSE file"),
    "segno@1.6.6": ("BSD-3-Clause", "pip-licenses bundled BSD 3-Clause license text"),
    "social-auto-upload@0.1.0": ("MIT", "Pinned upstream social-auto-upload LICENSE file"),
    "tinycss2@1.5.1": ("BSD-3-Clause", "pip-licenses bundled BSD 3-Clause license text"),
    "webencodings@0.6.1": ("BSD-3-Clause", "pip-licenses bundled BSD 3-Clause license text"),
}

ALIASES = {
    "Apache 2.0": "Apache-2.0",
    "Apache License 2.0": "Apache-2.0",
    "MIT License": "MIT",
    "Mozilla Public License 2.0 (MPL 2.0)": "MPL-2.0",
    "Python Software Foundation License": "PSF-2.0",
    "PSF License": "PSF-2.0",
}

def normalize_license(value: str) -> str:
    value = value.strip()
    return ALIASES.get(value, value)

def parse_expression(value: str) -> list[str]:
    cleaned = re.sub(r"\([^)]*https?://[^)]*\)", "", value)
    cleaned = cleaned.replace("(", " ").replace(")", " ").strip()
    tokens = re.split(r"\s+(?:AND|OR|WITH)\s+", cleaned, flags=re.IGNORECASE)
    return [normalize_license(token) for token in tokens if token.strip()]

def select_license(package: dict) -> tuple[str | None, str]:
    name = package.get("Name", "")
    version = package.get("Version", "")
    key = f"{name}@{version}"
    if key in CLARIFICATIONS:
        expression, evidence = CLARIFICATIONS[key]
        return expression, evidence

    expression = package.get("License-Expression")
    if expression and expression != "UNKNOWN":
        return expression, "pip-licenses License-Expression metadata"

    metadata = package.get("License-Metadata")
    if metadata and metadata != "UNKNOWN":
        return normalize_license(metadata), "pip-licenses License-Metadata"

    classifier = package.get("License-Classifier") or ""
    mapped = [ALIASES[item.strip()] for item in classifier.split(";") if item.strip() in ALIASES]
    if mapped and len(mapped) == 1 and "Other/Proprietary License" not in classifier:
        return mapped[0], "PyPI license classifier"

    texts = "\n".join(package.get("LicenseTexts") or [])
    inferred = []
    if "Mozilla Public License" in texts:
        inferred.append("MPL-2.0")
    if "Apache License" in texts and "Version 2.0" in texts:
        inferred.append("Apache-2.0")
    if "Permission is hereby granted, free of charge" in texts:
        inferred.append("MIT")
    if "Redistribution and use in source and binary forms" in texts and "All rights reserved" in texts:
        inferred.append("BSD-3-Clause")
    if "Python Software Foundation License" in texts:
        inferred.append("PSF-2.0")
    if inferred:
        return " AND ".join(sorted(set(inferred))), "License text signature in pip-licenses report"
    return None, "No reliable SPDX expression, metadata, classifier, or license text"

def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("input", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()

    packages = json.loads(args.input.read_text(encoding="utf-8"))
    results = []
    for package in packages:
        expression, evidence = select_license(package)
        tokens = parse_expression(expression) if expression else []
        forbidden = [token for token in tokens if token in FORBIDDEN or any(token.startswith(prefix) for prefix in ("GPL-", "AGPL-", "LGPL-"))]
        unsupported = [token for token in tokens if token not in ALLOWED]
        missing = not expression or not tokens
        status = "BLOCK" if missing or forbidden or unsupported else "APPROVED"
        results.append({
            "name": package.get("Name"),
            "version": package.get("Version"),
            "licenseExpression": expression,
            "evidence": evidence,
            "licenseFiles": package.get("LicenseFiles") or [],
            "noticeRequired": any(token in NOTICE_REQUIRED for token in tokens),
            "status": status,
            "blockedTokens": sorted(set(forbidden + unsupported)),
        })

    blocked = [item for item in results if item["status"] == "BLOCK"]
    report = {
        "schemaVersion": 1,
        "policy": "Permissive licenses plus reviewed MPL-2.0/notice exceptions only; unknown and copyleft licenses block.",
        "packages": results,
        "totals": {
            "packages": len(results),
            "approved": len(results) - len(blocked),
            "blocked": len(blocked),
            "noticeRequired": sum(1 for item in results if item["noticeRequired"]),
        },
        "blocking": bool(blocked),
    }
    output = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        args.output.write_text(output, encoding="utf-8")
    else:
        print(output, end="")
    if blocked:
        for item in blocked:
            print(f"BLOCK: {item['name']}@{item['version']} {item['licenseExpression'] or 'UNKNOWN'} — {item['evidence']}", file=sys.stderr)
        return 1
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
