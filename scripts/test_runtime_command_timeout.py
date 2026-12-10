#!/usr/bin/env python3
"""Regression test for bounded subprocess execution and child-process cleanup."""

from __future__ import annotations

import sys
import tempfile
import time
import unittest
from pathlib import Path

from build_social_auto_upload_runtime import run
from windows_file_version import read_windows_file_version
from verify_bundled_social_auto_upload_runtime import console_safe_text


class RuntimeCommandTimeoutTests(unittest.TestCase):
    def test_console_output_escapes_unicode_for_legacy_windows_code_pages(self) -> None:
        rendered = console_safe_text(r"C:\Program Files\电商工作台", "cp1252")
        rendered.encode("cp1252")
        self.assertIn(r"\u7535", rendered)
        self.assertIn(r"\u5546", rendered)

    @unittest.skipUnless(sys.platform == "win32", "Windows PE metadata is only available on Windows")
    def test_windows_pe_version_reader_returns_a_four_part_version(self) -> None:
        version = read_windows_file_version(Path(sys.executable))
        parts = version.split(".")
        self.assertEqual(len(parts), 4)
        self.assertTrue(all(part.isdigit() for part in parts))

    def test_timeout_terminates_the_entire_process_tree(self) -> None:
        with tempfile.TemporaryDirectory(prefix="ecw-runtime-timeout-test-") as temporary:
            marker = Path(temporary) / "child-survived.txt"
            child_code = (
                "import pathlib, sys, time; "
                "time.sleep(2); "
                "pathlib.Path(sys.argv[1]).write_text('survived', encoding='utf-8')"
            )
            parent_code = (
                "import subprocess, sys, time; "
                "subprocess.Popen([sys.executable, '-c', "
                + repr(child_code)
                + ", sys.argv[1]]); "
                "time.sleep(30)"
            )

            with self.assertRaisesRegex(SystemExit, "exceeded its 0.5s timeout"):
                run(
                    [sys.executable, "-c", parent_code, str(marker)],
                    capture=True,
                    timeout=0.5,
                )

            time.sleep(2.5)
            self.assertFalse(
                marker.exists(),
                "A child process survived after the timed-out command was terminated.",
            )


if __name__ == "__main__":
    unittest.main()
