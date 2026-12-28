"""Tests for the count of dropped errors (scripts/check-dropped-errors.py)."""

import importlib.util
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "check-dropped-errors.py"
spec = importlib.util.spec_from_file_location("check_dropped_errors", SCRIPT)
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


def lines(body):
    return audit.dropped_errors("fn f() {\n" + body + "\n}")


class DroppedErrorTests(unittest.TestCase):
    def test_finds_every_way_to_drop_an_error(self):
        for body in (
            "let text = fs::read_to_string(path).ok();",
            "let text = std::fs::read_to_string(&path(a, b)).unwrap_or_default();",
            "let list: Vec<u8> = serde_json::from_slice(&bytes).unwrap_or(Vec::new());",
            "let bytes = fs::read(path).map_err(|_| Failure::Broken)?;",
            "let bytes = fs::read(path).map(drop).unwrap_or_else(|_| ());",
            "let Ok(text) = fs::read_to_string(path) else { return };",
            "if let Ok(text) = fs::read_to_string(path) { show(text) }",
            "match fs::read(path) { Ok(b) => show(b), Err(_) => return }",
            "let _ = store.save_results(&results);",
            "let _ = gh.close_issue(number);",
            "let _ = thread::Builder::new().name(name).spawn(work);",
        ):
            self.assertEqual(lines(body), [2], body)

    def test_accepts_errors_that_are_kept(self):
        for body in (
            "let text = fs::read_to_string(path)?;",
            "let text = fs::read(path).map_err(|err| err.to_string())?;",
            'let text = fs::read(path).inspect_err(|err| warn!(%err, "x")).ok();',
            "match fs::read(path) { Ok(b) => show(b), Err(err) => warn(err) }",
            "let result = store.save_results(&results);",
            "if let Err(err) = fs::write(path, text) { warn(err) }",
        ):
            self.assertEqual(lines(body), [], body)

    def test_harmless_cases_need_no_comment(self):
        for body in (
            "let _ = this.update(cx, |view, cx| cx.notify());",
            "let _ = sender.send(event);",
            "let _ = fs::remove_file(temporary);",
            "let number: Option<u32> = text.parse().ok();",
            "let _ = write!(out, \"{line}\");",
            "// let _ = store.save(x);",
            'let hint = "fs::read(path).ok()";',
        ):
            self.assertEqual(lines(body), [], body)

    def test_ignores_tests(self):
        source = "#[cfg(test)]\nmod tests { fn f() { fs::read(p).ok(); } }\nfn g() { fs::read(p).ok(); }"
        self.assertEqual(audit.dropped_errors(source), [3])
        self.assertFalse(audit.is_shipped(Path("crates/a/src/b/tests.rs")))
        self.assertFalse(audit.is_shipped(Path("crates/a/build.rs")))
        self.assertTrue(audit.is_shipped(Path("crates/a/src/pilot/view_manual_tests.rs")))


if __name__ == "__main__":
    unittest.main()
