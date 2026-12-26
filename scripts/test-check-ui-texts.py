"""Tests for the interface text audit (scripts/check-ui-texts.py) and its literal scanner."""

import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))

from rust_literals import literals  # noqa: E402

spec = importlib.util.spec_from_file_location("check_ui_texts", SCRIPTS / "check-ui-texts.py")
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


def texts(source):
    return [literal.text for literal in literals(source) if audit.is_text(literal)]


class TextTests(unittest.TestCase):
    def test_finds_texts_the_user_reads(self):
        self.assertEqual(texts('fn f() { button.label("Save"); }'), ["Save"])
        self.assertEqual(texts('fn f() { div().child("retry") }'), ["retry"])
        self.assertEqual(texts('fn f() { let hint = "Open a folder first"; }'), ["Open a folder first"])
        self.assertEqual(texts('fn f() { format!("Could not save {path}") }'), ["Could not save {path}"])

    def test_ignores_keys_logs_and_identifiers(self):
        self.assertEqual(texts('fn f() { tr!("common.save") }'), [])
        self.assertEqual(texts('fn f() { info!("Saved the file"); }'), [])
        self.assertEqual(texts('fn f() { div().id("save-button") }'), [])
        self.assertEqual(texts('fn f() { row(&["save as", "store file"]) }'), [])

    def test_ignores_comments_and_test_modules(self):
        self.assertEqual(texts('// A "Quoted Text" here\nfn f() {}'), [])
        source = '#[cfg(test)]\nmod tests { fn f() { label("Save"); } }'
        self.assertEqual(texts(source), [])


class AllowlistTests(unittest.TestCase):
    def test_reports_new_texts_and_stale_entries(self):
        found = {("a.rs", "Save"): 1, ("a.rs", "GitHub"): 1}
        allowed = {("a.rs", "GitHub"), ("b.rs", "Gone")}
        self.assertEqual(
            audit.match_allowlist(found, allowed), ([("a.rs", "Save")], [("b.rs", "Gone")])
        )

    def test_a_star_covers_every_text_of_matching_files(self):
        found = {("mcp/a.rs", "One text"): 1, ("ui.rs", "Two texts"): 1}
        self.assertEqual(
            audit.match_allowlist(found, {("mcp/*", "*"), ("old/*", "*")}),
            ([("ui.rs", "Two texts")], [("old/*", "*")]),
        )


class KeyTests(unittest.TestCase):
    def test_lists_nested_keys_and_plural_forms_as_one_key(self):
        table = {"a": {"title": "T", "files": {"one": "{count} file", "other": "{count} files"}}}
        self.assertEqual([key for key, _ in audit.keys(table, "git")], ["git.a.title", "git.a.files"])


class LanguageTests(unittest.TestCase):
    def test_names_the_texts_a_language_lacks(self):
        with tempfile.TemporaryDirectory() as folder:
            locales = Path(folder)
            for code, source in (
                ("en", 'save = "Save"\n[a]\nfiles = { one = "{count} file", other = "{count} files" }\n'),
                ("xx", 'save = "S"\n'),
                ("yy", 'save = "S"\n[a]\nfiles = { other = "{count}" }\n'),
            ):
                (locales / code).mkdir()
                (locales / code / "common.toml").write_text(source, encoding="utf-8")
            self.assertEqual(
                list(audit.untranslated(locales)), [("xx", ["common.a.files"]), ("yy", [])]
            )


if __name__ == "__main__":
    unittest.main()
