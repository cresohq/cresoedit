// Code-like terms a voice can still say: file names, path ends, versions, and short
// inline code (`42`, `gpt-5`, `200 ms`).
//
// Port of `crates/creso-speech/src/speakable/terms.rs`; change both together. Languages
// are `"en"` and `"de"` (the desktop's `VoiceLanguage`).

/** Longest inline code span that is still read as a term (longer spans are code). */
const MAX_CODE_TERM_CHARS = 24;
/** Longest file name or path segment a voice is asked to read. */
const MAX_FILE_NAME_CHARS = 40;
/** Longest unit after a number in inline code (`ms`, `KB`, `GiB`). */
const MAX_UNIT_CHARS = 3;

/** Words a German voice reads wrong, and what it gets instead (keys lowercase). */
const GERMAN_PRONUNCIATIONS = new Map([
  ["json", "Dschejsen"],
  ["license", "Leisens"],
  ["readme", "Riedmi"],
  ["utf", "U T F"],
]);

const ALNUM = /[\p{Alphabetic}\p{N}]/u;
const ALPHA = /\p{Alphabetic}/u;
const LOWER = /\p{Lowercase}/u;
const UPPER = /\p{Uppercase}/u;
const CODE_PUNCTUATION = new Set(["(", ")", "<", ">", "{", "}", "=", ";", "@"]);

/**
 * The text kept for an inline code span, or `null` when the span is code to leave out.
 *
 * Kept: paths and file names (`src/main.rs`), one short term of letters, digits, dots,
 * and hyphens (`cargo`, `42`, `v1.2.0`, `gpt-5`, `#141`), and a number with a unit
 * (`200 ms`). Left out: calls, `snake_case`, `camelCase` with two or more humps, flags,
 * and anything longer.
 */
export function codeSpanText(rawContent) {
  const content = rawContent.trim();
  const words = content.split(/\s+/u).filter(Boolean);
  if (words.length === 1) return isPath(words[0]) || isShortTerm(words[0]) ? content : null;
  if (words.length === 2) return isNumber(words[0]) && isUnit(words[1]) ? content : null;
  return null;
}

function isShortTerm(term) {
  // `#141`, `-1`, `1_000`: numbers are always read.
  if (term.startsWith("#") || term.startsWith("-")) {
    const number = term.slice(1);
    return isNumber(number) || digitGroups(number) !== null;
  }
  if (digitGroups(term) !== null) return true;
  const chars = Array.from(term);
  return (
    chars.length >= 1 &&
    chars.length <= MAX_CODE_TERM_CHARS &&
    ALNUM.test(chars[0]) &&
    ALNUM.test(chars[chars.length - 1]) &&
    chars.every((c) => ALNUM.test(c) || c === "." || c === "-") &&
    !isIdentifier(term)
  );
}

/** `1_000_000` → `1000000` (digit groups as Rust and Python write numbers). */
export function digitGroups(core) {
  const grouped = core.includes("_") && core.split("_").every((group) => /^[0-9]+$/.test(group));
  return grouped ? core.replaceAll("_", "") : null;
}

function isNumber(word) {
  return /^[0-9](?:[0-9.,]*[0-9])?$/.test(word);
}

function isUnit(word) {
  const chars = Array.from(word);
  return word === "%" || (chars.length >= 1 && chars.length <= MAX_UNIT_CHARS && chars.every((c) => ALPHA.test(c)));
}

/** File paths (`src/main.rs`, `~/.config`, `C:\x`) and file names (`Cargo.toml`). */
export function isPath(core) {
  const separators = (core.match(/[/\\]/g) || []).length;
  if (separators > 0) {
    if (/^[/~.\\]/.test(core) || separators >= 2) return true;
    // `and/or`, `24/7`, `km/h` are words and numbers, `src/main.rs` is a path.
    return core.split(/[/\\]/).some((segment) => /[._]/.test(segment));
  }
  return hasFileExtension(core) || isDotfile(core);
}

/** Hidden files and folders: `.env`, `.gitignore`, `.config`. */
function isDotfile(core) {
  if (!core.startsWith(".")) return false;
  const name = Array.from(core.slice(1));
  return (
    name.length >= 2 && ALPHA.test(name[0]) && name.every((c) => ALNUM.test(c) || c === "." || c === "-" || c === "_")
  );
}

/** `name.ext` with a short lowercase extension; `z.B.`, `e.g.`, and `2.3` are not file names. */
function hasFileExtension(core) {
  const dot = core.lastIndexOf(".");
  if (dot < 0) return false;
  const name = Array.from(core.slice(0, dot));
  const ext = core.slice(dot + 1);
  return (
    ext.length >= 1 &&
    ext.length <= 5 &&
    /^[a-z0-9]+$/.test(ext) &&
    /[a-z]/.test(ext) &&
    name.length >= 2 &&
    name.some((c) => ALPHA.test(c))
  );
}

