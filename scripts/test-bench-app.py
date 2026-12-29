#!/usr/bin/env python3
"""Tests for the comparison of two CresoEdit builds. Run with python3 -I."""

import contextlib
import importlib.util
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("bench_app", Path(__file__).with_name("bench-app.py"))
bench = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = bench
spec.loader.exec_module(bench)
desk = bench.desk


def fdinfo(driver, client, *regions):
    lines = [f"pos:\t0\ndrm-driver:\t{driver}\ndrm-client-id:\t{client}"]
    lines += [f"drm-total-{name}:\t999 MiB\ndrm-resident-{name}:\t{size}" for name, size in regions]
    return "\n".join(lines) + "\n"


class ReadingTests(unittest.TestCase):
    def test_memory_needs_both_values(self):
        text = "00400000-7fff ---p 0 00:00 0 [rollup]\nRss: 9 kB\nPss: 200 kB\nPss_Dirty: 5 kB\nPss_Anon: 80 kB\n"
        self.assertEqual(desk.parse_memory(text), (200, 80))
        for broken in ("", "Pss: 200 kB\n"):
            with self.assertRaises(bench.BenchError):
                desk.parse_memory(broken)

    def test_graphics_buffers_count_each_client_once(self):
        first = fdinfo("i915", 7, ("system0", "2048 KiB"), ("local0", "1 MiB"))
        texts = [first, first, fdinfo("i915", 8, ("system0", "512")), fdinfo("amdgpu", 7, ("vram", "4 KiB")),
                 "pos:\t0\nflags:\t02\n", "drm-driver:\tnvidia-drm\ndrm-client-id:\t3\n"]
        self.assertEqual(desk.graphics_bytes(texts), {"i915": 3 * 2**20 + 512, "amdgpu": 4096})
        self.assertEqual(desk.graphics_bytes([]), {})

    def test_apps_known_to_the_accessibility_registry(self):
        empty = "method return time=1 sender=:1.1 -> destination=:1.3 serial=5 reply_serial=2\n   array [\n   ]\n"
        app = ('      struct {\n         string ":1.0"\n'
               '         object path "/org/a11y/atspi/accessible/root"\n      }\n')
        self.assertEqual(desk.accessible_apps(empty), 0)
        self.assertEqual(desk.accessible_apps(empty.replace("   ]", app + "   ]")), 1)

    def test_cpu_meter_keeps_ended_threads(self):
        meter = desk.CpuMeter({(1, 1): 100, (1, 2): 50})
        meter.add({(1, 1): 130, (1, 2): 60, (1, 3): 5})
        meter.add({(1, 1): 140})  # threads 2 and 3 ended
        meter.add({(1, 1): 140, (1, 2): 7})  # number 2 used again
        self.assertEqual(meter.used, 30 + 10 + 5 + 10 + 7)
        meter = desk.CpuMeter({(1, 1): 100})
        meter.add({(1, 1): 20})
        self.assertEqual(meter.used, 20)


    def test_frames_of_a_click_end_before_the_next_cause(self):
        trace = "\n".join([
            "[23:59:59.990000] wl_pointer#21.button(8, 1, 272, 1)",
            "[23:59:59.992000] {mesa vk display queue}  -> wl_surface#24.commit()",  # pressed
            "[10:00:01.000000] wl_pointer#21.button(9, 2, 272, 0)",
            "[10:00:01.003000] {mesa vk display queue}  -> wl_surface#24.damage_buffer(0, 0, 9, 9)",
            "[10:00:01.004000] {mesa vk display queue}  -> wl_surface#24.commit()",
            "[10:00:01.040500]  -> wl_surface#24.commit()",
            "[10:00:01.500000]  -> wl_surface#24.commit()",  # the caret
            "[10:00:01.516000]  -> wl_surface#24.commit()",
            "a line of the app's own log",
            "[10:00:02.000000] wl_pointer#21.button(10, 3, 272, 0)",
        ])
        clicks = [[round(frame, 3) for frame in frames] for frames in desk.frame_times(trace)]
        self.assertEqual(clicks, [[4.0, 40.5], []])


