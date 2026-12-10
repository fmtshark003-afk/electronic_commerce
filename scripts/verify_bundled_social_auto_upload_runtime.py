#!/usr/bin/env python3
"""Verify the social-auto-upload runtime after it has been copied into an installed app."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath

from windows_file_version import read_windows_file_version

def console_safe_text(value: str, encoding: str | None = None) -> str:
    """Escape characters that cannot be represented by the current Windows console code page."""
    selected_encoding = encoding or getattr(sys.stdout, "encoding", None) or "utf-8"
    return value.encode(selected_encoding, errors="backslashreplace").decode(
        selected_encoding,
        errors="replace",
    )


def safe_print(value: str, *, file=sys.stdout) -> None:
    encoding = getattr(file, "encoding", None) or "utf-8"
    print(console_safe_text(value, encoding), file=file, flush=True)


PINNED_UPSTREAM_COMMIT = "ea113097bd14956975129f0008ecccd221d02218"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def safe_relative_path(root: Path, value: str, *, directory: bool) -> Path:
    if not isinstance(value, str) or not value or "\\" in value or ":" in value:
        raise ValueError(f"Invalid runtime-relative path: {value!r}")
    relative = PurePosixPath(value)
    if relative.is_absolute() or any(part in {"", ".", ".."} for part in relative.parts):
        raise ValueError(f"Unsafe runtime-relative path: {value!r}")

    current = root
    for part in relative.parts:
        current = current / part
        if current.is_symlink():
            raise ValueError(f"Runtime path contains a symlink: {value}")
    resolved = current.resolve(strict=True)
    if not resolved.is_relative_to(root.resolve(strict=True)):
        raise ValueError(f"Runtime path escaped its root: {value}")
    if directory and not resolved.is_dir():
        raise ValueError(f"Runtime directory is missing: {value}")
    if not directory and not resolved.is_file():
        raise ValueError(f"Runtime file is missing: {value}")
    return resolved


def run(command: list[str | Path], *, cwd: Path, env: dict[str, str], timeout: int = 120) -> str:
    rendered = [str(part) for part in command]
    safe_print("+ " + " ".join(rendered))
    result = subprocess.run(
        rendered,
        cwd=cwd,
        env=env,
        check=False,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
    )
    if result.stdout.strip():
        safe_print(result.stdout.rstrip())
    if result.stderr.strip():
        safe_print(result.stderr.rstrip(), file=sys.stderr)
    if result.returncode != 0:
        raise RuntimeError(f"Bundled runtime command failed with exit code {result.returncode}")
    return result.stdout.strip()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--runtime-root", required=True, type=Path)
    args = parser.parse_args()

    runtime_root = args.runtime_root.resolve(strict=True)
    if args.runtime_root.is_symlink() or not runtime_root.is_dir():
        raise SystemExit("Runtime root must be a real directory.")

    manifest_path = safe_relative_path(runtime_root, "runtime-manifest.json", directory=False)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("schemaVersion") != 2:
        raise SystemExit("Unsupported managed runtime manifest schema.")
    if manifest.get("adapter") != "social-auto-upload":
        raise SystemExit("Unexpected managed adapter identifier.")
    if manifest.get("upstreamCommit") != PINNED_UPSTREAM_COMMIT:
        raise SystemExit("Managed adapter upstream commit does not match the reviewed pin.")

    python_executable = safe_relative_path(
        runtime_root, manifest.get("pythonExecutable"), directory=False
    )
    site_packages = safe_relative_path(
        runtime_root, manifest.get("sitePackages"), directory=True
    )
    adapter_directory = safe_relative_path(
        runtime_root, manifest.get("adapterWorkingDirectory"), directory=True
    )
    browser_root = safe_relative_path(
        runtime_root, manifest.get("browserRoot"), directory=True
    )
    browser_executable = safe_relative_path(
        runtime_root, manifest.get("browserExecutable"), directory=False
    )
    if not browser_executable.is_relative_to(browser_root):
        raise SystemExit("Bundled Chromium executable is outside the declared browser directory.")
    if any(browser_root.glob("ffmpeg-*")) or any(
        path.is_file() and path.name.lower() in {"ffmpeg", "ffmpeg.exe", "ffprobe", "ffprobe.exe"}
        for path in browser_root.rglob("*")
    ):
        raise SystemExit("The unapproved LGPL FFmpeg payload must not be present in the product runtime.")
    chromium_license = safe_relative_path(
        runtime_root, "third-party-notices/chromium/LICENSE", directory=False
    )
    chromium_credits = safe_relative_path(
        runtime_root,
        "third-party-notices/chromium/LICENSES.chromium.html",
        directory=False,
    )
    license_text = chromium_license.read_text(encoding="utf-8", errors="replace")
    if (
        chromium_license.stat().st_size < 500
        or "Chromium Authors" not in license_text
        or "Redistribution" not in license_text
    ):
        raise SystemExit("The exact-version Chromium LICENSE is missing or incomplete.")
    credits_html = chromium_credits.read_text(encoding="utf-8", errors="replace")
    if chromium_credits.stat().st_size < 100000 or "Credits" not in credits_html:
        raise SystemExit("The bundled Chromium third-party credits page is missing or incomplete.")

    hashes = manifest.get("sha256")
    if not isinstance(hashes, dict):
        raise SystemExit("Runtime manifest SHA-256 map is missing.")
    for path in (python_executable, browser_executable):
        relative = path.relative_to(runtime_root).as_posix()
        expected = hashes.get(relative)
        if not isinstance(expected, str) or len(expected) != 64:
            raise SystemExit(f"Runtime manifest hash is missing: {relative}")
        actual = sha256_file(path)
        if actual != expected.lower():
            raise SystemExit(f"Bundled runtime hash mismatch: {relative}")

    with tempfile.TemporaryDirectory(prefix="ecw-installed-runtime-smoke-") as temporary:
        private_root = Path(temporary)
        config_dir = private_root / "config"
        home_dir = private_root / "home"
        temp_dir = private_root / "temp"
        app_data_dir = private_root / "app-data"
        local_app_data_dir = private_root / "local-app-data"
        for directory in (config_dir, home_dir, temp_dir, app_data_dir, local_app_data_dir):
            directory.mkdir(parents=True, exist_ok=True)
        example_config = adapter_directory / "conf.example.py"
        if not example_config.is_file():
            raise SystemExit("Bundled upstream conf.example.py is missing.")
        shutil.copy2(example_config, config_dir / "conf.py")

        path_entries = [python_executable.parent]
        if python_executable.parent.parent != python_executable.parent:
            path_entries.append(python_executable.parent.parent)
        if os.name == "nt":
            system_root = os.environ.get("SystemRoot") or os.environ.get("WINDIR")
            if not system_root:
                raise SystemExit("Windows SystemRoot is missing.")
            path_entries.extend([Path(system_root) / "System32", Path(system_root)])
        else:
            path_entries.extend([Path("/usr/bin"), Path("/bin"), Path("/usr/sbin"), Path("/sbin")])

        env = {
            "PATH": os.pathsep.join(str(path) for path in path_entries),
            "PYTHONPATH": os.pathsep.join(
                [str(config_dir), str(site_packages), str(adapter_directory)]
            ),
            "PYTHONUTF8": "1",
            "PYTHONIOENCODING": "utf-8",
            "PYTHONNOUSERSITE": "1",
            "PLAYWRIGHT_BROWSERS_PATH": str(browser_root),
            "PATCHRIGHT_BROWSERS_PATH": str(browser_root),
            "HOME": str(home_dir),
            "TMPDIR": str(temp_dir),
            "TMP": str(temp_dir),
            "TEMP": str(temp_dir),
            "APPDATA": str(app_data_dir),
            "LOCALAPPDATA": str(local_app_data_dir),
            "USERPROFILE": str(home_dir),
        }
        if os.name == "nt":
            system_root = os.environ["SystemRoot"] if "SystemRoot" in os.environ else os.environ["WINDIR"]
            env["SystemRoot"] = system_root
            env["WINDIR"] = system_root

        python_version = run([python_executable, "--version"], cwd=adapter_directory, env=env)
        actual_python_version = python_version.removeprefix("Python ").strip()
        if actual_python_version != manifest.get("pythonVersion"):
            raise SystemExit(
                f"Python version mismatch: manifest={manifest.get('pythonVersion')}, runtime={actual_python_version}"
            )
        python_probe = json.loads(
            run(
                [
                    python_executable,
                    "-c",
                    "import json,sys; print(json.dumps({'executable':sys.executable,'prefix':sys.prefix}))",
                ],
                cwd=adapter_directory,
                env=env,
            ).splitlines()[-1]
        )
        if not Path(python_probe["executable"]).resolve(strict=True).is_relative_to(runtime_root):
            raise SystemExit("Installed Python executable resolves outside the app runtime directory.")
        if not Path(python_probe["prefix"]).resolve(strict=True).is_relative_to(runtime_root):
            raise SystemExit("Installed Python prefix resolves outside the app runtime directory.")

        if sys.platform == "win32":
            browser_version = read_windows_file_version(browser_executable)
        else:
            browser_version = run(
                [browser_executable, "--version"],
                cwd=adapter_directory,
                env=env,
            )
        if browser_version != manifest.get("browserVersion"):
            raise SystemExit(
                f"Chromium version mismatch: manifest={manifest.get('browserVersion')}, runtime={browser_version}"
            )

        run([python_executable, "-m", "sau_cli", "--help"], cwd=adapter_directory, env=env)
        run(
            [python_executable, "-m", "sau_cli", "douyin", "login", "--help"],
            cwd=adapter_directory,
            env=env,
        )

        browser_smoke = (
            "from patchright.sync_api import sync_playwright\n"
            "with sync_playwright() as p:\n"
            "    browser = p.chromium.launch(headless=True)\n"
            "    page = browser.new_page()\n"
            "    page.goto('data:text/html,<title>installed-runtime-smoke</title>')\n"
            "    assert page.title() == 'installed-runtime-smoke'\n"
            "    browser.close()\n"
            "print('installed Patchright Chromium smoke passed')\n"
        )
        run([python_executable, "-c", browser_smoke], cwd=adapter_directory, env=env)

    safe_print(
        "PASS: installed runtime manifest, Python/Chromium hashes, versions, "
        "CLI entrypoints and bundled browser launch."
    )


if __name__ == "__main__":
    main()
