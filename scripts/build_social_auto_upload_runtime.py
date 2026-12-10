#!/usr/bin/env python3
"""Build a relocatable, target-specific social-auto-upload runtime for Tauri."""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

from windows_file_version import read_windows_file_version

REPOSITORY_ROOT = Path(__file__).resolve().parents[1]
OUTPUT_ROOT = REPOSITORY_ROOT / "src-tauri" / "resources" / "sidecars" / "social-auto-upload"
UPSTREAM_URL = "https://github.com/dreammis/social-auto-upload.git"
UPSTREAM_COMMIT = "ea113097bd14956975129f0008ecccd221d02218"
PYTHON_VERSION = "3.12.10"
UV_VERSION = "0.13.13"
LOCK_DIGEST_FILE = REPOSITORY_ROOT / "upstream-locks" / "social-auto-upload.uv.lock.sha256"


def run(
    command: list[str | Path],
    *,
    cwd: Path | None = None,
    env: dict[str, str] | None = None,
    capture: bool = False,
    timeout: float = 20 * 60,
) -> str:
    rendered = [str(part) for part in command]
    print("+ " + " ".join(rendered), flush=True)
    process_options: dict[str, object] = {}
    if os.name == "nt":
        process_options["creationflags"] = subprocess.CREATE_NEW_PROCESS_GROUP
    else:
        process_options["start_new_session"] = True

    process = subprocess.Popen(
        rendered,
        cwd=cwd,
        env=env,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.PIPE if capture else None,
        **process_options,
    )
    try:
        stdout, stderr = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired as error:
        print(
            f"Command timed out after {timeout:g}s; terminating its process tree: "
            + " ".join(rendered),
            file=sys.stderr,
            flush=True,
        )
        if os.name == "nt":
            try:
                subprocess.run(
                    ["taskkill", "/PID", str(process.pid), "/T", "/F"],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    check=False,
                    timeout=15,
                    creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                )
            except (OSError, subprocess.TimeoutExpired):
                pass
        else:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        # Do not call communicate() again here: a Chromium descendant can
        # inherit redirected pipe handles and keep communicate() blocked even
        # after the root process exits. Close our read ends and bound the wait.
        for stream in (process.stdout, process.stderr):
            if stream is not None:
                try:
                    stream.close()
                except OSError:
                    pass
        try:
            process.kill()
        except OSError:
            pass
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            pass
        detail = ""
        message = f"Command exceeded its {timeout:g}s timeout: {' '.join(rendered)}"
        if detail:
            message += f"\nLast output: {detail[-2000:]}"
        raise SystemExit(message) from error

    if process.returncode != 0:
        raise subprocess.CalledProcessError(
            process.returncode,
            rendered,
            output=stdout,
            stderr=stderr,
        )
    if capture:
        if stderr:
            print(stderr.rstrip(), file=sys.stderr)
        return (stdout or stderr or "").strip()
    return ""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()

def fetch_chromium_license(browser_version: str) -> bytes:
    match = re.search(r"\b(\d+\.\d+\.\d+\.\d+)\b", browser_version)
    if not match:
        raise SystemExit(f"Cannot identify the bundled Chromium source tag: {browser_version}")
    version = match.group(1)
    url = (
        "https://chromium.googlesource.com/chromium/src/+/refs/tags/"
        f"{version}/LICENSE?format=TEXT"
    )
    request = urllib.request.Request(
        url,
        headers={"User-Agent": "electronic-commerce-workbench-runtime-builder/1.0"},
    )
    try:
        with urllib.request.urlopen(request, timeout=45) as response:
            encoded_license = response.read()
        license_text = base64.b64decode(b"".join(encoded_license.split()), validate=True)
    except Exception as error:
        raise SystemExit(
            f"Could not retrieve the Chromium LICENSE for exact browser tag {version}: {error}"
        ) from error
    if (
        b"Chromium Authors" not in license_text
        or b"Redistribution" not in license_text
        or b"AS IS" not in license_text
    ):
        raise SystemExit(f"Chromium LICENSE content did not validate for tag {version}.")
    return license_text


