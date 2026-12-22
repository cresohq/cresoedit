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

    def test_app_path_and_cresoedit_home_stay_isolated(self):
        creso = bench["CRESOEDIT"]
        moved = bench["with_app_paths"]([creso], {"cresoedit": Path("/tmp/b/CresoEdit.app")})
        self.assertEqual(moved[0].bundle, Path("/tmp/b/CresoEdit.app"))
        self.assertEqual(creso.bundle, Path("/Applications/CresoEdit.app"))
        with tempfile.TemporaryDirectory() as work:
            env = bench["launch_env"](creso, Path(work))
            self.assertEqual(env["HOME"], str(Path(work) / "home"))
            config = Path(work) / "home/Library/Application Support/cresoedit/config.toml"
            self.assertIn("onboarding_completed = true", config.read_text())
            self.assertIsNone(bench["launch_env"](bench["EDITORS"][0], Path(work)))
        args = bench["launch_args"](creso, Path("/x/cresoedit"), Path("/p"), Path("/proj"))
        self.assertEqual(args, ["/x/cresoedit", "/proj", "/proj/README.md"])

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


class LinuxTests(unittest.TestCase):
    """The Linux backend's pure parts; the launch itself needs Hyprland and real editors."""

    linux = bench["load_linux"]()

    def test_stat_and_smaps_parsing(self):
        stat = "123 (code (renderer)) S 77 1 1 0 -1 0 0 0 0 0 40 2 0 0"
        self.assertEqual(self.linux["parse_stat"](stat), (77, 42))
        smaps = "55a0-7ffe ---p 0 00:00 0 [rollup]\nRss:   2048 kB\nPss:   1024 kB\nPss_Anon: 9 kB\n"
        self.assertEqual(self.linux["parse_smaps_rollup"](smaps), (1024, 2048))

    def test_a_process_belongs_by_marker_or_profile_folder(self):
        belongs = self.linux["belongs"]
        env = b"HOME=/h\0CRESO_BENCH_MARKER=abc\0"
        self.assertTrue(belongs(env, b"", "abc", "/t/Zed-s1"))
        self.assertFalse(belongs(env, b"", "abcd", "/t/Zed-s1"))
        self.assertTrue(belongs(b"", b"code\0--user-data-dir=/t/Code-s1/user-data\0", "x", "/t/Code-s1"))
        # Chromium overwrites the environment; another run's folder must not match.
        self.assertFalse(belongs(b"", b"code\0--user-data-dir=/t/Code-s10/user-data\0", "x", "/t/Code-s1"))
        self.assertFalse(belongs(None, None, "x", "/t/Code-s1"))

    def test_children_of_members_count(self):
        parents = {10: 1, 11: 10, 12: 11, 20: 1}
        self.assertEqual(self.linux["with_children"]({10}, parents), {10, 11, 12})

    def test_dispatches_are_quoted_and_validated(self):
        line = self.linux["exec_dispatch"](["env", "A=/tmp/x y", "/opt/code", "--flag"])
        self.assertEqual(
            line, "hl.dsp.exec_cmd(\"env 'A=/tmp/x y' /opt/code --flag\", { workspace = \"special:bench silent\" })"
        )
        for bad in ('/tmp/a"b', "/tmp/a\\b", "/tmp/a\nb"):
            with self.assertRaises(ValueError):
                self.linux["exec_dispatch"](["/opt/code", bad])
        self.assertIn("address:0x5a1", self.linux["close_dispatch"]("0x5a1"))
        with self.assertRaises(ValueError):
            self.linux["close_dispatch"]('0x1" }) hl.dsp.exit({')

    def test_app_overrides(self):
        parse = self.linux["parse_app_overrides"]
        self.assertEqual(parse(["Zed=~/z/zed-editor"]), {"zed": Path("~/z/zed-editor").expanduser()})
        for bad in ("Zed", "=/x", "Zed="):
            with self.assertRaises(ValueError):
                parse([bad])

    def test_overrides_fill_in_and_add_editors(self):
        Editor = self.linux["LinuxEditor"]
        editors = [Editor("Zed", "zed", ("/nonexistent/zed-editor",)), Editor("Sublime Text", "sublime", ())]
        chosen = self.linux["select_editors"](
            editors, {"zed": Path("/opt/zed"), "my code": Path("/opt/mycode")}
        )
        self.assertEqual([(e.name, e.kind, e.exe) for e in chosen], [
            ("Zed", "zed", Path("/opt/zed")), ("My Code", "electron", Path("/opt/mycode")),
        ])

    def test_electron_profile_lives_in_the_launch_folder(self):
        Editor = self.linux["LinuxEditor"]
        code = Editor("Code", "electron", (), Path("/opt/code/code"))
        command = self.linux["launch_command"](code, Path("/t/Code-s1"), Path("/t/project"), "README.md")
        self.assertIn("--user-data-dir=/t/Code-s1/user-data", command)
        self.assertEqual(command[-2:], ["/t/project", "/t/project/README.md"])

    def test_cresoedit_profile_skips_the_first_run_setup(self):
        with tempfile.TemporaryDirectory() as folder:
            self.linux["make_profile"](Path(folder), "native")
            config = Path(folder) / "config" / "cresoedit" / "config.toml"
            self.assertIn("onboarding_completed = true", config.read_text())

    def test_profile_keeps_the_compositor_reachable(self):
        with tempfile.TemporaryDirectory() as folder, \
                patch.dict("os.environ", {"XDG_RUNTIME_DIR": "/run/user/1", "WAYLAND_DISPLAY": "wayland-1"}):
            env = self.linux["make_profile"](Path(folder), "zed")
            self.assertEqual(env["WAYLAND_DISPLAY"], "/run/user/1/wayland-1")
            self.assertEqual(env["XDG_RUNTIME_DIR"], f"{folder}/runtime")
            self.assertTrue((Path(folder) / "config" / "zed" / "settings.json").is_file())


if __name__ == "__main__":
    unittest.main()