/**
 * Speaks a path as its last segment (`crates/x/src/lib.rs` → `lib dot R S`,
 * `/usr/local/bin` → `bin`); `null` when nothing speakable is left (`~/`, `C:\`).
 */
export function speakPath(core, language) {
  const segment = core
    .split(/[/\\]/)
    .reverse()
    .find((s) => s !== "");
  if (
    segment === undefined ||
    segment === "~" ||
    segment === "." ||
    segment === ".." ||
    segment.includes(":") ||
    Array.from(segment).length > MAX_FILE_NAME_CHARS
  ) {
    return null;
  }
  return speakFileName(segment, language);
}

/** `Cargo.toml` → `Cargo dot toml` / `Cargo Punkt toml`, `.env` → `dot env`. */
function speakFileName(name, language) {
  const dot = language === "de" ? "Punkt" : "dot";
  const parts = name.split(".");
  const last = parts.length - 1;
  const words = [];
  let hasName = false;
  parts.forEach((part, index) => {
    if (index > 0) words.push(dot);
    const spoken = index === last && index > 0 ? speakExtension(part, language) : speakStem(part, language);
    if (spoken) {
      hasName = true;
      words.push(spoken);
    }
  });
  return hasName ? words.join(" ") : null;
}

/** File name before the extension: `_` becomes a pause, other symbols go. */
function speakStem(stem, language) {
  return Array.from(stem)
    .map((c) => (ALNUM.test(c) || c === "-" ? c : " "))
    .join("")
    .split(/\s+/u)
    .filter(Boolean)
    .map((word) => pronounce(word, language))
    .join(" ");
}

/**
 * Extensions without a vowel or of two letters are spelled (`rs` → `R S`, `html` →
 * `H T M L`); others are read as a word (`toml`, `lock`).
 */
function speakExtension(ext, language) {
  const spoken = pronunciation(ext, language);
  if (spoken !== null) return spoken;
  const chars = Array.from(ext);
  const hasVowel = /[aeiouyAEIOUY]/.test(ext);
  if (chars.length <= 2 || !hasVowel) return chars.map((c) => asciiUpper(c)).join(" ");
  return ext;
}

/**
 * Replaces a word (or each part of a hyphenated word) that the voice reads wrong in
 * `language`: `JSON` → `Dschejsen`, `UTF-8` → `U T F 8` in German.
 */
export function pronounce(word, language) {
  const spoken = pronunciation(word, language);
  if (spoken !== null) return spoken;
  const parts = word.split("-");
  if (!word.includes("-") || !parts.some((p) => pronunciation(p, language) !== null)) return word;
  return parts
    .filter(Boolean)
    .map((part) => pronunciation(part, language) ?? part)
    .join(" ");
}

function pronunciation(word, language) {
  if (language !== "de") return null;
  return GERMAN_PRONUNCIATIONS.get(asciiLower(word)) ?? null;
}

/** `v1.2.0` → `version 1.2.0` / `Version 1.2.0`; `v2` stays as it is. */
export function speakVersion(core, language) {
  if (!/^v[0-9][0-9.]*[0-9]$/.test(core)) return null;
  const number = core.slice(1);
  if (!number.includes(".") || number.includes("..")) return null;
  return `${language === "de" ? "Version" : "version"} ${number}`;
}

/** Code identifiers: `snake_case`, `a::b`, calls, generics, and `camelCaseWithHumps`. */
export function isIdentifier(core) {
  const chars = Array.from(core);
  for (let k = 0; k + 2 < chars.length; k++) {
    const [a, mid, b] = [chars[k], chars[k + 1], chars[k + 2]];
    if (mid === "_" && (ALNUM.test(a) || a === "_" || ALNUM.test(b))) return true;
  }
  if (core.includes("::") || core.includes("->") || core.includes("=>")) return true;
  if (chars.length > 1 && chars.some((c) => CODE_PUNCTUATION.has(c)) && chars.some((c) => ALNUM.test(c))) {
    return true;
  }
  // Two or more lower→upper humps: `TtsModelSpec`, `prepareSpeakableText`.
  // A single hump stays speakable: `GitHub`, `CresoEdit`, `iPhone`.
  let humps = 0;
  for (let k = 0; k + 1 < chars.length; k++) {
    if (LOWER.test(chars[k]) && UPPER.test(chars[k + 1])) humps += 1;
  }
  return humps >= 2;
}

/** ASCII-only case changes, like Rust's `to_ascii_lowercase`/`to_ascii_uppercase`. */
function asciiLower(text) {
  return text.replace(/[A-Z]+/g, (s) => s.toLowerCase());
}

function asciiUpper(text) {
  return text.replace(/[a-z]+/g, (s) => s.toUpperCase());
}
