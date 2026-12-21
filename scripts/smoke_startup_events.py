"""Count complete, successful startup events for the installer smoke checks."""
import json
import sys
from pathlib import Path
import tempfile
import unittest


def startup_count(log_dir: Path, event_name: str = "application_started") -> int:
    count = 0
    for path in sorted(log_dir.glob("workbench-*.jsonl")):
        with path.open("rb") as stream:
            for line in stream:
                # The live writer may not yet have completed the final record.
                if not line.endswith(b"\n"):
                    break
                entry = json.loads(line)
                if entry.get("event") == event_name and entry.get("outcome") == "success":
                    count += 1
    return count


class StartupCountTests(unittest.TestCase):
    def test_new_launch_requires_a_new_complete_event(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.assertEqual(startup_count(root), 0)
            path = root / "workbench-1.jsonl"
            event = b'{"event":"application_started","outcome":"success"}'
            path.write_bytes(event + b"\n")
            baseline = startup_count(root)
            self.assertEqual(baseline, 1)
            with path.open("ab") as stream:
                stream.write(event)
            self.assertEqual(startup_count(root), baseline)
            with path.open("ab") as stream:
                stream.write(b"\n")
            self.assertGreater(startup_count(root), baseline)

    def test_rotation_and_non_success_events(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "workbench-1.jsonl").write_bytes(
                b'{"event":"application_started","outcome":"failure"}\n'
                b'{"event":"other","outcome":"success"}\n'
            )
            (root / "workbench-2.jsonl").write_bytes(
                b'{"event":"application_started","outcome":"success"}\n'
            )
            self.assertEqual(startup_count(root), 1)

    def test_malformed_complete_record_is_not_a_success(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "workbench-1.jsonl").write_bytes(b'not-json\n')
            with self.assertRaises(json.JSONDecodeError):
                startup_count(root)


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        unittest.main(argv=[sys.argv[0]])
    elif len(sys.argv) in (2, 3):
        print(startup_count(Path(sys.argv[1]), sys.argv[2] if len(sys.argv) == 3 else "application_started"))
    else:
        raise SystemExit("Usage: smoke_startup_events.py LOG_DIR [EVENT_NAME] | --self-test")
