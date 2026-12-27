"""Finds string literals in Rust sources together with the code around them."""

import re
from dataclasses import dataclass

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
CHAR = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'])'")
RAW = re.compile(r'b?r(#*)"')
ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}
OPEN = {"(": ")", "[": "]", "{": "}"}


@dataclass(frozen=True)
class Literal:
    """One string literal and the call or macro it is an argument of."""

    start: int
    end: int
    line: int
    text: str
    # Innermost call or macro around the literal, such as `label`, `format!`, or `` for none.
    head: str
    # Heads of all enclosing delimiters, outermost first.
    heads: tuple
    # Position among the arguments of `head`.
    index: int
    # Offset of the `(` or `[` that `head` belongs to, or -1.
    opened: int
    # Innermost delimiter: `(`, `[`, `{`, or ``.
    delimiter: str
    # The literal is inside the value of a `const` or `static` item.
    constant: bool
    # The literal is a `match` or `if let` pattern, or compared with `==`/`!=`.
    pattern: bool


def unescape(body):
    out, i = [], 0
    while i < len(body):
        c = body[i]
        if c != "\\":
            out.append(c)
            i += 1
            continue
        n = body[i + 1]
        if n == "\n":
            i += 2
            while i < len(body) and body[i].isspace():
                i += 1
        elif n == "u":
            close = body.index("}", i)
            out.append(chr(int(body[i + 3 : close].replace("_", ""), 16)))
            i = close + 1
        elif n == "x":
            out.append(chr(int(body[i + 2 : i + 4], 16)))
            i += 4
        else:
            out.append(ESCAPES.get(n, n))
            i += 2
    return "".join(out)


def tokens(source):
    """Yields `(kind, start, end)` for identifiers, strings, and punctuation outside comments."""
    i, n = 0, len(source)
    while i < n:
        c = source[i]
        if c.isspace():
            i += 1
        elif source.startswith("//", i):
            end = source.find("\n", i)
            i = n if end < 0 else end
        elif source.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if source.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif source.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
        elif raw := RAW.match(source, i):
            close = '"' + raw.group(1)
            end = source.index(close, raw.end()) + len(close)
            yield ("bytes" if c == "b" else "raw", i, end)
            i = end
        elif c == '"' or source.startswith('b"', i):
            j = i + (2 if c == "b" else 1)
            while source[j] != '"':
                j += 2 if source[j] == "\\" else 1
            yield ("bytes" if c == "b" else "str", i, j + 1)
            i = j + 1
        elif c == "'":
            char = CHAR.match(source, i)
            i = char.end() if char else i + 1
        elif ident := IDENT.match(source, i):
            yield ("ident", i, ident.end())
            i = ident.end()
        else:
            yield ("punct", i, i + 1)
            i += 1


def literals(source):
    """Returns the string literals of production code: no comments, attributes, or inline tests."""
    toks = list(tokens(source))
    word = lambda k: source[toks[k][1] : toks[k][2]] if 0 <= k < len(toks) else ""
    found, stack = [], []
    constant_at, skip_test, line, line_at = None, False, 1, 0
    k = 0
    while k < len(toks):
        kind, start, end = toks[k]
        text = source[start:end]
        if text == "#" and word(k + 1) in ("[", "!"):
            k += 2 if word(k + 1) == "!" else 1
            depth, first = 0, k
            while k < len(toks):
                depth += (word(k) == "[") - (word(k) == "]")
                k += 1
                if depth == 0:
                    break
            attribute = "".join(word(j) for j in range(first, k))
            skip_test |= attribute in ("[cfg(test)]", "[test]") or attribute.startswith(
                "[cfg(all(test"
            )
            continue
        if skip_test:
            # Skip the item: up to its `;`, or to the end of its block.
            depth = 0
            while k < len(toks):
                t = word(k) if toks[k][0] == "punct" else ""
                depth += (t in OPEN) - (t in (")", "]", "}"))
                k += 1
                if depth == 0 and t in (";", "}") or (depth == 0 and t == ","):
                    break
            skip_test = False
            continue
        if kind == "ident" and text in ("const", "static") and word(k + 1) != "fn":
            if IDENT.fullmatch(word(k + 1)) and word(k + 2) == ":" and constant_at is None:
                constant_at = len(stack)
        elif kind == "punct":
            if text in OPEN:
                head = ""
                if text != "{" or word(k - 1) == "!":
                    prev = k - 1
                    bang = word(prev) == "!"
                    prev -= bang
                    if prev >= 0 and toks[prev][0] == "ident":
                        head = word(prev) + ("!" if bang else "")
                        if word(prev - 1) == ":" and word(prev - 2) == ":":
                            head = word(prev - 3) + "::" + head
                stack.append([text, head, 0, start])
            elif text in (")", "]", "}"):
                if stack:
                    stack.pop()
            elif text == "," and stack:
                stack[-1][2] += 1
            elif text == ";" and constant_at is not None and len(stack) <= constant_at:
                constant_at = None
        elif kind in ("str", "raw"):
            line += source.count("\n", line_at, start)
            line_at = start
            body = source[start:end]
            value = (
                unescape(body[1:-1]) if kind == "str" else body[body.index('"') + 1 :].rstrip('#')[:-1]
            )
            after, before = word(k + 1) + word(k + 2), word(k - 2) + word(k - 1)
            alternative = k + 1
            while word(alternative) == "|" and toks[alternative + 1][0] == "str":
                alternative += 2
            pattern = (
                word(alternative) + word(alternative + 1) == "=>"
                or word(k + 1) in ("|", "if")
                or word(k - 1) == "|" and word(k - 2)[:1] == '"'
                or after in ("==", "!=")
                or before in ("==", "!=")
            )
            delimiter, head, index, opened = stack[-1] if stack else ("", "", 0, -1)
            found.append(
                Literal(
                    start, end, line, value, head, tuple(s[1] for s in stack), index, opened,
                    delimiter,
                    constant_at is not None, pattern,
                )
            )
        k += 1
    return found
