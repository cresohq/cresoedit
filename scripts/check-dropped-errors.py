#!/usr/bin/env python3
"""Counts errors that are dropped without a trace. The count may only fall.

AGENTS.md §2: a dropped error needs a log line, a message, or an obvious reason. Only calls whose
failure usually matters are looked at (reading, writing, parsing, programs, threads), so the many
harmless cases, such as a view that is gone or a closed channel, need no comment or exception.

Usage: check-dropped-errors.py [--limit N | --list] [folder…]
"""

import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from rust_literals import tokens  # noqa: E402

# Removing a file and asking for metadata are left out: nobody misses a leftover temporary file,
# and "is it there?" is what the metadata is usually asked for.
RISKY = re.compile(
    r"""(?:
        \bfs::(?:read|read_to_string|read_dir|write|copy|rename)
      | \bFile::(?:open|create)
      | \b(?:serde_json|toml|toml_edit)::(?:from_\w+|to_\w+)
      | \bthread::Builder::new\(\)(?:\.\w+\((?:[^()]|\([^()]*\))*\))*\.spawn
      | \.(?:save|load|persist|store)_?\w*
      | \.(?:run_git|status|branches|output|commit|push|fetch|checkout)
      | \.(?:edit_issue_labels|issue_comment|close_issue|pr_diff|pr_detail|repo_info)
    )\(""",
    re.VERBOSE,
)
# What follows a call and forgets why it failed.
DROPS = re.compile(
    r"\.(?:ok|unwrap_or_default)\(\)|\.unwrap_or\(|\.(?:unwrap_or_else|map_err|or_else)\(\|_\w*\|"
    r"|\.(?:is_ok_and|is_ok)\("
)
CHAINED = re.compile(r"\.(\w+)(?:::<[^()]*>)?\(|\?")
WORD = re.compile(r"\w")
TEST_ITEM = re.compile(r"#\[(?:cfg\(test\)|test)\]")


def code_only(source):
    """`source` without comments, whitespace that means nothing, and the text of literals."""
    out, lines, line, last = [], [], 1, 0
    for kind, start, end in tokens(source):
        line += source.count("\n", last, start)
        last = start
        text = source[start:end] if kind in ("ident", "punct") else '""'
        if out and WORD.match(out[-1][-1]) and WORD.match(text[0]):
            out.append(" ")
            lines.append(line)
        out.append(text)
        lines.extend([line] * len(text))
    return "".join(out), lines


def closing(code, opened):
    """The offset after the delimiter that closes the one at `opened`."""
    depth = 0
    for i in range(opened, len(code)):
        if code[i] in "([{":
            depth += 1
        elif code[i] in ")]}":
            depth -= 1
            if depth == 0:
                return i + 1
    return len(code)


def without_tests(code):
    """Blanks test functions and modules, keeping every offset."""
    for found in reversed(list(TEST_ITEM.finditer(code))):
        brace, semicolon = code.find("{", found.end()), code.find(";", found.end())
        if brace < 0 or 0 <= semicolon < brace:
            continue
        end = closing(code, brace)
        code = code[: found.start()] + " " * (end - found.start()) + code[end:]
    return code


def is_dropped(code, call):
    """Whether the error of the call matched by `call` disappears."""
    end = closing(code, call.end() - 1)
    while True:
        if DROPS.match(code, end):
            return True
        chained = CHAINED.match(code, end)
        if not chained or chained.group() == "?" or chained.group(1) == "inspect_err":
            break
        end = closing(code, chained.end() - 1)
    begin = max(code.rfind(c, 0, call.start()) for c in ";{}")
    before = code[begin + 1 : call.start()]
    if "match " in before and code[end : end + 1] == "{":
        return bool(re.search(r"(?<![\w(])Err\(_\w*\)=>", code[end : closing(code, end)]))
    if "let Ok(" in before:
        return code[end : end + 1] == "{" or code.startswith("else{", end)
    return before.startswith("let _=") and code[end : end + 1] == ";"


def dropped_errors(source):
    """The lines of `source` that drop an error of a risky call."""
    code, lines = code_only(source)
    code = without_tests(code)
    return sorted({lines[m.start()] for m in RISKY.finditer(code) if is_dropped(code, m)})


def is_shipped(path):
    """Whether the app runs `path`: no tests, examples, build scripts, or measuring scenarios."""
    name = path.as_posix()
    if name.endswith("/view_manual_tests.rs"):
        return True
    return not name.endswith(("tests.rs", "/build.rs")) and not any(
        part in name
        for part in ("/tests/", "/examples/", "/target/", "test_support", "/perf_harness", "perf_support")
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--limit", type=int)
    parser.add_argument("--list", action="store_true")
    parser.add_argument("folders", nargs="*", default=["crates", "extensions"])
    args = parser.parse_args()

    found = []
    for folder in args.folders:
        for path in sorted(Path(folder).rglob("*.rs")):
            if not is_shipped(path):
                continue
            source = path.read_text(encoding="utf-8")
            found += [(path, line) for line in dropped_errors(source)]

    if args.list or (args.limit is not None and len(found) > args.limit):
        for path, line in found:
            print(f"{path}:{line}")
    if args.limit is None or len(found) == args.limit:
        print(f"{len(found)} dropped errors.")
        return 0
    if len(found) < args.limit:
        print(
            f"ERROR: Dropped errors shrank to {len(found)}. Lower the limit in scripts/check.sh.",
            file=sys.stderr,
        )
    else:
        print(
            f"ERROR: New dropped error ({len(found)} > {args.limit}). Pass it on, show it, or log "
            "its cause, for example with .inspect_err(…) before .ok() (AGENTS.md §2).",
            file=sys.stderr,
        )
    return 1


if __name__ == "__main__":
    sys.exit(main())
