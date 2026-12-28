#!/usr/bin/env python3
"""Tests for scripts/check-kit.py. Run with python3 -I."""

import importlib.util
import sys
import unittest
from pathlib import Path

# Loading check-kit.py as a module must not leave a __pycache__ folder in scripts/.
sys.dont_write_bytecode = True

SPEC = importlib.util.spec_from_file_location("check_kit", Path(__file__).resolve().parent / "check-kit.py")
check_kit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_kit)


def manifest(name, **more):
    return {
        "package": {"name": name, "license": "Apache-2.0", "publish": False},
        "lints": {"rust": {"unused_must_use": "deny"}},
        **more,
    }


class KitTests(unittest.TestCase):
    def dependency(self, key, value, table="dependencies"):
        kit = {
            "creso-kit": manifest("creso-kit", **{table: {key: value}}),
            "creso-kit-base": manifest("creso-kit-base"),
        }
        return check_kit.manifest_errors(kit)

    def test_published_crates_and_crates_of_the_kit_are_fine(self):
        for key, value in (
            ("serde", "1"),
            ("serde", {"version": "1", "features": ["derive"]}),
            ("gpui_base", {"path": "../creso-kit-base", "package": "creso-kit-base"}),
            ("creso-kit", {"path": ".", "features": ["test-support"]}),
        ):
            self.assertEqual(self.dependency(key, value), [], key)

    def test_everything_else_is_refused(self):
        for key, value in (
            ("creso-core", {"path": "../../crates/creso-core"}),
            ("text", {"path": "../creso-kit-gone"}),
            ("zbus", {"path": "../../vendor/zbus"}),
            ("serde", {"workspace": True}),
            ("wgpu", {"git": "https://example.com/wgpu"}),
            ("gpui", "0.3"),
            ("engine", {"version": "0.3", "package": "gpui_util"}),
            ("creso-extension-api", "1"),
        ):
            for table in ("dependencies", "dev-dependencies", "build-dependencies"):
                self.assertEqual(len(self.dependency(key, value, table)), 1, (key, table))

    def test_dependencies_of_one_system_are_checked(self):
        kit = {"creso-kit": manifest(
            "creso-kit", target={"cfg(windows)": {"dependencies": {"creso-core": {"path": "../../crates/creso-core"}}}}
        )}
        self.assertEqual(len(check_kit.manifest_errors(kit)), 1)

    def test_manifests_must_agree(self):
        other_lints = {**manifest("creso-kit-base"), "lints": {"rust": {}}}
        published = manifest("creso-kit-base")
        del published["package"]["publish"]
        for folder, crate in (
            ("creso-kit-base", other_lints),
            ("creso-kit-base", published),
            ("creso-kit-base", manifest("creso-kit-text")),
            ("kit-base", manifest("kit-base")),
        ):
            errors = check_kit.manifest_errors({"creso-kit": manifest("creso-kit"), folder: crate})
            self.assertEqual(len(errors), 1, errors)

    def workspace(self, members, profiles, lock=()):
        root = {
            "workspace": {"members": ["crates/creso-core", *members]},
            "profile": {"dev": {"package": {"*": {"opt-level": 2}, **profiles}}},
        }
        packages = {"package": [{"name": name} for name in ("creso-kit", *lock)]}
        return check_kit.workspace_errors(root, packages, {"creso-kit"})

    def test_the_root_manifest_covers_every_crate(self):
        good = {"creso-kit": {"opt-level": 2, "debug": 0}}
        self.assertEqual(self.workspace(["kit/creso-kit"], good), [])
        for members, profiles, lock in (
            ([], good, ()),
            (["kit/creso-kit"], {}, ()),
            (["kit/creso-kit"], {"creso-kit": {"opt-level": 0, "debug": 0}}, ()),
            (["kit/creso-kit"], {**good, "creso-kit-gone": good["creso-kit"]}, ()),
            (["kit/creso-kit"], good, ("gpui_util",)),
        ):
            self.assertEqual(len(self.workspace(members, profiles, lock)), 1, (members, profiles, lock))

    def test_the_kit_does_not_name_the_app(self):
        for text in ("// CresoEdit does this", "see crates/creso-ui/src/lib.rs", "CresoWorkspace", "Creso One Dark",
                     "creso-kitchen"):
            self.assertEqual(check_kit.text_errors("a.rs", f"fn a() {{}}\n{text}"), ["a.rs:2: names the app"], text)
        for text in ("use creso_kit_base::Root;", "Modified for creso-kit; see kit/ORIGIN.md.", "CRESO_KIT_ENGINE_ROOT"):
            self.assertEqual(check_kit.text_errors("a.rs", text), [], text)

    def test_included_files_are_in_the_kit(self):
        name = "kit/creso-kit/src/a.rs"
        for text in ('include_str!("../README.md")', 'include_bytes!(\n "../../test-fonts/a.ttf")', '#[path = "b.rs"]'):
            self.assertEqual(check_kit.path_errors(name, text), [], text)
        for text in ('include_bytes!("../../../assets/a.png")', '#[path = "../../../crates/a.rs"]',
                     'include!( "/etc/a")'):
            self.assertEqual(len(check_kit.path_errors(name, text)), 1, text)

    def test_a_licence_needs_its_copyright_notice(self):
        self.assertEqual(check_kit.licence_errors("a", ["Copyright 2022 - 2025 X\nApache License"]), [])
        self.assertEqual(len(check_kit.licence_errors("a", ["Apache License"])), 1)
        self.assertEqual(len(check_kit.licence_errors("a", [])), 1)


if __name__ == "__main__":
    unittest.main()
