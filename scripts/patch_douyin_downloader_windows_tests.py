#!/usr/bin/env python3
"""Apply reviewed Windows-only test expectation fixes to the pinned upstream checkout.

This does not skip runtime coverage. It makes shell quoting assertions use the
platform contract already implemented by upstream, marks POSIX permission tests
as POSIX-only, and makes long-name assertions respect Windows MAX_PATH/UTF-16
budgets. Fail closed if the pinned upstream test sources drift.
"""
from pathlib import Path
import os


def replace_once(root: Path, relative: str, old: str, new: str) -> None:
    path = root / relative
    text = path.read_text(encoding="utf-8")
    count = text.count(old)
    if count != 1:
        raise SystemExit(f"{relative}: expected one patch anchor, found {count}")
    path.write_text(text.replace(old, new, 1), encoding="utf-8", newline="\n")


def main() -> None:
    root = Path.cwd()
    if not (root / "pyproject.toml").is_file() or not (root / "tests").is_dir():
        raise SystemExit("run this script from the pinned douyin-downloader repository root")

    replace_once(
        root,
        "tests/test_agent_entry_args.py",
        '''def test_shell_quote_neutralises_shell_syntax(monkeypatch):
    # 解释器路径里的 `$(...)` 不能在给人复制的命令里被执行
    monkeypatch.setattr(sys, "executable", "/tmp/$(touch pwned)/python")
    command = envelope.python_command("-m", "playwright", "install", "chromium")
    assert shlex.split(command) == [
        "/tmp/$(touch pwned)/python", "-m", "playwright", "install", "chromium"
    ]
''',
        '''def test_shell_quote_neutralises_shell_syntax(monkeypatch):
    # 解释器路径里的 `$(...)` 不能在给人复制的命令里被执行
    monkeypatch.setattr(sys, "executable", "/tmp/$(touch pwned)/python")
    command = envelope.python_command("-m", "playwright", "install", "chromium")
    if sys.platform == "win32":
        # Windows rejects an unquotable interpreter path and safely falls back to python.
        assert command == "python -m playwright install chromium"
    else:
        assert shlex.split(command) == [
            "/tmp/$(touch pwned)/python", "-m", "playwright", "install", "chromium"
        ]
''',
    )

    replace_once(
        root,
        "tests/test_agent_envelope.py",
        "import shlex\n",
        "",
    )
    replace_once(
        root,
        "tests/test_agent_envelope.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )
    replace_once(
        root,
        "tests/test_agent_envelope.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )

    replace_once(
        root,
        "tests/test_agent_login.py",
        "import shlex\n",
        "",
    )
    replace_once(
        root,
        "tests/test_agent_login.py",
        "from agent_mode import entry, login_cmd, state",
        "from agent_mode import entry, envelope, login_cmd, state",
    )
    replace_once(
        root,
        "tests/test_agent_login.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )
    replace_once(
        root,
        "tests/test_agent_login.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )
    replace_once(
        root,
        "tests/test_agent_login.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )

    replace_once(
        root,
        "tests/test_agent_transcribe.py",
        "import shlex\n",
        "",
    )
    replace_once(
        root,
        "tests/test_agent_transcribe.py",
        "from agent_mode import entry, media_transcribe",
        "from agent_mode import entry, envelope, media_transcribe",
    )
    replace_once(
        root,
        "tests/test_agent_transcribe.py",
        "shlex.quote(sys.executable)",
        "envelope.shell_quote(sys.executable)",
    )

    replace_once(
        root,
        "tests/test_agent_state.py",
        "def test_existing_state_dir_keeps_its_mode_and_is_reported(home):",
        "@posix_only\ndef test_existing_state_dir_keeps_its_mode_and_is_reported(home):",
    )
    replace_once(
        root,
        "tests/test_agent_state.py",
        "def test_permission_hint_quotes_the_path_for_the_shell(tmp_path, monkeypatch):",
        "@posix_only\ndef test_permission_hint_quotes_the_path_for_the_shell(tmp_path, monkeypatch):",
    )

    replace_once(
        root,
        "tests/test_naming_limits.py",
        '''    if title == "a" * 150:
        assert title in stem
''',
        '''    if title == "a" * 150:
        if os.name == "nt":
            from utils.naming_limits import PathLimits

            limits = PathLimits.for_directory(directory.parent)
            for suffix in suffixes:
                candidate = directory / (stem + suffix)
                assert limits.measure(str(candidate)) <= limits.path_limit
                assert limits.measure(candidate.name) <= limits.component_limit
        else:
            assert title in stem
''',
    )
    replace_once(
        root,
        "tests/test_naming_limits.py",
        '''        if title.startswith("a"):
            assert title in video.name
        else:
            assert len(video.stem.encode("utf-8")) > 200
''',
        '''        if os.name == "nt":
            from utils.naming_limits import PathLimits

            limits = PathLimits.for_directory(video.parent)
            sidecar = video.with_name(video.stem + "_data.json")
            for candidate in (video, sidecar):
                assert limits.measure(str(candidate)) <= limits.path_limit
                assert limits.measure(candidate.name) <= limits.component_limit
        elif title.startswith("a"):
            assert title in video.name
        else:
            assert len(video.stem.encode("utf-8")) > 200
''',
    )
    print("Applied reviewed Windows-specific upstream test compatibility patch.")


if __name__ == "__main__":
    main()
