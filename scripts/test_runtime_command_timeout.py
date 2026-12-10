#!/usr/bin/env python3
"""Regression test for bounded subprocess execution and child-process cleanup."""

from __future__ import annotations

import sys
import tempfile
import time
import unittest
from pathlib import Path

from build_social_auto_upload_runtime import run


class RuntimeCommandTimeoutTests(unittest.TestCase):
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
