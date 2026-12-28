#!/usr/bin/env python3
"""Finds gaps in docs/kit/features.md, the list of everything CresoEdit can do.

    python3 -I scripts/check-features.py            check the list
    python3 -I scripts/check-features.py --update   also rewrite its generated table of kit parts

The list names its sources in code: `setting:soft_wrap`, `shortcut:fold`, `command:git_next_conflict`,
`menu:zoom_in`, and links to the sections of docs/user/. Every setting, shortcut, command, menu item,
and section has to appear, and nothing may be named that is gone. (Tests in creso-core and
creso-ui-shared keep docs/user/settings.md and docs/user/keyboard-shortcuts.md complete.)

The table of the views and controls of `creso-kit-base` and `creso-kit-component` is read from the sources.
"""

import argparse
import re
import sys
from collections import defaultdict
from pathlib import Path

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the checkout
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from rust_literals import tokens  # noqa: E402

LIST = ROOT / "docs/kit/features.md"
BEGIN, END = "<!-- generated kit parts: begin -->\n", "<!-- generated kit parts: end -->\n"
KIT = {"component": ROOT / "kit/creso-kit-component/src", "base": ROOT / "kit/creso-kit-base/src"}
NAMED = re.compile(r"`(setting|shortcut|command|menu):([^`]+)`")
SECTION = re.compile(r"\]\(\.\./user/([a-z-]+\.md)(?:#([^)]+))?\)")


# --- what the list has to name -------------------------------------------------------------

def table_keys(text, column):
    """The code word in this column of every table row that has one there."""
    keys = set()
    for line in text.splitlines():
        cells = [cell.strip() for cell in line.split(" | ")]
        if line.startswith("| ") and len(cells) > column:
            found = re.match(r"(?:\| )?`([a-z0-9_.]+)`$", cells[column])
            if found:
                keys.add(found[1])
    return keys


def anchor(heading):
    """The link target GitHub gives a heading."""
    return re.sub(r"[^\w\- ]", "", heading.strip().lower()).replace(" ", "-")


def sections(text):
    """The link targets of the headings below the title, outside code blocks."""
    prose = re.sub(r"^```.*?^```", "", text, flags=re.M | re.S)
    return {anchor(heading) for heading in re.findall(r"^##+ (.+)$", prose, re.M)}


def named(text):
    """What the list names, by kind; `doc` holds `file.md#section`."""
    found = defaultdict(set)
    for kind, name in NAMED.findall(text):
        found[kind].add(name)
    for file, section in SECTION.findall(text):
        found["doc"].add(f"{file}#{section}" if section else file)
    return found


def wanted(root):
    read = lambda path: (root / path).read_text(encoding="utf-8")
    ui = "crates/creso-ui/src"
    docs = {path.name: path.read_text(encoding="utf-8")
            for path in (root / "docs/user").glob("*.md") if path.name != "README.md"}
    return {
        "setting": table_keys(docs["settings.md"], 0),
        "shortcut": table_keys(docs["keyboard-shortcuts.md"], 1),
        "command": set(re.findall(r'tr_key!\(\s*"app\.command_palette\.(\w+)"',
                                  read(f"{ui}/command_palette.rs"))),
        "menu": set(re.findall(r'action\(\s*tr!\(\s*"(?:app\.menu|app\.shared|common)\.(\w+)"',
                               read(f"{ui}/menu.rs"))),
        "doc": {f"{name}#{section}" for name, text in docs.items() for section in sections(text)},
    }


def gaps(need, have):
    problems = []
    for kind, names in need.items():
        if not names:
            problems.append(f"found no {kind} at all: the place this script reads has changed")
        problems += [f"missing: {kind}:{name}" for name in sorted(names - have[kind])]
        # A link to a whole page is fine.
        gone = {name for name in have[kind] - names if kind != "doc" or "#" in name}
        problems += [f"no longer exists: {kind}:{name}" for name in sorted(gone)]
    return problems


# --- the parts of the kit our code uses ----------------------------------------------------

