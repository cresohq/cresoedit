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
        self.assertEqual(args, [str(Path("/x/cresoedit")), str(Path("/proj")), str(Path("/proj/README.md"))])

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
        self.assertIn(f"--user-data-dir={Path('/t/Code-s1/user-data')}", command)
        self.assertEqual(command[-2:], [str(Path("/t/project")), str(Path("/t/project/README.md"))])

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
            self.assertEqual(env["XDG_RUNTIME_DIR"], str(Path(folder) / "runtime"))
            self.assertTrue((Path(folder) / "config" / "zed" / "settings.json").is_file())


class WindowsTests(unittest.TestCase):
    """The Windows backend without Windows: every Win32 call is replaced."""

    win = bench["load_windows"]()
    Proc = win["Proc"]
    Editor = win["WindowsEditor"]

    def test_a_process_belongs_by_profile_folder_on_its_command_line(self):
        belongs = self.win["belongs"]
        folder = Path(r"C:\T\Code-s1")
        self.assertTrue(belongs(r'"C:\Code.exe" --user-data-dir=C:\T\Code-s1\user-data', folder))
        self.assertTrue(belongs("code.exe --user-data-dir=c:/t/code-s1/user-data", folder))
        self.assertFalse(belongs(r"code.exe --user-data-dir=C:\T\Code-s10\user-data", folder))
        self.assertFalse(belongs(None, folder))

    def test_children_count_only_when_they_started_after_their_parent(self):
        Proc = self.Proc
        table = {
            10: Proc(10, 1, 100, "a", 0), 11: Proc(11, 10, 110, "b", 0), 12: Proc(12, 11, 120, "c", 0),
            # 13 names the reused ID 10 as parent but is older than 10: not part of the launch.
            13: Proc(13, 10, 50, "d", 0), 14: Proc(14, 10, 0, "", 0),
        }
        self.assertEqual(self.win["with_children"]({10}, table), {10, 11, 12})

    def test_members_are_job_processes_profile_matches_and_their_children(self):
        Proc = self.Proc
        table = {
            20: Proc(20, 1, 1000, "Code.exe", 0),
            21: Proc(21, 4, 1000, "crashpad.exe", 0),  # left the job, names the profile
            22: Proc(22, 21, 1001, "helper.exe", 0),
            23: Proc(23, 4, 10, "user-code.exe", 0),  # older than the launch: never read
            24: Proc(24, 4, 1000, "other.exe", 0),
        }
        lines = {21: r"crashpad.exe --database=C:\T\Code-s1\user-data\Crashpad", 24: "other.exe"}
        read = Mock(side_effect=lambda pid: lines.get(pid))
        members = self.win["launch_members"]([20], table, read, Path(r"C:\T\Code-s1"), 500)
        self.assertEqual(members, [20, 21, 22])
        self.assertNotIn(23, [call.args[0] for call in read.call_args_list])

    def test_idle_cpu_ignores_reused_process_ids(self):
        before = {(5, 100): 10_000_000, (6, 100): 0}
        after = {(5, 100): 30_000_000, (6, 999): 50_000_000}
        self.assertEqual(self.win["idle_cpu_percent"](before, after, 20), 10.0)

    def test_attach_follows_the_executable_and_its_children(self):
        Proc = self.Proc
        exe = r"C:\Programs\Zed\Zed.exe"
        table = {
            2: Proc(2, 1, 10, exe.lower(), 0), 3: Proc(3, 2, 11, r"C:\Windows\conhost.exe", 0),
            4: Proc(4, 1, 12, r"C:\Programs\Zed\bin\zed.exe", 0),
        }
        self.assertEqual(self.win["attach_tree"](table, Path(exe)), [2, 3])

    def test_launch_never_reaches_the_users_instance(self):
        Proc, Editor = self.Proc, self.Editor
        table = {2: Proc(2, 1, 10, r"C:\S\sublime_text.exe", 0)}
        sublime = Editor("Sublime Text", "sublime", (), Path(r"C:\S\sublime_text.exe"))
        code = Editor("Code", "electron", (), Path(r"C:\S\sublime_text.exe"))
        creso = Editor("CresoEdit", "native", (), Path(r"C:\C\cresoedit.exe"))
        blocker = self.win["launch_blocker"]
        self.assertIn("already running", blocker(sublime, table))
        # Zed hands even a launch with its own --user-data-dir to a running Zed.
        zed = Editor("Zed", "zed", (), Path(r"C:\S\sublime_text.exe"))
        self.assertIn("already running", blocker(zed, table))
        self.assertEqual(blocker(sublime, {}), "")
        self.assertEqual(blocker(code, table), "")
        self.assertIn("no isolated profile", blocker(creso, {}, honors=lambda exe: False))
        self.assertEqual(blocker(creso, {2: table[2]}, honors=lambda exe: True), "")

    def test_profile_support_is_found_across_read_blocks(self):
        with tempfile.TemporaryDirectory() as folder:
            exe = Path(folder) / "cresoedit.exe"
            exe.write_bytes(b"x" * 10 + b"CRESO_DEBUG_PROFILE" + b"y" * 10)
            self.assertTrue(self.win["honors_profile"](exe, chunk=16))
            exe.write_bytes(b"x" * 64 + b"CRESO_DEBUG_PROFIL")
            self.assertFalse(self.win["honors_profile"](exe, chunk=16))

    def test_profiles_and_commands(self):
        Editor = self.Editor
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            env = self.win["make_profile"](base, "native")
            self.assertEqual(env["CRESO_DEBUG_PROFILE"], str(base / "creso"))
            self.assertEqual(env["APPDATA"], str(base / "appdata"))
            config = base / "creso" / "cresoedit" / "config.toml"
            self.assertIn("onboarding_completed = true", config.read_text(encoding="utf-8"))
            self.assertEqual(self.win["make_profile"](base, "electron"), {})
            self.assertTrue((base / "user-data" / "User" / "settings.json").is_file())
            self.win["make_profile"](base, "zed")
            self.assertTrue((base / "zed" / "config" / "settings.json").is_file())
        code = Editor("Code", "electron", (), Path("Code.exe"))
        command = self.win["launch_command"](code, Path("T"), Path("P"), "README.md")
        self.assertIn(f"--user-data-dir={Path('T') / 'user-data'}", command)
        self.assertEqual(command[-2:], [str(Path("P")), str(Path("P") / "README.md")])
        zed = Editor("Zed", "zed", (), Path("Zed.exe"))
        self.assertEqual(self.win["launch_command"](zed, Path("T"), Path("P"), "R")[1:3],
                         ["--user-data-dir", str(Path("T") / "zed")])

    def test_overrides_fill_in_and_add_editors(self):
        Editor = self.Editor
        editors = [Editor("Zed", "zed", (r"%NO_SUCH_VARIABLE%\Zed.exe",)), Editor("Sublime Text", "sublime", ())]
        chosen = self.win["select_editors"](editors, {"zed": Path("Z.exe"), "cresoedit dev": Path("c.exe")})
        self.assertEqual([(e.name, e.kind, e.exe) for e in chosen], [
            ("Zed", "zed", Path("Z.exe")), ("Cresoedit Dev", "native", Path("c.exe")),
        ])
        self.assertEqual(self.win["select_editors"]([Editor("Zed", "zed", (r"%NO_SUCH_VARIABLE%\Zed.exe",))], {}), [])

    def test_labels_and_sizes(self):
        self.assertEqual(self.win["format_version"](0x10005F, 0x30000), "16.95.3")
        self.assertEqual(self.win["format_version"](0x30008, 0x10002), "3.8.1.2")
        self.assertEqual(self.win["windows_name"]("26100", "24H2"), "Windows 11 24H2 (build 26100)")
        self.assertEqual(self.win["windows_name"]("19045", ""), "Windows 10 (build 19045)")
        self.assertTrue(self.win["vm_hint"]("Microsoft Corporation", "Virtual Machine"))
        self.assertTrue(self.win["vm_hint"]("QEMU", "Standard PC"))
        self.assertFalse(self.win["vm_hint"]("ASUS", "ROG STRIX Z890"))
        folder = self.win["app_folder"]
        self.assertEqual(folder(Path("A/CresoEdit/bin/cresoedit.exe")), Path("A/CresoEdit"))
        self.assertEqual(folder(Path("A/Zed/Zed.exe")), Path("A/Zed"))
        with tempfile.TemporaryDirectory() as root:
            # A Cargo profile folder in any target dir (Pilot slot, triple): only the executable.
            release = Path(root) / "target" / "pilot-1" / "x86_64-pc-windows-msvc" / "release"
            release.mkdir(parents=True)
            (release / ".cargo-lock").write_text("")
            self.assertEqual(folder(release / "cresoedit.exe"), release / "cresoedit.exe")

    def test_cleanup_removes_read_only_files(self):
        with tempfile.TemporaryDirectory() as root:
            work = Path(root) / "work"
            (work / ".git" / "objects").mkdir(parents=True)
            packed = work / ".git" / "objects" / "pack.idx"
            packed.write_text("x")
            packed.chmod(0o444)
            self.win["remove_tree"](work)
            self.assertFalse(work.exists())

    def test_window_wait_reports_a_launch_that_exits_without_a_window(self):
        launch = SimpleNamespace(start=0.0, job=1, proc=Mock(poll=lambda: 0))
        fakes = {"visible_windows": lambda: [(9, 77)], "job_pids": lambda job: [], "members": lambda l: []}
        clock = iter([0.1, 0.2, 0.3])
        with patch.dict(self.win["wait_for_window"].__globals__, fakes), \
                patch("time.monotonic", side_effect=lambda: next(clock)), patch("time.sleep"):
            self.assertIsNone(self.win["wait_for_window"](launch, 5))
        fakes["job_pids"] = lambda job: [77]
        with patch.dict(self.win["wait_for_window"].__globals__, fakes), \
                patch("time.monotonic", return_value=0.5), patch("time.sleep"):
            self.assertEqual(self.win["wait_for_window"](launch, 5), 500)

    def test_attach_writes_private_working_set(self):
        Proc, Editor = self.Proc, self.Editor
        exe = Path(r"C:\Z\Zed.exe")
        table = {2: Proc(2, 1, 10, str(exe), 0)}
        # The second sample cannot read one process: it counts as incomplete, not as less memory.
        memory = iter([(100.0, 150.0, 0), (60.0, 90.0, 1), (100.0, 150.0, 0)])
        fakes = {"process_table": lambda: table, "memory_mib": lambda pids: next(memory),
                 "file_version": lambda path: "0.200.1", "log": Mock()}
        with patch.dict(self.win["attach"].__globals__, fakes), patch("time.sleep"):
            report, data = self.win["attach"]([Editor("Zed", "zed", (), exe)], SimpleNamespace(idle=1, scenario="Empty"), "m")
        self.assertIn("| Zed | 0.200.1 | 100.0 MiB | 150.0 MiB | 2/3 | 0.0 % |", report)
        self.assertIsNone(data["results"][0]["samples"][1]["private_ws_mib"])
        self.assertEqual(data["memory"], "private working set")


if __name__ == "__main__":
    unittest.main()
