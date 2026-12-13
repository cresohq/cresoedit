// Turns an agent's Markdown reply into text a voice can read out.
//
// Port of `prepare_speakable_text` in `crates/creso-speech/src/speakable.rs`, so the
// Companion reads the same words as the desktop Read aloud button. Both sides run the
// shared cases in `crates/creso-speech/src/speakable/cases.json`; change them together.
//
// Code blocks, long inline code, tables, URLs, emoji, and identifiers are left out; file
// names, paths (as their last segment), numbers, and short terms are spoken in the
// reply's language (`"en"` or `"de"`); links keep their label; headings, list items, and
// paragraphs each become a sentence so the voice pauses between them. Pure: no DOM, same
// input → same output.

import { codeSpanText, digitGroups, isIdentifier, isPath, pronounce, speakPath, speakVersion } from "./speakable_terms.js";

/** Hard cap so a huge agent dump does not queue minutes of speech. */
export const MAX_SPEAK_CHARS = 6_000;
/** Longest word a voice is asked to read (longer runs are identifiers or noise). */
const MAX_WORD_CHARS = 40;

const BLOCK_END = new Set([".", "!", "?", ":", ";"]);
const MARKS = new Set([".", ",", ";", ":", "!", "?"]);
const LEADING_NOISE = new Set(['"', "'", "(", "[", "{", "<", "*", "_", "~", "„", "“", "‘", "«", "‹", "¿", "¡"]);
const TRAILING_NOISE = new Set(['"', "'", ")", "]", "}", ">", "*", "_", "~", "“", "”", "’", "»", "›"]);
const SPOKEN_SYMBOLS = new Set(["&", "%", "+", "€", "$", "§"]);
const DASHES = new Set(["—", "–", "-", "->", "=>", "→"]);
const BLANKED = new Set(["*", "_", "~", "`", "|", "/", "\\", "[", "]", "(", ")", "{", "}"]);
/**
 * Stands in for inline code and links that were left out, so the words around them can
 * be tidied up (a Unicode private-use character never typed in prose).
 */
const LEFT_OUT = "\uE000";
/**
 * Conjunctions that are dropped together with a left-out word next to them, so
 * `I changed foo_bar and Cargo.toml` does not read as `I changed and …`.
 */
const CONJUNCTIONS = new Set(["and", "or", "nor", "und", "oder", "sowie"]);

const ALNUM = /[\p{Alphabetic}\p{N}]/u;
const ALPHA = /\p{Alphabetic}/u;
const LOWER = /\p{Lowercase}/u;
const SPACE = /\s/u;

/**
 * Prepares Markdown for a voice speaking `language` (`"en"` or `"de"`); by default the
 * language the reply is written in.
 */
export function prepareSpeakableText(text, language = replyLanguage(text)) {
  let out = "";
  for (const block of markdownBlocks(String(text ?? ""))) {
    const spoken = tidy(speakLine(block, language));
    if (!ALNUM.test(spoken)) continue;
    if (out) out += " ";
    out += spoken;
    if (spoken.endsWith(",")) out = out.slice(0, -1);
    if (!BLOCK_END.has(out.slice(-1))) out += ".";
    if (out.length >= MAX_SPEAK_CHARS) return truncateAtSentence(out, MAX_SPEAK_CHARS);
  }
  return out;
}

/** Longest piece handed to the browser voice in one utterance. */
export const SPEECH_CHUNK_CHARS = 220;

/**
 * Splits speakable text into sentence-aligned pieces of at most `max` characters.
 *
 * Some browser voices (Chrome) stop a single long utterance after about 15 seconds;
 * queuing short pieces avoids that and changes nothing audible.
 */
export function splitForSpeech(text, max = SPEECH_CHUNK_CHARS) {
  const pieces = [];
  for (const sentence of text.replace(/([.!?])\s+/g, "$1\n").split("\n")) {
    if (sentence.length <= max) {
      pieces.push(sentence);
      continue;
    }
    pieces.push(...sentence.split(" "));
  }
  const chunks = [];
  let current = "";
  for (const piece of pieces) {
    if (!piece) continue;
    if (current && current.length + 1 + piece.length > max) {
      chunks.push(current);
      current = piece;
    } else {
      current = current ? `${current} ${piece}` : piece;
    }
  }
  if (current) chunks.push(current);
  return chunks;
}

// ---- Blocks -------------------------------------------------------------------