def write_chromium_notices(
    runtime_python: Path,
    runtime_env: dict[str, str],
    adapter_directory: Path,
    browser_executable: Path,
    browser_version: str,
) -> Path:
    notice_directory = OUTPUT_ROOT / "third-party-notices" / "chromium"
    notice_directory.mkdir(parents=True, exist_ok=True)
    (notice_directory / "LICENSE").write_bytes(fetch_chromium_license(browser_version))

    credits_path = notice_directory / "LICENSES.chromium.html"
    credits_script = r'''
import json
import sys
import time
from patchright.sync_api import sync_playwright

output = sys.argv[1]
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(
        headless=False,
        args=[
            "--allow-chrome-scheme-url",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
        ],
    )
    try:
        seed_page = browser.new_page()
        browser_cdp = browser.new_browser_cdp_session()
        targets = browser_cdp.send("Target.getTargets").get("targetInfos", [])
        seed_target = next(
            (
                target
                for target in targets
                if target.get("type") == "page"
                and target.get("url") == "about:blank"
                and target.get("browserContextId")
            ),
            None,
        )
        if seed_target is None:
            raise RuntimeError("Could not identify the bundled browser's isolated context.")

        created = browser_cdp.send(
            "Target.createTarget",
            {
                "url": "chrome://credits/",
                "browserContextId": seed_target["browserContextId"],
            },
        )
        target_id = created.get("targetId")
        if not target_id:
            raise RuntimeError("Chromium did not create the chrome://credits target.")

        attached = browser_cdp.send(
            "Target.attachToTarget",
            {"targetId": target_id, "flatten": False},
        )
        session_id = attached["sessionId"]
        received = []

        def on_target_message(event):
            if event.get("sessionId") != session_id:
                return
            try:
                received.append(json.loads(event.get("message", "{}")))
            except json.JSONDecodeError:
                return

        browser_cdp.on("Target.receivedMessageFromTarget", on_target_message)
        next_id = 1

        def target_command(method, params=None):
            global next_id
            command_id = next_id
            next_id += 1
            browser_cdp.send(
                "Target.sendMessageToTarget",
                {
                    "sessionId": session_id,
                    "message": json.dumps(
                        {
                            "id": command_id,
                            "method": method,
                            "params": params or {},
                        }
                    ),
                },
            )
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                for index, message in enumerate(received):
                    if message.get("id") == command_id:
                        received.pop(index)
                        if "error" in message:
                            raise RuntimeError(
                                f"Chromium CDP {method} failed: {message['error']}"
                            )
                        return message.get("result", {})
                seed_page.wait_for_timeout(50)
            raise RuntimeError(f"Timed out waiting for Chromium CDP {method}.")

        target_command("Runtime.enable")
        expression = """(() => {
            document.querySelectorAll("input[type=checkbox]").forEach((item) => {
                item.checked = true;
            });
            document.querySelectorAll(".license").forEach((item) => {
                item.style.display = "block";
                item.style.visibility = "visible";
            });
            return {
                html: document.documentElement ? document.documentElement.outerHTML : "",
                text: document.body ? document.body.innerText : "",
                licenseSections: document.querySelectorAll(".license").length
            };
        })()"""

        deadline = time.monotonic() + 45
        page_html = ""
        body_text = ""
        license_sections = 0
        while time.monotonic() < deadline:
            result = target_command(
                "Runtime.evaluate",
                {"expression": expression, "returnByValue": True},
            )
            value = result.get("result", {}).get("value", {})
            page_html = value.get("html", "")
            body_text = value.get("text", "")
            license_sections = value.get("licenseSections", 0)
            if (
                len(body_text) >= 50000
                and len(page_html) >= 100000
                and "Credits" in page_html
                and "Chromium" in body_text
                and license_sections >= 10
            ):
                break
            seed_page.wait_for_timeout(250)

        if (
            len(body_text) < 50000
            or len(page_html) < 100000
            or "Credits" not in page_html
            or "Chromium" not in body_text
            or license_sections < 10
        ):
            raise RuntimeError(
                "The bundled Chromium chrome://credits page did not expose a complete "
                f"notice document: {len(body_text)} text characters, "
                f"{len(page_html)} HTML characters, {license_sections} license sections."
            )
        with open(output, "w", encoding="utf-8") as stream:
            stream.write(page_html)
        print(
            "Generated exact-version Chromium credits from the bundled browser: "
            f"{len(page_html)} HTML characters, {license_sections} license sections"
        )
    finally:
        browser.close()
'''
    with tempfile.TemporaryDirectory(prefix="ecw-chromium-credits-") as temporary:
        credits_env = runtime_env.copy()
        credits_env.update(
            {
                "HOME": temporary,
                "TMPDIR": temporary,
                "TMP": temporary,
                "TEMP": temporary,
                "APPDATA": temporary,
                "LOCALAPPDATA": temporary,
                "USERPROFILE": temporary,
            }
        )
        credits_result = subprocess.run(
            [
                str(runtime_python),
                "-c",
                credits_script,
                str(credits_path),
            ],
            cwd=adapter_directory,
            env=credits_env,
            check=False,
            text=True,
            encoding="utf-8",
            errors="replace",
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=90,
        )
        if credits_result.stdout.strip():
            print(credits_result.stdout.rstrip())
        if credits_result.stderr.strip():
            print(credits_result.stderr.rstrip(), file=sys.stderr)
        if credits_result.returncode != 0:
            raise SystemExit(
                "Could not extract the bundled Chromium credits through its browser CDP session: "
                f"{credits_result.stderr[-4000:]}"
            )

    if not credits_path.is_file() or credits_path.stat().st_size < 100000:
        raise SystemExit("The generated Chromium third-party notice is missing or incomplete.")
    return notice_directory


