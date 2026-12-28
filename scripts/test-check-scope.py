#!/usr/bin/env python3
"""Tests for scripts/check-scope.py. Run with python3 -I."""

import importlib.util
import sys
import unittest
from pathlib import Path

# Loading check-scope.py as a module must not leave a __pycache__ folder in scripts/.
sys.dont_write_bytecode = True

SPEC = importlib.util.spec_from_file_location(
    "check_scope", Path(__file__).resolve().parent / "check-scope.py"
)
check_scope = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check_scope)


def package(name, folder, deps=()):
    return {
        "name": name,
        "manifest_path": f"/repo/{folder}/Cargo.toml",
        "dependencies": [{"name": d, "path": f"/repo/x/{d}"} for d in deps]
        + [{"name": "serde"}],
    }


METADATA = {
    "workspace_root": "/repo",
    "packages": [
        package("creso-core", "crates/creso-core"),
        package("creso-git", "crates/creso-git", ["creso-core"]),
        package("creso-remote", "crates/creso-remote", ["creso-git"]),
        package("creso-ui", "crates/creso-ui", ["creso-git", "creso-core", "creso-kit-base"]),
        package("creso-kit-base", "kit/creso-kit-base"),
        package("creso-app", "crates/creso-app", ["creso-ui"]),
        package("creso-extension-api", "crates/creso-extension-api"),
        package("creso-tables", "extensions/tables", ["creso-extension-api"]),
    ],
}


class ScopeTests(unittest.TestCase):
    def scope(self, *files):
        return check_scope.scope(list(files), METADATA)

    def test_windows_cargo_paths_match_git_paths(self):
        metadata = {
            "workspace_root": r"C:\Pilot project",
            "packages": [{
                "name": "creso-pilot",
                "manifest_path": r"C:\Pilot project\crates\creso-pilot\Cargo.toml",
                "dependencies": [],
            }],
        }
        result = check_scope.scope(["crates/creso-pilot/src/queue.rs"], metadata)
        self.assertEqual(result["PACKAGES"], "creso-pilot")

    def test_leaf_change_checks_only_it_and_its_dependents(self):
        result = self.scope("crates/creso-ui/src/lib.rs")
        self.assertEqual(result["PACKAGES"], "creso-app creso-ui")
        self.assertEqual(result["FULL"], "0")
        self.assertEqual(result["PERF"], "1")
        self.assertEqual(result["DENY"], "0")

    def test_dependents_are_added_transitively(self):
        result = self.scope("crates/creso-git/src/status.rs")
        self.assertEqual(
            result["PACKAGES"].split(),
            ["creso-app", "creso-git", "creso-remote", "creso-ui"],
        )

    def test_extension_change_leaves_the_app_alone(self):
        result = self.scope("extensions/tables/src/main.rs")
        self.assertEqual(result["PACKAGES"], "creso-tables")
        self.assertEqual(result["PERF"], "0")

    def test_workspace_files_check_everything(self):
        for name in ("Cargo.lock", "Cargo.toml", "clippy.toml", "vendor/zbus/src/a.rs", "kit/clippy.toml", ".config/nextest.toml"):
            result = self.scope(name)
            self.assertEqual(result["FULL"], "1", name)
            self.assertEqual(len(result["PACKAGES"].split()), 8, name)
            self.assertEqual(result["DENY"], "1", name)

    def test_crate_manifest_runs_cargo_deny_but_not_everything(self):
        result = self.scope("crates/creso-core/Cargo.toml")
        self.assertEqual(result["FULL"], "0")
        self.assertEqual(result["DENY"], "1")

    def test_files_outside_packages_need_no_cargo_step(self):
        result = self.scope("docs/extension-api.md", "scripts/check.sh", "CHANGELOG.md")
        self.assertEqual(result["PACKAGES"], "")
        self.assertEqual(result["PERF"], "0")

    def test_remote_companion_runs_the_javascript_tests(self):
        self.assertEqual(self.scope("crates/creso-remote/assets/app.js")["JS"], "1")
        self.assertEqual(self.scope("crates/creso-ui/src/lib.rs")["JS"], "0")

    def test_a_kit_change_checks_the_app(self):
        result = self.scope("kit/creso-kit-base/src/list.rs")
        self.assertEqual(result["FULL"], "0")
        self.assertEqual(
            result["PACKAGES"].split(), ["creso-app", "creso-kit-base", "creso-ui"]
        )
        self.assertEqual(result["PERF"], "1")

    def test_sdk_packaging_runs_only_when_affected(self):
        self.assertEqual(self.scope("crates/creso-extension-api/README.md")["SDK"], "1")
        self.assertEqual(self.scope("Cargo.lock")["SDK"], "1")
        self.assertEqual(self.scope("scripts/sdk-release.py")["SDK"], "1")
        self.assertEqual(self.scope("extensions/tables/src/main.rs")["SDK"], "0")
        self.assertEqual(self.scope("crates/creso-ui/src/lib.rs")["SDK"], "0")

    def test_doctests_only_run_for_packages_with_a_library(self):
        metadata = {
            "workspace_root": "/repo",
            "packages": [
                dict(package("creso-ui", "crates/creso-ui"), targets=[{"kind": ["lib"]}]),
                dict(
                    package("creso-app", "crates/creso-app", ["creso-ui"]),
                    targets=[{"kind": ["bin"]}],
                ),
            ],
        }
        result = check_scope.scope(["crates/creso-ui/src/lib.rs"], metadata)
        self.assertEqual(result["PACKAGES"], "creso-app creso-ui")
        self.assertEqual(result["LIBS"], "creso-ui")

    def test_small_change_checks_only_its_own_package(self):
        files = ["crates/creso-git/src/status.rs", "CHANGELOG.md"]
        self.assertIsNone(check_scope.small_refusal(files, METADATA))
        result = check_scope.scope(files, METADATA, small=True)
        self.assertEqual(result["PACKAGES"], "creso-git")
        self.assertEqual(result["LIBS"], "creso-git")
        self.assertEqual(result["PERF"], "0")

    def test_small_change_in_the_ui_still_counts_renders(self):
        result = check_scope.scope(["crates/creso-ui/src/lib.rs"], METADATA, small=True)
        self.assertEqual(result["PACKAGES"], "creso-ui")
        self.assertEqual(result["PERF"], "1")

    def test_changes_that_reach_further_are_not_small(self):
        for files in (
            ["Cargo.lock"],
            ["vendor/zbus/src/a.rs"],
            ["kit/creso-kit-base/src/list.rs"],
            ["crates/creso-git/Cargo.toml"],
            ["crates/creso-extension-api/src/lib.rs"],
            ["crates/creso-git/src/a.rs", "crates/creso-core/src/a.rs"],
        ):
            self.assertIsNotNone(check_scope.small_refusal(files, METADATA), files)

    def test_deepest_package_folder_owns_a_file(self):
        dirs = {"outer": "crates/outer", "inner": "crates/outer/inner"}
        self.assertEqual(
            check_scope.owning_package("crates/outer/inner/src/lib.rs", dirs), "inner"
        )
        self.assertEqual(check_scope.owning_package("crates/outer/src/lib.rs", dirs), "outer")
        self.assertIsNone(check_scope.owning_package("crates/outerx/a.rs", dirs))


if __name__ == "__main__":
    unittest.main()