/** Splits Markdown into speakable blocks (paragraphs, headings, list items). */
function markdownBlocks(text) {
  const lines = splitLines(text);
  const blocks = [];
  let paragraph = "";
  let fence = null;
  let inTable = false;
  const flush = () => {
    if (paragraph.trim()) blocks.push(paragraph);
    paragraph = "";
  };

  for (let index = 0; index < lines.length; index++) {
    const line = stripQuoteMarkers(lines[index].trim());
    if (fence) {
      if (line.startsWith(fence.repeat(3))) fence = null;
      continue;
    }
    if (line.startsWith("```") || line.startsWith("~~~")) {
      flush();
      fence = line[0];
      continue;
    }
    const next = index + 1 < lines.length ? stripQuoteMarkers(lines[index + 1].trim()) : null;
    if (isTableRow(line, next, inTable)) {
      flush();
      inTable = true;
      continue;
    }
    inTable = false;
    if (line === "" || isHorizontalRule(line)) {
      flush();
      continue;
    }
    const heading = stripHeading(line);
    if (heading !== null) {
      flush();
      blocks.push(heading);
      continue;
    }
    const item = stripListMarker(line);
    if (item !== null) {
      flush();
      paragraph = item;
      continue;
    }
    if (paragraph) paragraph += " ";
    paragraph += line;
  }
  flush();
  return blocks;
}

/** Same lines as Rust's `str::lines`: no trailing empty line, `\r\n` handled. */
function splitLines(text) {
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines.map((line) => (line.endsWith("\r") ? line.slice(0, -1) : line));
}

function stripQuoteMarkers(line) {
  let rest = line;
  while (rest.startsWith(">")) rest = rest.slice(1).trimStart();
  return rest;
}

/** `|`-rows, the `---|---` separator, and the header row in front of a separator. */
function isTableRow(line, next, inTable) {
  if (line.startsWith("|") || isTableSeparator(line)) return true;
  return line.includes("|") && (inTable || (next !== null && isTableSeparator(next)));
}

function isTableSeparator(line) {
  return line.includes("-") && line.includes("|") && /^[|\-: \t]*$/.test(line);
}

function isHorizontalRule(line) {
  const marks = Array.from(line).filter((c) => !SPACE.test(c));
  return marks.length >= 3 && ["-", "*", "_"].some((mark) => marks.every((c) => c === mark));
}

function stripHeading(line) {
  const hashes = /^#*/.exec(line)[0].length;
  if (hashes < 1 || hashes > 6) return null;
  const rest = line.slice(hashes);
  if (rest && !SPACE.test(rest[0])) return null;
  return rest.trim().replace(/#+$/, "").trim();
}

/** Removes `- `, `* `, `+ `, `1. `, `1) ` and a following `[ ]`/`[x]` task box. */
function stripListMarker(line) {
  let afterBullet = null;
  const bullet = ["- ", "* ", "+ "].find((b) => line.startsWith(b));
  if (bullet) {
    afterBullet = line.slice(bullet.length);
  } else {
    const numbered = /^[0-9]{1,3}(?:\. |\) )/.exec(line);
    if (!numbered) return null;
    afterBullet = line.slice(numbered[0].length);
  }
  let item = afterBullet.trimStart();
  const task = ["[ ] ", "[x] ", "[X] "].find((t) => item.startsWith(t));
  if (task) item = item.slice(task.length);
  return item.trim();
}

/** Collapses spacing around punctuation left behind by dropped words. */
function tidy(text) {
  let out = "";
  for (const ch of text) {
    if (MARKS.has(ch)) {
      out = out.replace(/ +$/, "");
      // Drop marks at the start and doubled marks (", ," → ",", ",." → ".").
      if (!out) continue;
      const prev = out.slice(-1);
      if (MARKS.has(prev)) {
        if (prev === "," && ch !== ",") out = out.slice(0, -1) + ch;
        continue;
      }
      out += ch;
    } else if (SPACE.test(ch)) {
      if (out && !out.endsWith(" ")) out += " ";
    } else {
      out += ch;
    }
  }
  return out.trim();
}

/** Cuts `text` to at most `max` UTF-16 units, at the last sentence end when there is one. */
function truncateAtSentence(text, max) {
  let end = Math.min(max, text.length);
  const lastUnit = text.charCodeAt(end - 1);
  if (end < text.length && lastUnit >= 0xd800 && lastUnit <= 0xdbff) end -= 1;
  const head = text.slice(0, end);
  const sentenceEnd = Math.max(head.lastIndexOf("."), head.lastIndexOf("!"), head.lastIndexOf("?"));
  const space = head.lastIndexOf(" ");
  const cut = sentenceEnd >= 0 ? sentenceEnd + 1 : space >= 0 ? space : head.length;
  let out = head.slice(0, cut).trimEnd();
  if (!BLOCK_END.has(out.slice(-1))) out += ".";
  return out;
}

