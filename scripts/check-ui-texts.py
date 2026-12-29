"""Rejects interface texts that bypass the language files in crates/creso-i18n/locales.

A string literal in a UI crate counts as interface text when it reads like prose or is passed to a
method that shows it. Write it as `tr!("area.section.name")` instead (docs/translating.md), or list
it in scripts/ui-texts-allowlist.txt when no user reads it: `file<TAB>text`, or `file<TAB>*` for a
file that writes only such texts (the file may be a pattern). Also rejects keys nothing uses, and warns about texts a language lacks.
"""

import argparse
import fnmatch
import re
import sys
import tomllib
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from rust_literals import literals  # noqa: E402

LOCALES = ROOT / "crates/creso-i18n/locales"
ALLOWLIST = ROOT / "scripts/ui-texts-allowlist.txt"

# Macros whose literals never reach the interface.
SILENT_MACROS = re.compile(
    r"(^|::)(tr|tr_n|tr_key|tr_template|trace|debug|info|warn|error|\w+_span|panic|unreachable|"
    r"(debug_)?assert(_eq|_ne)?|render_span|include(_str|_bytes)?|env|option_env|cfg|matches|actions)!$"
)
# Functions that take identifiers, paths, patterns, or messages for developers.
SILENT_CALLS = {
    "Command::new", "ElementId::Name", "Error::generic", "Error::other", "KeyBinding::new",
    "Key::template", "NSString::from_str", "Path::new", "PathBuf::from", "Regex::new", "arg", "args",
    "contains", "debug_selector", "debug_struct", "ends_with", "eq_ignore_ascii_case", "expect", "field",
    "find", "font_family", "get", "id", "insert", "join", "key_context", "replace", "rfind",
    "rsplit_once", "simulate_keystrokes", "split", "split_once", "starts_with", "strip_prefix",
    "strip_suffix", "trim_start_matches", "var", "var_os",
}  # fmt: skip
# Methods that show their argument: even a single lowercase word is interface text.
SHOWN = {
    "accessibility_label", "aria_label", "child", "label", "message", "muted", "placeholder",
    "set_error", "set_info", "title", "tooltip",
}  # fmt: skip


# Views of the Pilot's manual tests, not test code.
NOT_TESTS = {"view_manual_tests.rs"}


def is_test(path):
    name = path.as_posix()
    if path.name in NOT_TESTS:
        return False
    return path.name.endswith("tests.rs") or any(
        part in name for part in ("/tests/", "_tests/", "/perf_harness", "perf_support", "test_support")
    )


def is_text(literal):
    words = re.sub(r"\{[^}]*\}", "", literal.text)
    if literal.pattern or not re.search(r"[A-Za-z]{2}", words):
        return False
    if any(SILENT_MACROS.search(head) for head in literal.heads):
        return False
    name = literal.head.rsplit("::", 1)[-1]
    if literal.head in SILENT_CALLS or name in SILENT_CALLS:
        return False
    if name in SHOWN:
        return True
    # Lowercase words in a slice are search keywords.
    if literal.delimiter == "[":
        return bool(re.match(r"\W*([A-Z][a-z]|e\.g\.)", words))
    # `{count} days` and `12-hour` are texts too; `{name}.toml` and `{key}-{id}` are not.
    with_value = re.search(r"\} [a-z]{2}|[a-z]{2} \{|^\d+-[a-z]", literal.text)
    return bool(re.match(r"\W*[A-Z][a-z]", words) or " " in words.strip() or with_value)


def found_texts(root):
    texts = Counter()
    lines = {}
    for path in sorted(root.glob("crates/creso-ui*/src/**/*.rs")):
        if is_test(path):
            continue
        for literal in literals(path.read_text(encoding="utf-8")):
            if is_text(literal):
                entry = (path.relative_to(root).as_posix(), escape(literal.text))
                texts[entry] += 1
                lines.setdefault(entry, literal.line)
    return texts, lines


def escape(text):
    return text.replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "\\r").replace("\t", "\\t")


def read_allowlist(path):
    entries = set()
    for line in path.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            file, _, text = line.partition("\t")
            entries.add((file, text))
    return entries


def match_allowlist(texts, allowed):
    """Returns the texts no allowlist entry covers, and the entries that cover nothing."""
    used = {entry for entry in texts if entry in allowed}
    new = [entry for entry in texts if entry not in allowed]
    for pattern, text in allowed:
        if text == "*":
            covered = [entry for entry in new if fnmatch.fnmatchcase(entry[0], pattern)]
            if covered:
                used.add((pattern, text))
                new = [entry for entry in new if entry not in covered]
    return new, sorted(allowed - used)


def keys(table, prefix):
    for name, value in table.items():
        key = f"{prefix}.{name}"
        if isinstance(value, dict) and not isinstance(value.get("other"), str):
            yield from keys(value, key)
        else:
            yield key, value


def language_texts(locales, code):
    for path in sorted((locales / code).glob("*.toml")):
        if path.stem != "language":
            yield from keys(tomllib.loads(path.read_text(encoding="utf-8")), path.stem)


def untranslated(locales):
    """Yields each language with the keys it lacks. The app shows those texts in English."""
    english = [key for key, _ in language_texts(locales, "en")]
    for folder in sorted(path for path in locales.iterdir() if path.is_dir() and path.name != "en"):
        translated = {key for key, _ in language_texts(locales, folder.name)}
        yield folder.name, [key for key in english if key not in translated]


def unused_keys(root):
    ui, library = [], []
    for path in root.glob("crates/*/src/**/*.rs"):
        source = path.read_text(encoding="utf-8")
        (ui if path.relative_to(root).parts[1].startswith("creso-ui") else library).append(source)
    used = set(re.findall(r'"([a-z_]+(?:\.[a-z0-9_]+)+)"', "\n".join(ui)))
    library_source = "\n".join(library)
    for key, text in language_texts(LOCALES, "en"):
        if key.startswith("library."):
            # Labels of the library crates are looked up by their English text.
            if f'"{text}"' not in library_source:
                yield key, "no library crate has this text any more"
        elif key not in used:
            yield key, "no code uses this key"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="print allowlist lines for new texts")
    options = parser.parse_args()
    texts, lines = found_texts(ROOT)
    allowed = read_allowlist(ALLOWLIST)
    new, stale = match_allowlist(texts, allowed)
    if options.list:
        print("\n".join("\t".join(entry) for entry in new))
        return
    failures = [
        f'{file}:{lines[file, text]}: "{text}" is not in the language files' for file, text in new
    ]
    failures += [
        f'{ALLOWLIST.name}: remove "{text}" ({file}), it is gone'
        for file, text in stale
    ]
    failures += [f"{key}: {reason}" for key, reason in unused_keys(ROOT)]
    if failures:
        print("\n".join(failures), file=sys.stderr)
        raise SystemExit("Interface texts belong in crates/creso-i18n/locales (docs/translating.md).")
    for code, missing in untranslated(LOCALES):
        if missing:
            print(f"WARN: locales/{code} lacks {len(missing)} texts, shown in English: {', '.join(missing[:20])}")
    print(f"{sum(1 for _ in language_texts(LOCALES, 'en'))} interface texts, {len(allowed)} allowed literals.")


if __name__ == "__main__":
    main()
