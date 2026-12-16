"""Regression tests for the actual shell benchmark helpers."""

import contextlib
import io
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch


SCRIPT = Path(__file__).with_name("bench.sh").read_text()


class BenchTests(unittest.TestCase):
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