class Paths:
    """The paths of one Rust file, with `use` trees written out."""

    def __init__(self, source):
        self.words = [source[start:end] for kind, start, end in tokens(source)
                      if kind in ("ident", "punct")]
        self.found, self.aliases = set(), {}
        for position, word in enumerate(self.words):
            if word == "creso_kit" and self.starts_path(position):
                self.tree(position, (), in_use=self.in_use(position))
        for position, word in enumerate(self.words):
            if word in self.aliases and self.peek(position + 1) == "::" and self.starts_path(position):
                self.tree(position + 3, self.aliases[word], in_use=self.in_use(position))

    def peek(self, position):
        pair = self.words[position : position + 2]
        return "::" if pair == [":", ":"] else "".join(pair[:1])

    def starts_path(self, position):
        """Not after `::`. A single colon is a type annotation."""
        return self.words[max(0, position - 2) : position] != [":", ":"]

    def in_use(self, position):
        return "use" in self.words[max(0, position - 1) : position]

    def tree(self, position, path, in_use):
        """Reads the path or `use` tree that starts here; returns the position after it."""
        if self.peek(position) == "{":
            position += 1
            while self.peek(position) not in ("}", ""):
                position = self.tree(position, path, in_use)
                if self.peek(position) == ",":
                    position += 1
            return position + 1
        word = self.peek(position)
        if word != "self":
            path = (*path, word)
        position += 1
        if self.peek(position) == "::" and (in_use or self.peek(position + 2) not in "<{"):
            return self.tree(position + 2, path, in_use)
        name = path[-1]
        if in_use and self.peek(position) == "as":
            name, position = self.peek(position + 1), position + 2
        self.found.add(path)
        if in_use:
            self.aliases[name] = path
        return position


def is_module(crate, parts):
    base = KIT[crate].joinpath(*parts)
    return base.with_suffix(".rs").is_file() or base.is_dir()


def kit_part(path):
    """(crate, module, item) of a path from `creso_kit`; None for the engine and whole modules."""
    if len(path) < 3 or path[1] not in KIT or path[2] == "test_support":
        return None
    crate, rest = path[1], path[2:]
    module = []
    while rest and is_module(crate, (*module, rest[0])) and not rest[0][:1].isupper():
        module.append(rest[0])
        rest = rest[1:]
    return (crate, "::".join(module), rest[0]) if rest else None


def trait_methods():
    """The methods of every public trait of the kit."""
    methods = defaultdict(set)
    for folder in KIT.values():
        for path in sorted(folder.rglob("*.rs")):
            for name, body in re.findall(r"^pub trait (\w+)(.*?)^}", path.read_text(encoding="utf-8"),
                                         re.M | re.S):
                methods[name].update(re.findall(r"^    fn (\w+)", body, re.M))
    return methods


def is_test(path):
    text = path.as_posix()
    return path.name.endswith("tests.rs") or "/tests/" in text or "_tests/" in text \
        or "/perf_harness" in text


def kit_parts(root):
    """(crate, module, item) → the places that use it, such as `creso-ui/git_panel`."""
    places, methods = defaultdict(set), trait_methods()
    for path in sorted(root.glob("crates/*/src/**/*.rs")):
        relative = path.relative_to(root / "crates")
        source = path.read_text(encoding="utf-8")
        if is_test(relative) or "creso_kit" not in source:
            continue
        place = f"{relative.parts[0]}/{relative.parts[2].removesuffix('.rs')}"
        paths = Paths(source)
        words = paths.words
        called = {word for before, word, after in zip(words, words[1:], words[2:])
                  if before == "." and after in "(:"}
        for part in filter(None, map(kit_part, paths.found)):
            places[part].add(place)
            for method in methods[part[2]] & called:
                places[(*part[:2], f"{part[2]}::{method}")].add(place)
    return places


def kit_table(places):
    lines = ["| Module | Part | Used in |", "|---|---|---|"]
    for (crate, module, item), where in sorted(places.items()):
        name = f"{crate}::{module}" if module else crate
        lines.append(f"| `{name}` | `{item}` | {', '.join(sorted(where))} |")
    return "\n".join(lines) + "\n"


def with_table(text, table):
    start, end = text.index(BEGIN) + len(BEGIN), text.index(END)
    return text[:start] + table + text[end:]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--update", action="store_true", help="rewrite the table of kit parts")
    args = parser.parse_args()

    text = LIST.read_text(encoding="utf-8")
    fresh = with_table(text, kit_table(kit_parts(ROOT)))
    if args.update and fresh != text:
        LIST.write_text(fresh, encoding="utf-8")
        text = fresh
    problems = gaps(wanted(ROOT), named(text))
    for problem in problems:
        print(f"docs/kit/features.md: {problem}", file=sys.stderr)
    if problems:
        print("ERROR: add new features to docs/kit/features.md, with how to check them, and remove "
              "what is gone.", file=sys.stderr)
    if fresh != text:
        print("ERROR: the kit parts in docs/kit/features.md are out of date. Run "
              "`python3 -I scripts/check-features.py --update`.", file=sys.stderr)
    return 1 if problems or fresh != text else 0


if __name__ == "__main__":
    sys.exit(main())