// ---- Language of the reply ----------------------------------------------------

/**
 * Words agent replies use a lot in only one of the two languages (lowercase). Words both
 * languages use (`die`, `was`, `will`, `also`, `in`) are not counted.
 */
const GERMAN_WORDS = new Set([
  "aber", "alle", "angepasst", "auch", "auf", "behoben", "bei", "beim", "bitte", "dann", "das",
  "dass", "datei", "dateien", "dem", "den", "der", "des", "diese", "dieser", "dieses", "ein",
  "eine", "einem", "einen", "einer", "erledigt", "hat", "habe", "hier", "ich", "ist", "jetzt",
  "kann", "kein", "keine", "mit", "muss", "nach", "neu", "neue", "nicht", "noch", "nun", "nur",
  "oder", "schon", "sich", "sie", "sind", "sollte", "und", "vom", "von", "wenn", "werden", "wie",
  "wir", "wird", "wurde", "wurden", "zu", "zum", "zur",
]);
const ENGLISH_WORDS = new Set([
  "about", "added", "all", "and", "are", "at", "be", "been", "but", "can", "changed", "does",
  "done", "file", "files", "fixed", "for", "from", "has", "have", "here", "i", "if", "is", "it",
  "just", "my", "not", "now", "of", "on", "only", "or", "please", "should", "that", "the",
  "their", "then", "there", "they", "this", "to", "updated", "we", "were", "what", "which",
  "with", "would", "you", "your",
]);
/** Prose read to guess the language; the start of a reply is enough. */
const LANGUAGE_SAMPLE_CHARS = 4_000;

/**
 * Guesses whether a reply is German (`"de"`) or English (`"en"`) from its prose: code,
 * link targets, URLs, and paths do not count. A tie goes to `fallback` (a BCP 47 tag
 * such as the phone's `navigator.language`), then to English.
 */
export function replyLanguage(text, fallback = "") {
  let german = 0;
  let english = 0;
  let sampled = 0;
  for (const block of markdownBlocks(String(text ?? ""))) {
    const prose = stripHtmlTags(stripLinks(stripInlineCode(block)));
    for (const word of prose.split(/\s+/u)) {
      if (!word || word.includes(LEFT_OUT) || isUrl(word) || isPath(word)) continue;
      for (const part of word.toLowerCase().match(/\p{L}+/gu) ?? []) {
        if (GERMAN_WORDS.has(part) || /[äöüß]/.test(part)) german += 1;
        else if (ENGLISH_WORDS.has(part)) english += 1;
      }
    }
    sampled += block.length;
    if (sampled >= LANGUAGE_SAMPLE_CHARS) break;
  }
  if (german !== english) return german > english ? "de" : "en";
  return primaryLanguage(fallback) === "de" ? "de" : "en";
}

/**
 * The BCP 47 tag a browser voice should use for text prepared in `language`: the phone's
 * own tag when it is the same language (keeps `de-AT` or `en-GB`), else a default region.
 */
export function speechLang(language, phoneLang = "") {
  if (primaryLanguage(phoneLang) === language) return phoneLang;
  return language === "de" ? "de-DE" : "en-US";
}

/** `de-AT` → `de`. */
function primaryLanguage(tag) {
  return String(tag ?? "").toLowerCase().split(/[-_]/)[0];
}

// ---- Words within one line ----------------------------------------------------

/** What became of one word: read aloud, left-out content (code, URL), or bare noise. */
const SPOKEN = "spoken";
const LEFT_OUT_WORD = "left-out";
const NOISE = "noise";

/** Turns one line of Markdown prose into speakable words. */
function speakLine(line, language) {
  const cleaned = stripHtmlTags(stripLinks(stripInlineCode(line)));
  const pieces = cleaned
    .split(/\s+/u)
    .filter(Boolean)
    .map((word) => speakWord(word, language));
  dropOrphanedConjunctions(pieces);
  return pieces
    .map((piece) => (piece.kind === SPOKEN ? piece.text : "") + (piece.mark ?? ""))
    .filter(Boolean)
    .join(" ");
}