class CalculationTests(unittest.TestCase):
    def test_cpu_per_key_leaves_out_idle_work(self):
        # 1.2 s while typing for 5 s, 20 ms/s without typing: 1.1 s for 100 keys.
        self.assertAlmostEqual(bench.cpu_per_key(1_200_000_000, 5, 40_000_000, 2, 100), 11.0)
        with self.assertRaises(bench.BenchError):
            bench.cpu_per_key(100, 5, 40, 2, 100)

    def test_builds_alternate_and_swap_the_first_place(self):
        order = [build for run in range(4) for build in bench.build_order(run)]
        self.assertEqual(order, ["before", "after", "after", "before"] * 2)

    def test_summary_and_failed_runs(self):
        self.assertEqual(bench.summary([3.0, 1.0, 2.0, 10.0]), {"median": 2.5, "min": 1.0, "max": 10.0})
        for samples in ([], [None], [1.0, None]):
            self.assertIsNone(bench.summary(samples))
        self.assertEqual(bench.cell([12.34, 10.0, 11.0], 1), "11.0 (10.0–12.3)")
        self.assertEqual(bench.cell([1.0, None, None], 1), "failed (2 of 3 runs)")
        self.assertEqual(bench.cell([], 1), "failed")

    def test_change_is_marked_only_outside_the_range(self):
        def change(before, after):
            found = bench.compare(bench.summary(before), bench.summary(after), len(before))
            return bench.change_cell(found, 1)

        self.assertEqual(change([10, 11, 12], [5, 6, 7]), "**−5.0 (−45.5 %)**")
        self.assertEqual(change([10, 11, 12], [13, 22, 23]), "**+11.0 (+100.0 %)**")
        self.assertEqual(change([10, 11, 12], [12, 13, 14]), "+2.0 (+18.2 %)")
        self.assertEqual(change([10, 11, 12], [10, 11, 12]), "0.0 (0.0 %)")
        self.assertEqual(change([10, 11], [5, 6]), "−5.0 (−47.6 %)")
        self.assertEqual(change([10, 11, 12], [5, None, 6]), "–")

    def test_table_shows_failures_and_never_a_zero_for_them(self):
        scenario = next(s for s in bench.SCENARIOS if s.name == "type-rust")
        samples = {"type-rust": {"cpu_per_key": {"before": [8.0, 8.2, 8.1], "after": [None, 5.0, 5.0]}}}
        row = bench.table([scenario], samples, 3).splitlines()[2]
        self.assertEqual(row, "| Typing, small Rust file | CPU time per typed key, ms | 8.10 (8.00–8.20) "
                              "| failed (1 of 3 runs) | – |")


