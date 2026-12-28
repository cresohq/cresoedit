#!/usr/bin/env python3
"""Tests for the check of the feature list. Run with python3 -I."""

import importlib.util
import sys
import tempfile
import unittest
from collections import defaultdict
from pathlib import Path

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("check_features", Path(__file__).with_name("check-features.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def parts(source):
    """What a file uses of the kit, as `module::Item`."""
    return {f"{crate}::{module}::{item}" if module else f"{crate}::{item}"
            for crate, module, item in filter(None, map(check.kit_part, check.Paths(source).found))}


class SourceTests(unittest.TestCase):
    def test_keys_come_from_their_column_only(self):
        table = ("| Key | Default |\n|---|---|\n| `tab_size` | `4` |\n| `git.auto_stash` | `false` |\n"
                 "| see `other` | `x` |\nText with `code` | `y`\n")
        self.assertEqual(check.table_keys(table, 0), {"tab_size", "git.auto_stash"})
        self.assertEqual(check.table_keys("| Fold | `fold` | `⌥[` |\n", 1), {"fold"})

    def test_anchors_are_those_of_github(self):
        for heading, link in (("Files & Tabs", "files--tabs"), ("Resolving conflicts", "resolving-conflicts"),
                              ("The `config.toml` file", "the-configtoml-file")):
            self.assertEqual(check.anchor(heading), link)

    def test_headings_in_code_are_no_sections(self):
        text = "# Page\n## One\n```bash\n## not this\n```\n### Two\n#### Deeper\n"
        self.assertEqual(check.sections(text), {"one", "two", "deeper"})

    def test_every_source_of_this_repository_is_found(self):
        for kind, names in check.wanted(check.ROOT).items():
            self.assertGreater(len(names), 40, kind)


class GapTests(unittest.TestCase):
    need = {"setting": {"wrap", "size"}, "doc": {"a.md#one"}}

    def have(self, text):
        return check.gaps(self.need, check.named(text))

    def test_a_complete_list_has_no_gaps(self):
        self.assertEqual(self.have("`setting:wrap` `setting:size` [One](../user/a.md#one) [A](../user/a.md)"), [])

    def test_missing_and_gone_names_are_reported(self):
        self.assertEqual(self.have("`setting:wrap` `setting:old` [Two](../user/a.md#two)"), [
            "missing: setting:size", "no longer exists: setting:old",
            "missing: doc:a.md#one", "no longer exists: doc:a.md#two"])

    def test_a_source_without_names_is_an_error(self):
        problems = check.gaps({"menu": set()}, defaultdict(set))
        self.assertEqual(len(problems), 1)
        self.assertIn("found no menu", problems[0])


class KitTests(unittest.TestCase):
    def test_use_trees_paths_and_aliases(self):
        source = """
            use creso_kit::component::{ActiveTheme, button::{Button, ButtonVariants as _}, input as field};
            use creso_kit::{div, base::input::Rope as Text};
            fn view(state: field::InputState) { creso_kit::component::tooltip::Tooltip::new("x"); }
            // use creso_kit::component::switch::Switch;
            const TEXT: &str = "creso_kit::component::slider::Slider";
        """
        self.assertEqual(parts(source), {
            "component::ActiveTheme", "component::button::Button", "component::button::ButtonVariants",
            "base::input::Rope", "component::input::InputState", "component::tooltip::Tooltip"})

    def test_the_engine_is_left_out(self):
        self.assertEqual(parts("use creso_kit::{Window, elements::div};"), set())

    def test_methods_of_traits_and_places(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            code = "use creso_kit::component::WindowExt;\nfn a(w: W) { w.open_dialog(1); let x = w.close_dialog; }\n"
            for name in ("modals/view.rs", "modals/tests.rs", "lib.rs"):
                path = root / "crates/creso-ui/src" / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(code)
            found = check.kit_parts(root)
        self.assertEqual(found[("component", "", "WindowExt::open_dialog")], {"creso-ui/modals", "creso-ui/lib"})
        self.assertNotIn(("component", "", "WindowExt::close_dialog"), found)

    def test_the_table_replaces_only_itself(self):
        table = check.kit_table({("base", "input", "Rope"): {"b/y", "a/x"}})
        self.assertIn("| `base::input` | `Rope` | a/x, b/y |\n", table)
        text = f"before\n{check.BEGIN}old\n{check.END}after\n"
        self.assertEqual(check.with_table(text, table), f"before\n{check.BEGIN}{table}{check.END}after\n")


if __name__ == "__main__":
    unittest.main()