/**
 * Leaves out a conjunction that would join a left-out word: `A, foo_bar and B` → `A, B`,
 * `foo_bar or baz_qux` → nothing.
 */
function dropOrphanedConjunctions(pieces) {
  const kinds = pieces.map((p) => ({ kind: p.kind, marked: p.mark !== null }));
  const isOpenGap = (index) => index !== -1 && kinds[index].kind === LEFT_OUT_WORD && !kinds[index].marked;
  // Neighbours skip noise without punctuation (emoji between words).
  const skips = (index) => kinds[index].kind === NOISE && !kinds[index].marked;
  pieces.forEach((piece, index) => {
    if (piece.kind !== SPOKEN || !CONJUNCTIONS.has(asciiLower(piece.text))) return;
    let before = index - 1;
    while (before >= 0 && skips(before)) before -= 1;
    let after = index + 1;
    while (after < kinds.length && skips(after)) after += 1;
    if (after >= kinds.length) after = -1;
    const gapAfter = piece.mark === null && isOpenGap(after);
    if (isOpenGap(before) || gapAfter) piece.kind = LEFT_OUT_WORD;
  });
}

/** Keeps a code span when it is a short term, number, or file name (`cargo`, `42`, `Cargo.toml`). */
function stripInlineCode(line) {
  const chars = Array.from(line);
  let out = "";
  let i = 0;
  while (i < chars.length) {
    const ch = chars[i];
    if (ch !== "`") {
      out += ch;
      i += 1;
      continue;
    }
    const ticks = runLength(chars, i, "`");
    const contentStart = i + ticks;
    const close = findTickRun(chars, contentStart, ticks);
    if (close === null) {
      // An unmatched backtick is just noise.
      i = contentStart;
      out += " ";
      continue;
    }
    const content = chars.slice(contentStart, close).join("");
    out += ` ${codeSpanText(content) ?? LEFT_OUT} `;
    i = close + ticks;
  }
  return out;
}

function runLength(chars, start, ch) {
  let n = 0;
  while (chars[start + n] === ch) n += 1;
  return n;
}

function findTickRun(chars, from, ticks) {
  let j = from;
  while (j < chars.length) {
    const len = runLength(chars, j, "`");
    if (len === ticks) return j;
    j += Math.max(len, 1);
  }
  return null;
}

/** `[label](url)` keeps the label, `![alt](url)` and `[^note]` go. */
function stripLinks(line) {
  const chars = Array.from(line);
  let out = "";
  let i = 0;
  while (i < chars.length) {
    const ch = chars[i];
    const isImage = ch === "!" && chars[i + 1] === "[";
    const labelStart = isImage ? i + 1 : i;
    const labelEnd = chars[labelStart] === "[" ? findChar(chars, labelStart + 1, "]") : null;
    if (labelEnd !== null) {
      const label = chars.slice(labelStart + 1, labelEnd).join("");
      const opener = chars[labelEnd + 1];
      let targetEnd = null;
      if (opener === "(") targetEnd = findChar(chars, labelEnd + 2, ")");
      else if (opener === "[") targetEnd = findChar(chars, labelEnd + 2, "]");
      const isFootnote = label.startsWith("^");
      if (targetEnd !== null || isFootnote) {
        if (!isImage && !isFootnote) out += label;
        i = (targetEnd ?? labelEnd) + 1;
        continue;
      }
    }
    out += ch;
    i += 1;
  }
  return out;
}

function findChar(chars, from, target) {
  const index = chars.indexOf(target, from);
  return index < 0 ? null : index;
}

/** Removes `<tag …>` and `</tag>` (HTML in Markdown) and `<https://…>` autolinks. */
function stripHtmlTags(line) {
  const chars = Array.from(line);
  let out = "";
  let i = 0;
  while (i < chars.length) {
    const ch = chars[i];
    // `Vec<i64>` is a generic, not a tag: tags do not stick to a word.
    const glued = i > 0 && ALNUM.test(chars[i - 1]);
    const end = ch === "<" && !glued ? findChar(chars, i + 1, ">") : null;
    if (end !== null) {
      const inner = chars.slice(i + 1, end).join("");
      const tag = inner.replace(/^\/+/, "");
      const isAutolink = tag.includes("://") || tag.startsWith("www.");
      if (isAutolink || (/^[A-Za-z]/.test(tag) && !inner.includes(" "))) {
        out += isAutolink ? ` ${LEFT_OUT} ` : " ";
        i = end + 1;
        continue;
      }
    }
    out += ch;
    i += 1;
  }
  return out;
}