def copy_upstream_source(source: Path, destination: Path) -> None:
    excluded = {
        ".git",
        ".venv",
        ".github",
        "__pycache__",
        "tests",
        "docs",
        "skills",
        "media",
        "dist",
        "build",
    }

    def ignore(_directory: str, names: list[str]) -> set[str]:
        return {
            name
            for name in names
            if name in excluded or name.endswith((".pyc", ".pyo"))
        }

    shutil.copytree(source, destination, ignore=ignore, symlinks=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--resolved-lock",
        type=Path,
        help="pre-resolved uv.lock generated once by the CI lock job; omit for local resolution",
    )
    args = parser.parse_args()

    if os.name not in {"nt", "posix"}:
        raise SystemExit(f"Unsupported operating system: {os.name}")
    if sys.platform not in {"win32", "darwin"}:
        raise SystemExit("The first bundled runtime supports Windows and macOS only.")
    if not LOCK_DIGEST_FILE.is_file():
        raise SystemExit(f"Missing pinned lock digest: {LOCK_DIGEST_FILE}")

    OUTPUT_ROOT.parent.mkdir(parents=True, exist_ok=True)
    if OUTPUT_ROOT.exists():
        if OUTPUT_ROOT.is_symlink():
            raise SystemExit("Refusing to replace a symlinked runtime output directory.")
        shutil.rmtree(OUTPUT_ROOT)
    OUTPUT_ROOT.mkdir(parents=True)

    with tempfile.TemporaryDirectory(prefix="ecw-social-auto-upload-") as temporary:
        temp_root = Path(temporary)
        upstream = temp_root / "upstream"
        python_install_dir = temp_root / "uv-python"
        uv_cache_dir = temp_root / "uv-cache"
        requirements_file = temp_root / "requirements.txt"
        python_install_dir.mkdir()
        uv_cache_dir.mkdir()

        env = os.environ.copy()
        env["UV_PYTHON_INSTALL_DIR"] = str(python_install_dir)
        env["UV_CACHE_DIR"] = str(uv_cache_dir)
        env["UV_PYTHON_DOWNLOADS"] = "automatic"

        run(["git", "init", str(upstream)])
        run(["git", "-C", upstream, "remote", "add", "origin", UPSTREAM_URL])
        run(["git", "-C", upstream, "fetch", "--depth=1", "origin", UPSTREAM_COMMIT])
        run(["git", "-C", upstream, "checkout", "--detach", "FETCH_HEAD"])
        actual_commit = run(["git", "-C", upstream, "rev-parse", "HEAD"], capture=True)
        if actual_commit != UPSTREAM_COMMIT:
            raise SystemExit(f"Upstream commit mismatch: {actual_commit}")

        # The upstream's committed lock is stale for pinned uv. CI resolves it
        # once on Linux and shares that exact artifact across all target builds.
        # Local builds may resolve it here when no pre-resolved lock is supplied.
        if args.resolved_lock is not None:
            resolved_lock = args.resolved_lock.resolve(strict=True)
            shutil.copy2(resolved_lock, upstream / "uv.lock")
        else:
            run(["uv", "lock"], cwd=upstream, env=env)
            run(["uv", "lock", "--check"], cwd=upstream, env=env)
        expected_digest = LOCK_DIGEST_FILE.read_text(encoding="utf-8").split()[0].lower()
        actual_digest = sha256_file(upstream / "uv.lock")
        if actual_digest != expected_digest:
            raise SystemExit(
                f"Upstream uv.lock digest mismatch: expected {expected_digest}, got {actual_digest}"
            )

        if sys.platform == "win32":
            # actions/setup-python provides the exact official Windows Python
            # distribution. Copy it directly instead of downloading a second
            # managed interpreter on Windows; macOS continues using uv's
            # relocatable python-build-standalone distribution.
            source_python = Path(sys.executable).resolve(strict=True)
        else:
            run(["uv", "python", "install", PYTHON_VERSION], env=env)
            found_python = run(
                ["uv", "python", "find", PYTHON_VERSION, "--managed-python"],
                env=env,
                capture=True,
            ).splitlines()[-1]
            source_python = Path(found_python).resolve(strict=True)
        probe = json.loads(
            run(
                [
                    source_python,
                    "-c",
                    "import json,sys; print(json.dumps({'executable':sys.executable,'prefix':sys.prefix,'version':sys.version.split()[0]}))",
                ],
                capture=True,
            ).splitlines()[-1]
        )
        python_prefix = Path(probe["prefix"]).resolve(strict=True)
        source_python = Path(probe["executable"]).resolve(strict=True)
        if not source_python.is_relative_to(python_prefix):
            raise SystemExit("Managed Python executable is outside its standalone distribution.")
        if probe["version"] != PYTHON_VERSION:
            raise SystemExit(f"Unexpected managed Python version: {probe['version']}")

        python_root = OUTPUT_ROOT / "python"
        shutil.copytree(python_prefix, python_root, symlinks=True)
        python_relative = source_python.relative_to(python_prefix)
        runtime_python = python_root / python_relative
        if not runtime_python.is_file():
            raise SystemExit("Copied managed Python executable is missing.")
        if os.name != "nt" and not os.access(runtime_python, os.X_OK):
            runtime_python.chmod(runtime_python.stat().st_mode | 0o111)
        copied_probe = json.loads(
            run(
                [
                    runtime_python,
                    "-c",
                    "import json,sys; print(json.dumps({'executable':sys.executable,'prefix':sys.prefix,'version':sys.version.split()[0]}))",
                ],
                capture=True,
            ).splitlines()[-1]
        )
        copied_prefix = Path(copied_probe["prefix"]).resolve(strict=True)
        copied_executable = Path(copied_probe["executable"]).resolve(strict=True)
        if not copied_prefix.is_relative_to(python_root.resolve(strict=True)):
            raise SystemExit("Copied Python still resolves its prefix outside the bundled runtime.")
        if not copied_executable.is_relative_to(python_root.resolve(strict=True)):
            raise SystemExit("Copied Python executable still resolves outside the bundled runtime.")

        run(
            [
                "uv",
                "export",
                "--locked",
                "--no-dev",
                "--no-emit-project",
                "--format",
                "requirements.txt",
                "--output-file",
                requirements_file,
            ],
            cwd=upstream,
            env=env,
        )

        site_packages = OUTPUT_ROOT / "site-packages"
        site_packages.mkdir()
        run(
            [
                "uv",
                "pip",
                "install",
                "--python",
                runtime_python,
                "--target",
                site_packages,
                "-r",
                requirements_file,
            ],
            cwd=upstream,
            env=env,
        )

        adapter_directory = OUTPUT_ROOT / "adapter"
        copy_upstream_source(upstream, adapter_directory)
        if not (adapter_directory / "sau_cli.py").is_file():
            raise SystemExit("Pinned upstream source is missing sau_cli.py.")
        if not (adapter_directory / "conf.example.py").is_file():
            raise SystemExit("Pinned upstream source is missing conf.example.py.")

        browser_root = OUTPUT_ROOT / "browser"
        browser_root.mkdir()
        runtime_env = env.copy()
        runtime_env["PYTHONPATH"] = os.pathsep.join(
            [str(adapter_directory), str(site_packages)]
        )
        runtime_env["PYTHONUTF8"] = "1"
        runtime_env["PYTHONIOENCODING"] = "utf-8"
        runtime_env["PYTHONNOUSERSITE"] = "1"
        runtime_env["PLAYWRIGHT_BROWSERS_PATH"] = str(browser_root)
        runtime_env["PATCHRIGHT_BROWSERS_PATH"] = str(browser_root)

        run([runtime_python, "-m", "patchright", "install", "chromium"], env=runtime_env)

        # Patchright installs a separate FFmpeg build alongside Chromium.
        # The current closed-source product policy does not approve shipping
        # LGPL FFmpeg, and login/check does not need media transcoding.
        for ffmpeg_directory in browser_root.glob("ffmpeg-*"):
            if ffmpeg_directory.is_dir() and not ffmpeg_directory.is_symlink():
                shutil.rmtree(ffmpeg_directory)
            elif ffmpeg_directory.is_file():
                ffmpeg_directory.unlink()
        if any(
            path.is_file() and path.name.lower() in {"ffmpeg", "ffmpeg.exe", "ffprobe", "ffprobe.exe"}
            for path in browser_root.rglob("*")
        ):
            raise SystemExit("An FFmpeg executable remains in the bundled browser payload.")

        # The browser archive does not ship the generated credits page as a file.
        # Retrieve the exact Chromium source LICENSE and render chrome://credits
        # from the bundled browser itself so the notice matches this browser build.

        temporary_config = adapter_directory / "conf.py"
        shutil.copy2(adapter_directory / "conf.example.py", temporary_config)
        try:
            for arguments in (
                ["-m", "sau_cli", "--help"],
                ["-m", "sau_cli", "douyin", "--help"],
                ["-m", "sau_cli", "douyin", "login", "--help"],
                ["-m", "sau_cli", "douyin", "check", "--help"],
            ):
                run([runtime_python, *arguments], cwd=adapter_directory, env=runtime_env)
        finally:
            temporary_config.unlink(missing_ok=True)

        browser_smoke = (
            "from patchright.sync_api import sync_playwright\n"
            "with sync_playwright() as p:\n"
            "    browser = p.chromium.launch(headless=True)\n"
            "    page = browser.new_page()\n"
            "    page.goto('data:text/html,<title>ecw-runtime-smoke</title>')\n"
            "    assert page.title() == 'ecw-runtime-smoke'\n"
            "    browser.close()\n"
            "print('bundled Patchright Chromium smoke passed')\n"
        )
        run([runtime_python, "-c", browser_smoke], cwd=adapter_directory, env=runtime_env)

        if sys.platform == "win32":
            browser_candidates = sorted(browser_root.rglob("chrome.exe"))
        else:
            browser_candidates = sorted(
                path
                for path in browser_root.rglob("*")
                if path.is_file()
                and path.parent.name == "MacOS"
                and path.parent.parent.name == "Contents"
                and path.parent.parent.parent.suffix == ".app"
                and (
                    path.parent.parent.parent.name
                    in {"Chromium.app", "Google Chrome for Testing.app"}
                )
            )
        if not browser_candidates:
            raise SystemExit("Patchright installed Chromium but its headed executable was not found.")

        browser_executable = browser_candidates[0].resolve(strict=True)
        browser_root_resolved = browser_root.resolve(strict=True)
        if not browser_executable.is_relative_to(browser_root_resolved):
            raise SystemExit("Resolved Chromium executable escaped the bundled browser directory.")
        if os.name != "nt" and not os.access(browser_executable, os.X_OK):
            browser_executable.chmod(browser_executable.stat().st_mode | 0o111)

        if sys.platform == "win32":
            browser_version = read_windows_file_version(browser_executable)
        else:
            browser_version = run(
                [browser_executable, "--version"],
                capture=True,
                timeout=45,
            ).splitlines()[-1]
        write_chromium_notices(runtime_python, runtime_env, adapter_directory, browser_executable, browser_version)
        python_version = run([runtime_python, "--version"], capture=True).splitlines()[-1]
        python_relative = runtime_python.relative_to(OUTPUT_ROOT).as_posix()
        browser_relative = browser_executable.relative_to(OUTPUT_ROOT).as_posix()

        manifest = {
            "schemaVersion": 2,
            "adapter": "social-auto-upload",
            "upstreamCommit": UPSTREAM_COMMIT,
            "pythonVersion": python_version.removeprefix("Python ").strip(),
            "browserVersion": browser_version,
            "pythonExecutable": python_relative,
            "sitePackages": "site-packages",
            "adapterWorkingDirectory": "adapter",
            "browserRoot": "browser",
            "browserExecutable": browser_relative,
            "sha256": {
                python_relative: sha256_file(runtime_python),
                browser_relative: sha256_file(browser_executable),
            },
        }
        manifest_path = OUTPUT_ROOT / "runtime-manifest.json"
        manifest_path.write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )

        total_bytes = sum(
            path.stat().st_size
            for path in OUTPUT_ROOT.rglob("*")
            if path.is_file() and not path.is_symlink()
        )
        file_count = sum(
            1
            for path in OUTPUT_ROOT.rglob("*")
            if path.is_file() and not path.is_symlink()
        )
        print(
            "Managed runtime built successfully: "
            f"{file_count} files, {total_bytes / (1024 * 1024):.1f} MiB, "
            f"Python {manifest['pythonVersion']}, {browser_version}"
        )
        print(f"Manifest: {manifest_path}")


if __name__ == "__main__":
    main()
