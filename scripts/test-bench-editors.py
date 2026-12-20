#!/usr/bin/env python3
"""Tests for the read-only editor benchmark. Run with python3 -I."""

import json
import runpy
import tempfile
import unittest
from pathlib import Path, PurePosixPath
from subprocess import CompletedProcess
from types import SimpleNamespace
from unittest.mock import Mock, patch


bench = runpy.run_path(str(Path(__file__).with_name("bench-editors.py")))
Process = bench["Process"]


class LaunchTests(unittest.TestCase):
    def test_invalid_idle_rejected_before_launch(self):
        for value in ("0", "-1", "nan", "inf"):
            with patch("sys.argv", ["bench", "--idle", value]), patch("sys.stderr"), \
                    patch("subprocess.Popen") as launch, self.assertRaises(SystemExit) as error:
                bench["main"]()
            self.assertEqual(error.exception.code, 2)
            launch.assert_not_called()

    def test_cleanup_and_memory_results(self):
        run = bench["bench_editor"]
        args = SimpleNamespace(runs=0, mem_runs=2, timeout=1, warmup_settle=0, settle=0, idle=1)
        for samples in ([None, 42], [None, None], [KeyboardInterrupt()]):
            stop = Mock()
            helpers = dict(
                bundle_info=lambda app: (self.exe, "1"), bundle_mib=lambda app: 1,
                running_from=lambda exe: [], launch_args=lambda *args: [],
                wait_for_window=lambda *args: True, tree=lambda pid: [pid],
                alive=lambda pid: True, rss_mib=lambda pids: 1, cpu_seconds=lambda pids: 0,
                stop=stop, kill_strays=Mock(), log=Mock(), footprint_mib=Mock(side_effect=samples),
            )
            with tempfile.TemporaryDirectory() as work, patch.dict(run.__globals__, helpers), \
                    patch("time.sleep"), patch("subprocess.Popen") as launch:
                self.exe = Path(work) / "editor"
                if isinstance(samples[0], KeyboardInterrupt):
                    with self.assertRaises(KeyboardInterrupt):
                        run(bench["CRESOEDIT"], args, Path(work), Path(work))
                else:
                    result = run(bench["CRESOEDIT"], args, Path(work), Path(work))
                    self.assertEqual(result.footprint_mib, [x for x in samples if x])
                    self.assertEqual(bool(result.error), not any(samples))
                self.assertEqual(stop.call_count, launch.call_count)
                self.assertEqual(stop.call_count, len(samples) + 1)


class AttachTests(unittest.TestCase):
    def setUp(self):
        self.app = PurePosixPath("/Applications/Visual Studio Code.app")
        self.exe = self.app / "Contents/MacOS/Code"
        self.helper = self.app / "Contents/Frameworks/crashpad"

    def test_discovers_descendants_and_detached_helpers(self):
        processes = {
            2: Process(2, 1, "start", str(self.exe), 0),
            3: Process(3, 2, "start", str(self.exe), 0),
            4: Process(4, 3, "start", "/usr/local/bin/language-server", 0),
            5: Process(5, 1, "start", str(self.helper), 0),
            6: Process(6, 5, "start", "/usr/bin/helper", 0),
            7: Process(7, 1, "start", "/Applications/Other.app/Contents/Frameworks/crashpad", 0),
        }
        roots, members = bench["editor_processes"](processes, self.app, self.exe)
        self.assertEqual(roots, {2, 3})
        self.assertEqual([proc.pid for proc in members], [2, 3, 4, 5, 6])
        del processes[2], processes[3]
        self.assertEqual(bench["editor_processes"](processes, self.app, self.exe), (set(), []))

    def test_incomplete_footprint_and_reused_pid(self):
        before = [Process(2, 1, "original start", str(self.exe), 40)]
        after = [Process(2, 1, "different start", str(self.exe), 51)]
        result = bench["attach_sample"]({2}, before, after, {2: 1000}, 10)
        self.assertIsNone(result["footprint_bytes"])
        self.assertIsNone(result["idle_cpu_percent"])

    def test_snapshot_preserves_spaces_in_executable_paths(self):
        row = f"  2     1 Fri Dec  4 13:37:42 2026       1-02:03:04.25 {self.exe}\n"
        with patch("subprocess.run", return_value=CompletedProcess([], 0, stdout=row)):
            self.assertEqual(
                bench["process_snapshot"](),
                {2: Process(2, 1, "Fri Dec 4 13:37:42 2026", str(self.exe), 93784.25)},
            )

    def test_sums_memory_and_cpu_of_stable_processes(self):
        before = [Process(2, 1, "start", str(self.exe), 40), Process(3, 2, "start", "node", 50)]
        after = [Process(2, 1, "start", str(self.exe), 41), Process(3, 2, "start", "node", 51)]
        result = bench["attach_sample"]({2}, before, after, {2: 1000, 3: 500}, 10)
        self.assertEqual(result["footprint_bytes"], 1500)
        self.assertEqual(result["idle_cpu_percent"], 20)

    def test_launch_requires_success_and_complete_memory_data(self):
        complete = '{"processes":[{"pid":2,"auxiliary":{"phys_footprint":1048576}}]}'
        for status, data, pids, expected in (
            (1, complete, [2], None), (0, "", [2], None),
            (0, complete, [2, 3], None), (0, complete, [2], 1.0),
        ):
            def capture(args, **kwargs):
                Path(args[args.index("-j") + 1]).write_text(data)
                return CompletedProcess(args, status, stderr="failure")

            with patch("subprocess.run", side_effect=capture):
                self.assertEqual(bench["footprint_mib"](pids), expected)
                if status:
                    # Attach can still report complete samples for other editors.
                    self.assertEqual(bench["physical_footprints"]({2, 3}), {2: 1048576})

    def test_footprint_reads_kernel_physical_counter(self):
        fixture = {
            "processes": [
                {"pid": 2, "footprint": 90, "auxiliary": {"phys_footprint": 100}},
                {"pid": 3, "footprint": 900, "auxiliary": {}},
            ]
        }

        def capture(args, **kwargs):
            output = Path(args[args.index("-j") + 1])
            output.write_text(json.dumps(fixture))
            return CompletedProcess(args, 0)

        with patch("subprocess.run", side_effect=capture):
            self.assertEqual(bench["physical_footprints"]({2, 3}), {2: 100})

    def test_three_samples_write_reports_without_launching_an_editor(self):
        run = bench["bench_running"]
        editor = bench["CRESOEDIT"]
        snapshot = {2: Process(2, 1, "start", str(self.exe), 40)}
        fake_measurements = {
            "bundle_info": lambda app: (self.exe, "1.5"),
            "process_snapshot": lambda: snapshot,
            "physical_footprints": lambda pids: {2: 1000},
            "machine_label": lambda: "test machine",
        }
        with (
            tempfile.TemporaryDirectory() as work,
            patch.dict(run.__globals__, fake_measurements),
            patch("time.sleep"),
            patch("time.monotonic", side_effect=range(30)),
            patch("subprocess.Popen", side_effect=AssertionError("unexpected app launch")),
        ):
            path = Path(work)
            args = bench["argparse"].Namespace(out=path, idle=10, scenario="Empty window")
            self.assertEqual(run([editor], args, "test"), 0)
            report = json.loads((path / "attach-test.json").read_text())
            self.assertEqual(report["scenario"], "Empty window")
            self.assertEqual(len(report["results"][0]["samples"]), 3)
            self.assertIn("3/3", (path / "attach-test.md").read_text())


if __name__ == "__main__":
    unittest.main()