/** Speaks one whitespace-separated word, or drops it (keeping clause punctuation). */
function speakWord(word, language) {
  let front = word;
  while (front && LEADING_NOISE.has(front[0])) front = front.slice(1);
  const [core, mark] = splitTrailing(front);
  const [text, kind] = speakCore(core, language);
  return { text, mark, kind };
}

/** Splits `word` into its core and the clause punctuation it ends with. */
function splitTrailing(word) {
  let mark = null;
  let core = word;
  for (;;) {
    const before = core;
    while (core && TRAILING_NOISE.has(core.slice(-1))) core = core.slice(0, -1);
    const last = core.slice(-1);
    if (last && MARKS.has(last)) {
      // Keep the outermost mark: "it." / "it?!" → '.' / '?'.
      if (mark === null || last === "?" || last === "!") mark = last;
      core = core.slice(0, -1);
    }
    if (core === before) break;
  }
  return [core, mark];
}

/** The spoken text of a word's core and what became of it (`SPOKEN`, `LEFT_OUT_WORD`, `NOISE`). */
function speakCore(rawCore, language) {
  const leftOut = ["", LEFT_OUT_WORD];
  // German optional endings: `Datei(en)`, `Test(s)` → the base word.
  const core = optionalEndingBase(rawCore) ?? rawCore;
  if (!core) return ["", NOISE];
  if (core.includes(LEFT_OUT) || isUrl(core)) return leftOut;
  if (DASHES.has(core)) return [",", SPOKEN];
  const version = speakVersion(core, language);
  if (version !== null) return [version, SPOKEN];
  if (isPath(core) && ALNUM.test(core)) {
    const path = speakPath(core, language);
    return path === null ? leftOut : [path, SPOKEN];
  }
  const number = digitGroups(core);
  if (number !== null) return [number, SPOKEN];
  if (isIdentifier(core) || isHash(core)) return leftOut;
  const cleaned = Array.from(core)
    .map((c) => (BLANKED.has(c) || isEmoji(c) ? " " : c))
    .join("")
    .trim()
    .replace(/^#+/, "")
    .trim();
  if (!ALNUM.test(cleaned)) return SPOKEN_SYMBOLS.has(cleaned) ? [cleaned, SPOKEN] : ["", NOISE];
  if (Array.from(cleaned).length > MAX_WORD_CHARS) return leftOut;
  const words = cleaned
    .split(/\s+/u)
    .filter(Boolean)
    .map((w) => pronounce(w, language));
  return [words.join(" "), SPOKEN];
}

/** `Datei(en` (the closing `)` is already trimmed) → `Datei`. */
function optionalEndingBase(core) {
  const open = core.indexOf("(");
  if (open < 0) return null;
  const base = Array.from(core.slice(0, open));
  const ending = Array.from(core.slice(open + 1));
  const ok =
    ending.length >= 1 &&
    ending.length <= 3 &&
    ending.every((c) => LOWER.test(c)) &&
    base.length >= 2 &&
    base.every((c) => ALPHA.test(c));
  return ok ? base.join("") : null;
}

function isUrl(core) {
  const lower = asciiLower(core);
  return ["http://", "https://", "ftp://", "file://", "mailto:", "www."].some((p) => lower.startsWith(p));
}

function asciiLower(text) {
  return text.replace(/[A-Z]+/g, (s) => s.toLowerCase());
}

/** Commit hashes and similar hex runs (`3c350f9`, `fd270eb3d1eb…`). */
function isHash(core) {
  return core.length >= 7 && /^[0-9a-fA-F]+$/.test(core) && /[0-9]/.test(core) && /[a-fA-F]/.test(core);
}

/** Emoji, pictographs, arrows, box drawing, and the joiners that glue emoji together. */
function isEmoji(c) {
  const cp = c.codePointAt(0);
  return (
    (cp >= 0x1f000 && cp <= 0x1faff) ||
    (cp >= 0x2190 && cp <= 0x21ff) ||
    (cp >= 0x2300 && cp <= 0x23ff) ||
    (cp >= 0x2500 && cp <= 0x27bf) ||
    (cp >= 0x2b00 && cp <= 0x2bff) ||
    (cp >= 0xfe00 && cp <= 0xfe0f) ||
    cp === 0x200d ||
    cp === 0x20e3 ||
    (cp >= 0xe0020 && cp <= 0xe007f)
  );
}