class ScenarioTests(unittest.TestCase):
    def test_choice_of_scenarios(self):
        with tempfile.NamedTemporaryFile() as exe:
            os.chmod(exe.name, 0o755)
            args = bench.parse_args([exe.name, exe.name, "--scenario", "chats", "--scenario", "big-file"])
            self.assertEqual((args.scenario, args.runs, args.accessibility), (["chats", "big-file"], 5, "off"))
            for wrong in (["--scenario", "nothing"], ["--runs", "0"], ["--json", "/missing/folder/x.json"]):
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    bench.parse_args([exe.name, exe.name, *wrong])
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            bench.parse_args(["/missing/cresoedit", "/missing/cresoedit"])

    def test_generated_files(self):
        source = bench.rust_source(1000)
        self.assertTrue(1000 <= len(source) < 1100)
        self.assertTrue(source.startswith("fn line_0(value: usize) -> usize {\n"))
        # The FNV-1a value the app computes for this text.
        self.assertEqual(bench.workspace_hash("a"), 0xAF63DC4C8601EC8C)
        store = bench.chat_store(Path("/p"))
        self.assertEqual([len(chat["messages"]) for chat in store["chats"]], [300] * 3)
        newest = max(store["chats"], key=lambda chat: chat["opened_at_ms"])
        self.assertEqual(newest["id"], "bench-2")
        waiting = [chat["id"] for chat in bench.chat_store(Path("/p"), streaming=1)["chats"]
                   if chat.get("queue")]
        self.assertEqual(waiting, [store["chats"][-1]["id"]])
        answer = bench.chat_store(Path("/p"), bench.long_chat_message)["chats"][0]["messages"][1]["text"]
        self.assertGreater(len(answer), 4096)  # the app keeps parsed text only of answers over 4 KB
        self.assertGreaterEqual(answer[answer.index("```rust"):answer.rindex("```")].count("\n"), 60)
        self.assertEqual(answer.count("\n| `src/"), bench.TABLE_ROWS)

    def test_chats_of_newer_builds_are_found_in_their_store(self):
        with tempfile.TemporaryDirectory() as folder:
            data = Path(folder) / "data" / "cresoedit"
            self.assertFalse(bench.queue_in_chat_files(data, 1))
            project = data / "chats" / "projects" / "1"
            project.mkdir(parents=True)
            (project / "project.json").write_text('{"format":1}')
            (project / "taken.json").write_text('{"format":1,"files":{}}')
            for name, chat in (("a", {"id": "new", "opened_at_ms": 2}),
                               ("b", {"id": "old", "opened_at_ms": 1, "archived": True})):
                (project / f"{name}.json").write_text(
                    json.dumps({"format": 1, "chat": chat, "queued": 0}) + '\n{"messages":[]}')
            self.assertTrue(bench.queue_in_chat_files(data, 1))
            header, body = (project / "a.json").read_text().split("\n")
            self.assertEqual((json.loads(header)["queued"], json.loads(body)["queue"]), (1, bench.QUEUE))
            self.assertNotIn("queue\"", (project / "b.json").read_text())
            self.assertEqual(bench.archived_ids(SimpleNamespace(base=Path(folder))), ["old"])

    def test_archive_clicks_have_to_hit_the_open_chat(self):
        for archived, error in ((["bench-1"], None), (["bench-0"], "not the open chat bench-1"),
                                ([], "did not archive")):
            session, clicked = Mock(), []
            session.pointer.click.side_effect = lambda clicked=clicked, ids=archived: clicked.extend(ids)
            clock = iter(range(100))
            with patch.object(bench, "archived_ids", lambda _app, clicked=clicked: ["bench-2", *clicked]), \
                    patch("time.sleep"), patch("time.monotonic", lambda clock=clock: next(clock)):
                if error:
                    with self.assertRaisesRegex(bench.BenchError, error):
                        bench.archive_open_chat(session, Mock(), 1)
                else:
                    bench.archive_open_chat(session, Mock(), 1)
            session.pointer.move.assert_called_once_with(*bench.CHAT_ARCHIVE_BUTTONS[1])

    def test_typed_text_has_to_arrive(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "code.rs"
            file.write_bytes(bench.TYPED.encode() + b"old")
            self.assertTrue(bench.typed_arrived(file, b"old"))
            for content in (b"old", bench.TYPED[1:].encode() + b"old", b"old" + bench.TYPED.encode()):
                file.write_bytes(content)
                self.assertFalse(bench.typed_arrived(file, b"old"))

    def type_with(self, content_after):
        """Runs the typing measurement; `content_after(reads)` is what the app has saved by then."""
        clock, reads = [0.0], [0]
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "code.rs"
            file.write_bytes(b"old")

            def cpu(_pids):
                reads[0] += 1
                file.write_bytes(content_after(clock[0]))
                return {(1, 1): int(clock[0] * 1e9)}  # one core busy all the time

            got = {}
            idle = patch.object(bench, "cpu_per_key", side_effect=lambda used, *_: used / 1e9)
            with patch.object(desk, "thread_cpu", cpu), idle, patch("subprocess.Popen"), \
                    patch("time.sleep", lambda seconds: clock.__setitem__(0, clock[0] + seconds)), \
                    patch("time.monotonic", lambda: clock[0]):
                try:
                    bench.measure_typing(Mock(), Mock(), got, file)
                finally:
                    self.assertEqual(file.read_bytes(), b"old")
        return got["cpu_per_key"]

    def test_work_after_the_last_key_counts_until_the_text_arrived(self):
        done = bench.TYPED.encode() + b"old"
        used = self.type_with(lambda now: done if now >= 15 else b"old")
        # Typing starts after 5.3 s and the slow app saves the text at 15 s.
        self.assertAlmostEqual(used, 15 - 5.3 + 0.5, delta=0.3)

    def test_text_that_never_arrives_fails(self):
        with self.assertRaisesRegex(bench.BenchError, "did not arrive in code.rs"):
            self.type_with(lambda now: b"lost keys")

    def test_failed_chat_steps_leave_no_values(self):
        session = Mock()
        session.memory.return_value = {"pss": 1.0, "anon": 1.0, "graphics": 1.0, "drivers": ["i915"]}
        session.screenshot.return_value = b"never changes"
        got = {}
        with patch("time.sleep"), self.assertRaisesRegex(bench.BenchError, "did not scroll"):
            bench.measure_chats(session, Mock(), got, Path("/x"))
        self.assertEqual(got, {})

    def test_failed_launch_keeps_what_it_measured_and_stops_the_app(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            session = Mock(root=root)
            session.make_profile.side_effect = desk.Session.make_profile
            session.wait_for_window.return_value = 180.0
            session.memory.return_value = {"pss": 100.0, "anon": 50.0}  # no graphics buffers
            with patch("time.sleep"):
                got, error = bench.measure(session, bench.SCENARIOS[0], Path("/x"), root)
            self.assertEqual((got["startup"], got["pss"]), (180.0, 100.0))
            self.assertNotIn("graphics", got)
            self.assertIn("graphics driver", error)
            session.stop_app.assert_called_once()
            self.assertEqual(list(root.iterdir()), [])


@unittest.skipIf(os.name == "nt", "the benchmark uses POSIX paths and signals")
class SessionTests(unittest.TestCase):
    def test_environment_does_not_lead_back_to_the_desktop(self):
        env = desk.session_env(Path("/w"), {
            "PATH": "/usr/bin", "HOME": "/home/me", "DISPLAY": ":0", "WAYLAND_DISPLAY": "wayland-1",
            "SWAYSOCK": "/run/s", "HYPRLAND_INSTANCE_SIGNATURE": "x", "XDG_RUNTIME_DIR": "/run/user/1",
            "XDG_DATA_DIRS": "/usr/share", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1/bus",
            "CRESO_LOG": "trace", "WLR_RENDER_DRM_DEVICE": "/dev/dri/renderD129",
        })
        for name in ("DISPLAY", "WAYLAND_DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "XDG_DATA_DIRS", "CRESO_LOG"):
            self.assertNotIn(name, env)
        for name in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "SWAYSOCK", "TMPDIR"):
            self.assertTrue(env[name].startswith("/w/"), name)
        self.assertEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/w/rt/bus")
        self.assertEqual(env["WLR_RENDER_DRM_DEVICE"], "/dev/dri/renderD129")
        self.assertEqual(env["PATH"], "/usr/bin")

    @unittest.skipUnless(sys.platform.startswith("linux"), "reads /proc")
    def test_close_stops_marked_processes_and_deletes_the_folder(self):
        proc = bench.proc
        with subprocess.Popen(["sleep", "60"], start_new_session=True) as other:
            try:
                for error in (None, bench.BenchError, KeyboardInterrupt):
                    handler = signal.getsignal(signal.SIGINT)
                    with patch.object(desk.Session, "start", start_without_sway), \
                            contextlib.suppress(bench.BenchError, KeyboardInterrupt), \
                            desk.Session(proc, False) as session:
                        root, marker = session.root, session.markers[0]
                        self.assertTrue(proc.marked_pids(marker, root))
                        if error:
                            raise error
                    self.assertFalse(root.exists())
                    self.assertEqual(proc.marked_pids(marker, root), [])
                    self.assertIs(signal.getsignal(signal.SIGINT), handler)
                    self.assertIsNone(other.poll())
            finally:
                other.kill()

    def test_ends_with_an_error_code_when_a_measurement_failed(self):
        scenario = bench.SCENARIOS[3]
        for errors, code in (([], 0), ([{"scenario": "type-rust", "build": "after", "run": 1, "error": "x"}], 1)):
            values = [8.0, None if errors else 8.0]
            results = {
                "date": "now", "machine": "m", "commit": "c", "load": [0, 0], "drivers": ["i915"],
                "builds": {name: {"path": "/x", "sha256": "0" * 64, "bytes": 1} for name in bench.BUILDS},
                "samples": {scenario.name: {"cpu_per_key": {"before": [8.0, 8.0], "after": values}}},
                "errors": errors,
            }
            args = SimpleNamespace(scenario=[scenario.name], json=None, runs=2, accessibility="off")
            output = io.StringIO()
            with patch.object(bench, "parse_args", return_value=args), patch.object(sys, "platform", "linux"), \
                    patch("shutil.which", return_value="/x"), patch.object(signal, "signal"), \
                    patch.object(bench, "bench", return_value=results), contextlib.redirect_stdout(output):
                self.assertEqual(bench.main([]), code)
            self.assertEqual("failed (1 of 2 runs)" in output.getvalue(), bool(errors))


def start_without_sway(session):
    """Starts a process that leaves its parent, like a helper of the app."""
    session.root = Path(tempfile.mkdtemp(prefix="creso-bench-test-"))
    process, marker = session.spawn(["sh", "-c", "setsid sleep 60 & exit"], dict(os.environ), "log")
    process.wait()


if __name__ == "__main__":
    unittest.main()
