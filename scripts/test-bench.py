"""Regression tests for the actual shell benchmark helpers."""

import contextlib
import io
import shutil
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch


# By full path: Windows looks in System32 before PATH and would start WSL's bash.exe there.
BASH = shutil.which("bash") or "bash"
SCRIPT = Path(__file__).with_name("bench.sh").read_text()


class BenchTests(unittest.TestCase):
    def test_cleanup_only_stops_the_launched_child(self):
        helpers = SCRIPT[SCRIPT.index('bench_pid=""'):SCRIPT.index("window_count()")]
        traps = SCRIPT[SCRIPT.index("trap stop_bench_child"):SCRIPT.index("startup_ms_list=()")]
        with subprocess.Popen(["sleep", "30"]) as other:
            try:
                for failure in ("exit 1", "kill -TERM $$"):
                    result = subprocess.run(
                        [BASH, "-ec", helpers + traps + """
sleep 30 &
bench_pid=$!
echo "$bench_pid"
""" + failure], capture_output=True, timeout=5, text=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIsNone(other.poll())
                    self.assertNotEqual(subprocess.call(
                        ["kill", "-0", result.stdout.strip()], stderr=subprocess.DEVNULL), 0)
            finally:
                other.terminate()

    def test_conflict_requires_an_exact_executable_match(self):
        helpers = SCRIPT[SCRIPT.index('bench_pid=""'):SCRIPT.index("window_count()")]
        for command, expected in (("/tmp/bin", 1), ("other /tmp/bin", 0)):
            result = subprocess.run([BASH, "-ec", helpers + """
BIN_PATH=/tmp/bin
ps() { echo "$command"; }
check_session
"""], env={"command": command}, capture_output=True)
            self.assertEqual(result.returncode, expected)

    def test_fractional_cpu_time(self):
        sampler = SCRIPT.split("sample_idle_cpu() {", 1)[1].split("<<'PY'\n", 1)[1].split("\nPY\n", 1)[0]
        for clock in ("0:00", "01:02:03", "1-02:03:04"):
            output = io.StringIO()
            replies = ["2 1", f"2 {clock}.12", "2 1", f"2 {clock}.37"]
            with patch("sys.argv", ["-", "2", "1"]), patch("time.sleep"), \
                    patch("subprocess.check_output", side_effect=replies), \
                    contextlib.redirect_stdout(output):
                exec(sampler, {})
            self.assertEqual(output.getvalue(), "25.0\n")


if __name__ == "__main__":
    unittest.main()
