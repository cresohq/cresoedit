#!/usr/bin/env python3
"""Tests for the reference screenshots, without a desktop. Run with python3 -I."""

import importlib.util
import json
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("reference_screenshots",
                                              Path(__file__).with_name("reference-screenshots.py"))
shots = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = shots
spec.loader.exec_module(shots)
views = shots.views

WIDTH, HEIGHT = 8, 6
CHECKSUM = "a" * 64


def picture(*points):
    """A black picture with white pixels at these places."""
    pixels = bytearray(WIDTH * HEIGHT * 3)
    for x, y in points:
        pixels[(y * WIDTH + x) * 3] = 255
    return bytes(pixels)


class PictureTests(unittest.TestCase):
    def test_a_picture_is_ready_when_it_stays_or_blinks(self):
        a, b, c = b"a", b"b", b"c"
        for name, seen, ready in (
            ("still", [a, a, a], a),
            ("blinking", [a, a, b, b, a], b),
            ("the same state wherever it starts", [b, a, a, b], b),
            ("one change at the end", [a, a, a, b], None),
            ("one change at the start", [a, b, b, b], None),
            ("three pictures", [a, b, c, a], None),
        ):
            self.assertEqual(shots.steady_picture(seen), ready, name)

    def test_the_changed_area_surrounds_all_differences(self):
        self.assertIsNone(shots.changed_area(picture((1, 1)), picture((1, 1)), WIDTH))
        self.assertEqual(shots.changed_area(picture(), picture((2, 1), (6, 4)), WIDTH), (2, 1, 5, 4))
        self.assertEqual(shots.changed_area(picture((7, 5)), picture(), WIDTH), (7, 5, 1, 1))

    def test_named_parts_are_left_out(self):
        parts = [("clock", 2, 1, 3, 2)]
        hidden, visible = picture((2, 1), (4, 2)), picture((5, 1))
        self.assertEqual(shots.without(hidden, WIDTH, parts), picture())
        self.assertEqual(shots.without(visible, WIDTH, parts), visible)


class CompareTests(unittest.TestCase):
    def compare(self, before, after, changing=None):
        """Compares two sets of name → picture."""
        with tempfile.TemporaryDirectory() as folder:
            roots = []
            for name, files in (("before", before), ("after", after)):
                root = Path(folder, name)
                (root / "dark").mkdir(parents=True)
                (root / "views.json").write_text(json.dumps({"changing": changing or {}}))
                for view, pixels in files.items():
                    (root / "dark" / f"{view}.webp").write_bytes(pixels)
                roots.append(root)
            with patch.object(shots, "read_picture", lambda path: (WIDTH, HEIGHT, path.read_bytes())):
                return [line.replace(folder, "").replace("\\", "/")
                        for line in shots.compare_folders(*roots, None)]

    def test_equal_sets_differ_in_nothing(self):
        self.assertEqual(self.compare({"menu": picture((1, 1))}, {"menu": picture((1, 1))}), [])

    def test_differences_and_missing_pictures_are_named(self):
        self.assertEqual(self.compare({"menu": picture(), "old": picture()},
                                      {"menu": picture((3, 2)), "new": picture()}),
                         ["dark/old.webp: only in /before", "dark/new.webp: only in /after",
                          "dark/menu.webp: differs in 1x1 at 3,2"])

    def test_a_clock_counts_only_outside_its_place(self):
        changing = {"menu": [["clock", 3, 2, 1, 1]]}
        self.assertEqual(self.compare({"menu": picture()}, {"menu": picture((3, 2))}, changing), [])
        self.assertEqual(self.compare({"menu": picture()}, {"menu": picture((3, 2), (4, 2))}, changing),
                         ["dark/menu.webp: differs in 1x1 at 4,2"])


class ViewTests(unittest.TestCase):
    def test_every_view_has_its_own_name_and_a_valid_config(self):
        names = [view.name for view in views.VIEWS]
        self.assertEqual(len(names), len(set(names)))
        for view in views.VIEWS:
            for theme, theme_id in shots.THEMES.items():
                config = tomllib.loads(shots.config_text(view, theme))
                self.assertEqual(config["theme_id"], theme_id, view.name)
                self.assertFalse(config["auto_check_updates"], view.name)

    def test_opened_files_exist_and_changing_parts_are_on_the_screen(self):
        for view in views.VIEWS:
            for name in view.open:
                self.assertIn(name, views.FILES, view.name)
            for _, x, y, width, height in view.changing:
                self.assertLessEqual(x + width, shots.desk.WIDTH, view.name)
                self.assertLessEqual(y + height, shots.desk.HEIGHT, view.name)

    def test_a_key_is_released_after_its_modifiers_went_down(self):
        self.assertEqual(views.press("ctrl+shift+p").args,
                         ("-M", "ctrl", "-M", "shift", "-k", "p", "-m", "shift", "-m", "ctrl", "-s", "120"))

    def test_the_project_is_the_same_every_time(self):
        with tempfile.TemporaryDirectory() as folder:
            commits = []
            for name in ("one", "two"):
                views.write_project(Path(folder, name))
                commits.append(subprocess.run(["git", "-C", str(Path(folder, name)), "rev-parse", "main", "tides"],
                                              capture_output=True, check=True, text=True).stdout)
            self.assertEqual(*commits)

    @unittest.skipIf(sys.platform == "win32", "a shell script")
    def test_the_github_program_answers_only_what_it_knows(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder, "gh")
            views.write_gh(program)
            answer = subprocess.run([program, "pr", "list", "--json", "number"], capture_output=True, check=True)
            self.assertEqual([pull["number"] for pull in json.loads(answer.stdout)], [12, 11])
            self.assertEqual(subprocess.run([program, "auth", "login"], capture_output=True).returncode, 1)


class PackageTests(unittest.TestCase):
    def test_a_wrong_package_is_refused_and_deleted(self):
        package = shots.Package("creso.test", "1.0.0", CHECKSUM, "home/test.zip")
        with tempfile.TemporaryDirectory() as folder, patch.object(shots, "PACKAGES", (package,)):
            path = Path(folder, "creso.test-1.0.0.zip")
            path.write_bytes(b"something else")
            with self.assertRaisesRegex(shots.Failure, "not the expected package"):
                shots.fetch_packages(Path(folder))
            self.assertFalse(path.exists())


if __name__ == "__main__":
    unittest.main()
