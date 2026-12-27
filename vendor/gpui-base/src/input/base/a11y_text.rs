//! An input's or a text view's text as AccessKit text runs.
//!
//! AccessKit gives an assistive client a field's text, caret and selection only when the
//! field's node has `Role::TextRun` children (`accesskit_consumer` `supports_text_ranges`):
//! the macOS adapter then answers `AXNumberOfCharacters`, `AXSelectedTextRange` and the text
//! range calls, the AT-SPI adapter offers the Text interface, and the UIA adapter offers the
//! Text pattern. Without runs a screen reader cannot read what was typed.
//!
//! The runs are captured at render time from the editor's text and active selection and
//! pushed as synthetic children with `a11y_synthetic_children`. A character is a grapheme
//! cluster, as the editor moves its caret. Character positions come from the previous frame's
//! layout and are given only while that layout holds exactly the current text, so a run is
//! never described with another text's geometry; the next frame brings them. A multi-line
//! editor gets one run per line (a line keeps its line break), without character positions:
//! its layout covers only the visible, possibly wrapped, lines.
//!
//! CresoEdit patch: a line keeps its key ([`RunKey`]) and its nodes until it is edited, also
//! when lines are added or removed above it, so a frame only builds the nodes of the lines
//! that changed and the platform is only told about those.
use super::{InputBaseState, kind::InputModeKind};
use crate::input::{Rope, RopeExt as _};
use gpui::{Bounds, Pixels, Window, accesskit};
use std::{cell::RefCell, rc::Rc};
use sum_tree::Bias;
use unicode_segmentation::UnicodeSegmentation as _;

/// Multi-line editors above this many UTF-8 bytes expose only an excerpt around
/// the caret, without the full value or whole-document SetValue, so assistive
/// technology does not copy multi-megabyte documents every frame (#4086).
pub(super) const FULL_ACCESSIBILITY_TEXT_LIMIT: usize = 1024 * 1024;

// Keep the number of possible text nodes bounded even for mostly empty lines.
const MAX_ACCESSIBILITY_EXCERPT_BYTES: usize = 4 * 1024;

impl<M: InputModeKind> InputBaseState<M> {
    fn accessibility_text_limit(&self) -> Option<usize> {
        self.is_multi_line()
            .then_some(FULL_ACCESSIBILITY_TEXT_LIMIT)
    }

    pub(super) fn exposes_full_accessibility_text(&self) -> bool {
        self.accessibility_text_limit()
            .is_none_or(|limit| self.text.len() <= limit)
    }

    /// The runs for this frame, or None where the field gives no text: no accessibility
    /// client, or a masked or unexposed value.
    /// `full_text` shares the copy made for the accessible value. Large bounded
    /// fields copy only their excerpt and leave the full value absent.
    pub(super) fn accessibility_text_runs(
        &mut self,
        full_text: Option<&str>,
        window: &Window,
    ) -> Option<A11yTextRuns> {
        let accessibility = self.accessibility.as_ref()?;
        if !window.is_a11y_active() || !accessibility.value_exposed() || self.masked {
            return None;
        }
        let range = self.selected_range();
        let selection = if self.is_selection_reversed() {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        let scale = window.scale_factor();
        let Some(text) = full_text else {
            self.a11y_text_cache = None;
            let limit = self.accessibility_text_limit()?;
            return capture_excerpt(&self.text, selection, limit, scale);
        };
        if self.is_multi_line() {
            // Multi-line runs carry no character positions, so they depend only on the
            // text and can be kept between frames.
            return A11yTextCache::runs(&mut self.a11y_text_cache, text, Some(selection), scale);
        }
        // The previous frame's layout describes this text only while its one line has
        // exactly this text's length.
        let has_layout = !self.is_multi_line()
            && self.last_layout.as_ref().is_some_and(|layout| {
                layout.lines.len() == 1
                    && layout.visible_line_byte_offsets.first() == Some(&0)
                    && layout.lines[0].len() == text.len()
            });
        A11yTextRuns::capture(text, Some(selection), scale, |bytes| {
            has_layout.then(|| self.range_to_bounds(&bytes)).flatten()
        })
    }
}

fn capture_excerpt(
    text: &Rope,
    (anchor, focus): (usize, usize),
    limit: usize,
    scale: f32,
) -> Option<A11yTextRuns> {
    let budget = limit.min(MAX_ACCESSIBILITY_EXCERPT_BYTES);
    let before = budget / 2;
    let focus = text.clip_offset(focus, Bias::Left);
    let start = text.clip_offset(focus.saturating_sub(before), Bias::Right);
    let end = text.clip_offset(focus.saturating_add(budget - before), Bias::Left);
    let selection = (anchor.clamp(start, end) - start, focus - start);
    let excerpt = text.slice(start..end).to_string();
    A11yTextRuns::capture(&excerpt, Some(selection), scale, |_| None)
}

/// AccessKit's per-run lists hold `u8`s, so a run holds at most this many characters.
const RUN_CHARACTERS: usize = u8::MAX as usize;

/// Names a run in its field: its line's number and its place in that line. A line's number is
/// not its position: it stays when lines above it come or go.
type RunKey = (u64, usize);

/// The key of the empty run after a text that ends in a line break.
const END_KEY: RunKey = (u64::MAX, 0);

/// A run's node, kept for the field it was built for.
struct BuiltNode {
    parent: accesskit::NodeId,
    id: accesskit::NodeId,
    node: Rc<accesskit::Node>,
}

/// One run's share of the field's text.
struct Run {
    key: RunKey,
    text: String,
    character_lengths: Vec<u8>,
    word_starts: Vec<u8>,
    /// Each character's left edge and advance, in physical pixels, relative to `bounds.x0`.
    geometry: Option<(Vec<f32>, Vec<f32>)>,
    bounds: Option<accesskit::Rect>,
    /// Whether the next run continues this run's line (a line longer than one run).
    continues: bool,
    built: RefCell<Option<BuiltNode>>,
}

/// One line of the text, its break included, as the runs that describe it.
struct Line {
    number: u64,
    bytes: usize,
    characters: usize,
    runs: Vec<Rc<Run>>,
}

/// The field's text runs and its selection, as character positions in those runs.
pub(crate) struct A11yTextRuns {
    runs: Vec<Rc<Run>>,
    /// The index of each run's first character in the whole text.
    starts: Vec<usize>,
    /// The (anchor, focus) character indices, or None where nothing is selected and there
    /// is no caret, as in read-only text.
    selection: Option<(usize, usize)>,
}

/// One grapheme of the field: its bytes in the text and, when known, its laid-out bounds.
pub(crate) struct Grapheme<'a> {
    pub(crate) text: &'a str,
    pub(crate) is_word_start: bool,
    pub(crate) bounds: Option<Bounds<Pixels>>,
}

/// Split `text`, which starts at byte `base` of the whole text and at a line start, into
/// lines of runs, numbered by `next_number`. None where a grapheme is too long to describe.
fn capture_lines(
    text: &str,
    base: usize,
    scale: f32,
    mut next_number: impl FnMut() -> u64,
    bounds_of: impl Fn(std::ops::Range<usize>) -> Option<Bounds<Pixels>>,
) -> Option<Vec<Line>> {
    // Stream the text one line at a time: only the current line's graphemes are held, so
    // a large document costs its runs, not a record per grapheme of the whole text.
    let mut lines = Vec::new();
    let mut line: Vec<Grapheme<'_>> = Vec::new();
    let mut line_bytes = 0;
    let mut was_space = true;
    let mut flush = |line: &mut Vec<Grapheme<'_>>, lines: &mut Vec<Line>, bytes: &mut usize| {
        if line.is_empty() {
            return;
        }
        let has_geometry = line.iter().all(|g| g.bounds.is_some());
        let count = line.len().div_ceil(RUN_CHARACTERS);
        let number = next_number();
        let runs = line
            .chunks(RUN_CHARACTERS)
            .enumerate()
            .map(|(index, chunk)| {
                let mut run = Run::new((number, index), chunk, has_geometry, scale);
                run.continues = index + 1 < count;
                Rc::new(run)
            })
            .collect();
        lines.push(Line {
            number,
            bytes: std::mem::take(bytes),
            characters: line.len(),
            runs,
        });
        line.clear();
    };
    for (offset, grapheme) in text.grapheme_indices(true) {
        // A grapheme longer than a u8 of bytes cannot be described; expose nothing rather
        // than a run whose lengths do not add up to its text.
        if grapheme.len() > usize::from(u8::MAX) {
            return None;
        }
        let offset = base + offset;
        // A word starts at the first character after whitespace, so trailing whitespace
        // stays with the word before it (AccessKit's `word_starts` convention).
        let is_space = grapheme.chars().all(char::is_whitespace);
        let is_word_start = was_space && !is_space && offset != 0;
        was_space = is_space;
        line_bytes += grapheme.len();
        line.push(Grapheme {
            text: grapheme,
            is_word_start,
            bounds: bounds_of(offset..offset + grapheme.len()),
        });
        if is_line_break(grapheme) {
            flush(&mut line, &mut lines, &mut line_bytes);
        }
    }
    flush(&mut line, &mut lines, &mut line_bytes);
    Some(lines)
}

/// A multi-line field's lines kept between frames, so an edit splits only the lines it
/// touched into characters again, not the whole document (#4791).
#[derive(Default)]
pub(super) struct A11yTextCache {
    text: String,
    scale: f32,
    lines: Vec<Line>,
    /// The number of the next line that replaces no other.
    next_number: u64,
}

impl A11yTextCache {
    /// The runs of `text`, reusing the lines before and after its difference from the
    /// previous text.
    pub(super) fn runs(
        cache: &mut Option<Self>,
        text: &str,
        selection: Option<(usize, usize)>,
        scale: f32,
    ) -> Option<A11yTextRuns> {
        let mut next = cache
            .take()
            .filter(|old| old.scale == scale)
            .unwrap_or_else(|| Self {
                scale,
                ..Self::default()
            });
        next.update(text)?;
        let runs = A11yTextRuns::from_lines(&next.lines, text, selection, scale);
        *cache = Some(next);
        Some(runs)
    }

    fn update(&mut self, text: &str) -> Option<()> {
        let old = self.text.as_bytes();
        let new = text.as_bytes();
        if old == new {
            return Some(());
        }
        let prefix = common_prefix(old, new);
        let suffix = common_suffix(&old[prefix..], &new[prefix..]);
        // Keep a leading line only while the byte after it is unchanged too, so a "\r" at
        // its end cannot join a following "\n" in the new text. Keep a trailing line only
        // while the byte before it, its line break, is unchanged.
        let mut lines = std::mem::take(&mut self.lines).into_iter().peekable();
        let mut kept = Vec::new();
        let mut head = 0;
        while let Some(line) = lines.next_if(|line| head + line.bytes < prefix) {
            head += line.bytes;
            kept.push(line);
        }
        let rest: Vec<Line> = lines.collect();
        let old_tail_start = old.len() - suffix;
        let mut tail_bytes = 0;
        let mut tail = rest.len();
        while tail > 0 {
            let start = old.len() - tail_bytes - rest[tail - 1].bytes;
            if start <= old_tail_start || start <= head {
                break;
            }
            tail -= 1;
            tail_bytes += rest[tail].bytes;
        }
        let middle_end = new.len() - tail_bytes;
        // An edited line keeps its number, so it changes its node instead of replacing it.
        let mut replaced = rest[..tail].iter().map(|line| line.number);
        let next_number = &mut self.next_number;
        let middle = capture_lines(
            &text[head..middle_end],
            head,
            self.scale,
            || replaced.next().unwrap_or_else(|| advance(next_number)),
            |_| None,
        )?;
        kept.extend(middle);
        kept.extend(rest.into_iter().skip(tail));
        self.lines = kept;
        self.text.clear();
        self.text.push_str(text);
        Some(())
    }
}

/// Returns `number` and moves it on.
fn advance(number: &mut u64) -> u64 {
    let current = *number;
    *number += 1;
    current
}

/// Compared this many bytes at a time, which the compiler turns into a memory comparison.
const COMPARED_BYTES: usize = 256;

/// How many bytes `a` and `b` start with in common.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let blocks = a
        .chunks_exact(COMPARED_BYTES)
        .zip(b.chunks_exact(COMPARED_BYTES))
        .take_while(|(a, b)| a == b)
        .count()
        * COMPARED_BYTES;
    let rest = a[blocks..].iter().zip(&b[blocks..]);
    blocks + rest.take_while(|(a, b)| a == b).count()
}

/// How many bytes `a` and `b` end with in common.
fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let blocks = a
        .rchunks_exact(COMPARED_BYTES)
        .zip(b.rchunks_exact(COMPARED_BYTES))
        .take_while(|(a, b)| a == b)
        .count()
        * COMPARED_BYTES;
    let (a, b) = (&a[..a.len() - blocks], &b[..b.len() - blocks]);
    let rest = a.iter().rev().zip(b.iter().rev());
    blocks + rest.take_while(|(a, b)| a == b).count()
}

impl A11yTextRuns {
    /// `selection` is the active selection as byte offsets (anchor, focus), or None; `bounds_of`
    /// gives a byte range's laid-out bounds in window coordinates, or None.
    pub(crate) fn capture(
        text: &str,
        selection: Option<(usize, usize)>,
        scale: f32,
        bounds_of: impl Fn(std::ops::Range<usize>) -> Option<Bounds<Pixels>>,
    ) -> Option<Self> {
        let mut number = 0;
        let lines = capture_lines(text, 0, scale, || advance(&mut number), bounds_of)?;
        Some(Self::from_lines(&lines, text, selection, scale))
    }

    fn from_lines(
        lines: &[Line],
        text: &str,
        selection: Option<(usize, usize)>,
        scale: f32,
    ) -> Self {
        let mut runs = Vec::new();
        let mut starts = Vec::new();
        let mut start = 0;
        for line in lines {
            for run in &line.runs {
                runs.push(run.clone());
                starts.push(start);
                start += run.len();
            }
        }
        if runs.last().is_none_or(|run| run.ends_line()) {
            // An empty field, or a text ending in a line break, still has a caret after its
            // last character, and a caret needs a run to sit in.
            runs.push(Rc::new(Run::new(END_KEY, &[], false, scale)));
            starts.push(start);
        }
        Self {
            runs,
            starts,
            selection: selection.map(|(anchor, focus)| {
                (
                    character_index(lines, text, anchor),
                    character_index(lines, text, focus),
                )
            }),
        }
    }

    /// The whole text, as the runs hold it.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// The (anchor, focus) character indices of the selection, if any.
    #[cfg(test)]
    pub(crate) fn selection(&self) -> Option<(usize, usize)> {
        self.selection
    }

    pub(crate) fn push(&self, builder: &mut gpui::A11ySubtreeBuilder) {
        let nodes: Vec<_> = self.runs.iter().map(|run| run.node(builder)).collect();
        let ids: Vec<_> = nodes.iter().map(|(id, _)| *id).collect();
        let selection = self
            .selection
            .map(|(anchor, focus)| accesskit::TextSelection {
                anchor: position(self, &ids, anchor),
                focus: position(self, &ids, focus),
            });
        for (id, node) in nodes {
            builder.push_shared_child(id, node);
        }
        if let Some(selection) = selection {
            builder.parent_node().set_text_selection(selection);
        }
    }
}

impl Run {
    /// The run's id and node under the field `builder` describes, built once per field.
    fn node(&self, builder: &gpui::A11ySubtreeBuilder) -> (accesskit::NodeId, Rc<accesskit::Node>) {
        let parent = builder.parent_id();
        let mut built = self.built.borrow_mut();
        if let Some(built) = built.as_ref().filter(|built| built.parent == parent) {
            return (built.id, built.node.clone());
        }
        let id_of = |key: RunKey| builder.synthetic_node_id(("text-run", key));
        let (line, index) = self.key;
        let id = id_of(self.key);
        let mut node = accesskit::Node::new(accesskit::Role::TextRun);
        node.set_text_direction(accesskit::TextDirection::LeftToRight);
        if self.continues {
            node.set_next_on_line(id_of((line, index + 1)));
        }
        if index > 0 {
            node.set_previous_on_line(id_of((line, index - 1)));
        }
        node.set_value(self.text.as_str());
        node.set_character_lengths(self.character_lengths.as_slice());
        node.set_word_starts(self.word_starts.as_slice());
        if let Some((positions, widths)) = &self.geometry {
            node.set_character_positions(positions.as_slice());
            node.set_character_widths(widths.as_slice());
        }
        if let Some(bounds) = self.bounds {
            node.set_bounds(bounds);
        }
        let node = Rc::new(node);
        *built = Some(BuiltNode {
            parent,
            id,
            node: node.clone(),
        });
        (id, node)
    }

    fn new(key: RunKey, chunk: &[Grapheme<'_>], has_geometry: bool, scale: f32) -> Self {
        let text: String = chunk.iter().map(|g| g.text).collect();
        let character_lengths = chunk.iter().map(|g| g.text.len() as u8).collect();
        let word_starts = chunk
            .iter()
            .enumerate()
            .filter(|(_, g)| g.is_word_start)
            .map(|(index, _)| index as u8)
            .collect();
        let bounds: Option<Vec<Bounds<Pixels>>> =
            has_geometry.then(|| chunk.iter().filter_map(|g| g.bounds).collect());
        let run_bounds = bounds.as_ref().and_then(|all| union(all, scale));
        let geometry = bounds.zip(run_bounds).map(|(all, run)| {
            let positions = all
                .iter()
                .map(|b| f32::from(b.origin.x) * scale - run.x0 as f32)
                .collect();
            let widths = all
                .iter()
                .map(|b| f32::from(b.size.width) * scale)
                .collect();
            (positions, widths)
        });
        Self {
            key,
            text,
            character_lengths,
            word_starts,
            geometry,
            bounds: run_bounds,
            continues: false,
            built: RefCell::default(),
        }
    }

    fn len(&self) -> usize {
        self.character_lengths.len()
    }

    /// Whether this run ends its line with a line break.
    fn ends_line(&self) -> bool {
        self.text.ends_with(['\n', '\r'])
    }
}

fn is_line_break(grapheme: &str) -> bool {
    matches!(grapheme, "\n" | "\r\n" | "\r")
}

/// The grapheme index at byte `offset`, counting a grapheme the offset falls inside as before it.
/// Whole lines before the offset are counted from their lengths, not split again.
fn character_index(lines: &[Line], text: &str, offset: usize) -> usize {
    let mut bytes = 0;
    let mut characters = 0;
    for line in lines {
        if bytes + line.bytes >= offset {
            break;
        }
        bytes += line.bytes;
        characters += line.characters;
    }
    let rest = &text[bytes..];
    characters
        + rest
            .grapheme_indices(true)
            .take_while(|(start, _)| bytes + *start < offset)
            .count()
}

/// The position of the `index`-th character of the whole text, in its run. An index at the
/// end of a run that does not end in a line break sits at that run's end, never at the start
/// of the next run; after a line break it sits at the start of the next line.
fn position(
    runs: &A11yTextRuns,
    ids: &[accesskit::NodeId],
    index: usize,
) -> accesskit::TextPosition {
    let last = runs.runs.len() - 1;
    let run = runs
        .runs
        .iter()
        .zip(&runs.starts)
        .position(|(run, start)| {
            let end = start + run.len();
            index < end || (index == end && !run.ends_line())
        })
        .unwrap_or(last);
    accesskit::TextPosition {
        node: ids[run],
        character_index: index
            .saturating_sub(runs.starts[run])
            .min(runs.runs[run].len()),
    }
}

/// The physical-pixel rectangle around every bounds in `all`.
fn union(all: &[Bounds<Pixels>], scale: f32) -> Option<accesskit::Rect> {
    let first = all.first()?;
    let mut rect = *first;
    for bounds in &all[1..] {
        rect = rect.union(bounds);
    }
    Some(accesskit::Rect {
        x0: f64::from(f32::from(rect.origin.x) * scale),
        y0: f64::from(f32::from(rect.origin.y) * scale),
        x1: f64::from(f32::from(rect.origin.x + rect.size.width) * scale),
        y1: f64::from(f32::from(rect.origin.y + rect.size.height) * scale),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(text: &str, selection: (usize, usize)) -> A11yTextRuns {
        A11yTextRuns::capture(text, Some(selection), 1.0, |_| None).unwrap()
    }

    fn anchor(runs: &A11yTextRuns) -> usize {
        runs.selection.unwrap().0
    }

    fn focus(runs: &A11yTextRuns) -> usize {
        runs.selection.unwrap().1
    }

    fn texts(runs: &A11yTextRuns) -> Vec<&str> {
        runs.runs.iter().map(|run| run.text.as_str()).collect()
    }

    fn at(runs: &A11yTextRuns, index: usize) -> (usize, usize) {
        let ids: Vec<_> = (0..runs.runs.len() as u64).map(accesskit::NodeId).collect();
        let p = position(runs, &ids, index);
        (p.node.0 as usize, p.character_index)
    }

    #[test]
    fn a_single_line_is_one_run() {
        let runs = capture("abc", (1, 1));
        assert_eq!(texts(&runs), ["abc"]);
        assert_eq!(at(&runs, focus(&runs)), (0, 1));
        assert_eq!(at(&runs, 3), (0, 3));
    }

    #[test]
    fn an_empty_text_has_a_run_for_the_caret() {
        let runs = capture("", (0, 0));
        assert_eq!(texts(&runs), [""]);
        assert_eq!(at(&runs, 0), (0, 0));
    }

    #[test]
    fn each_line_is_a_run_keeping_its_break() {
        let runs = capture("ab\ncd\r\ne", (0, 0));
        assert_eq!(texts(&runs), ["ab\n", "cd\r\n", "e"]);
        assert_eq!(runs.runs[1].character_lengths, [1, 1, 2]);
        // After a break the caret is at the next line's start.
        assert_eq!(at(&runs, 3), (1, 0));
        assert_eq!(at(&runs, 2), (0, 2));
        assert_eq!(at(&runs, 6), (2, 0));
        assert_eq!(at(&runs, 7), (2, 1));
    }

    #[test]
    fn a_trailing_break_gets_an_empty_last_line() {
        let runs = capture("ab\n", (3, 3));
        assert_eq!(texts(&runs), ["ab\n", ""]);
        assert_eq!(at(&runs, focus(&runs)), (1, 0));
    }

    #[test]
    fn a_selection_across_lines_maps_both_ends() {
        let text = "one\ntwo";
        // Reversed: anchor after "tw", focus after "o".
        let runs = capture(text, (6, 1));
        assert_eq!(at(&runs, anchor(&runs)), (1, 2));
        assert_eq!(at(&runs, focus(&runs)), (0, 1));
    }

    #[test]
    fn a_long_line_continues_over_runs() {
        let line = "x".repeat(RUN_CHARACTERS + 3);
        let text = format!("{line}\ny");
        let runs = capture(&text, (0, 0));
        assert_eq!(runs.runs.len(), 3);
        assert!(runs.runs[0].continues);
        assert!(!runs.runs[1].continues);
        assert_eq!(runs.runs[1].text, "xxx\n");
        // The end of a full run stays in it.
        assert_eq!(at(&runs, RUN_CHARACTERS), (0, RUN_CHARACTERS));
        assert_eq!(at(&runs, RUN_CHARACTERS + 4), (2, 0));
    }

    #[test]
    fn text_without_a_selection_has_no_caret() {
        let runs = A11yTextRuns::capture("ab\ncd", None, 1.0, |_| None).unwrap();
        assert_eq!(texts(&runs), ["ab\n", "cd"]);
        assert!(runs.selection.is_none());
    }

    #[test]
    fn characters_are_grapheme_clusters() {
        let runs = capture("a🎉\nğ", (0, 0));
        assert_eq!(runs.runs[0].character_lengths, [1, 4, 1]);
        assert_eq!(runs.runs[1].character_lengths, [2]);
    }

    #[test]
    fn a_large_document_is_navigable_from_start_to_end() {
        let lines = 20_000;
        let text: String = (0..lines).map(|i| format!("line {i}\n")).collect();
        let middle = text.find("line 10000\n").unwrap();
        let runs = capture(&text, (middle, middle));
        // One run per line plus the empty last line after the trailing break.
        assert_eq!(runs.runs.len(), lines + 1);
        assert_eq!(runs.runs[0].text, "line 0\n");
        assert_eq!(runs.runs[10_000].text, "line 10000\n");
        assert_eq!(runs.runs[lines - 1].text, format!("line {}\n", lines - 1));
        assert_eq!(at(&runs, 0), (0, 0));
        assert_eq!(at(&runs, focus(&runs)), (10_000, 0));
        assert_eq!(at(&runs, text.len()), (lines, 0));
        // Words keep starting after whitespace across run boundaries.
        assert_eq!(runs.runs[1].word_starts, [0, 5]);
    }

    #[test]
    fn bounded_excerpt_preserves_unicode_and_clips_reversed_selection() {
        let prefix = "界".repeat(3000);
        let focus = prefix.len();
        let text = Rope::from(format!("{prefix}here{}", "🦀".repeat(3000)));
        let runs = capture_excerpt(&text, (text.len(), focus), 16 * 1024, 1.).unwrap();
        let excerpt = runs.text();
        assert!(excerpt.len() <= MAX_ACCESSIBILITY_EXCERPT_BYTES);
        assert!(excerpt.ends_with('🦀'));
        let (anchor, focus) = runs.selection().unwrap();
        assert_eq!(anchor, excerpt.graphemes(true).count());
        assert_eq!(excerpt.graphemes(true).nth(focus), Some("h"));
    }

    fn describe(runs: &A11yTextRuns) -> Vec<(String, Vec<u8>, Vec<u8>, bool, usize)> {
        runs.runs
            .iter()
            .zip(&runs.starts)
            .map(|(run, start)| {
                (
                    run.text.clone(),
                    run.character_lengths.clone(),
                    run.word_starts.clone(),
                    run.continues,
                    *start,
                )
            })
            .collect()
    }

    #[test]
    fn cached_runs_after_edits_match_a_fresh_capture() {
        let long = "y".repeat(RUN_CHARACTERS + 10);
        let steps: Vec<String> = vec![
            "one\ntwo three\nfour\n".into(),
            "one\ntwo three\nfour\n".into(),
            "one\ntwoX three\nfour\n".into(),
            "one\ntwoX three\nfour\nfive".into(),
            "one\nfour\nfive".into(),
            "zero\none\nfour\nfive".into(),
            "zero\r\none\nfour\nfive".into(),
            "zero\r\r\none\nfour\nfive".into(),
            "zero\r\none\nfour\nfive\n".into(),
            format!("zero\n{long}\n🎉 ğ\nfive\n"),
            format!("zero\n{long}x\n🎉 ğ\nfive\n"),
            "a\n\n\nb".into(),
            "a\n\nb".into(),
            "".into(),
            "x".into(),
            " x\n x".into(),
            "x\n x".into(),
        ];
        let mut cache = None;
        for text in &steps {
            let selection = Some((text.len() / 2, text.len()));
            let selection = selection.map(|(a, f)| {
                let clip = |o: usize| (0..=o).rev().find(|o| text.is_char_boundary(*o)).unwrap();
                (clip(a), clip(f))
            });
            let cached = A11yTextCache::runs(&mut cache, text, selection, 1.0).unwrap();
            let fresh = A11yTextRuns::capture(text, selection, 1.0, |_| None).unwrap();
            assert_eq!(describe(&cached), describe(&fresh), "{text:?}");
            assert_eq!(cached.selection, fresh.selection, "{text:?}");
        }
    }

    #[test]
    fn an_unchanged_line_keeps_its_runs_across_an_edit() {
        let mut cache = None;
        let before = A11yTextCache::runs(&mut cache, "a\nb\nc\n", None, 1.0).unwrap();
        let after = A11yTextCache::runs(&mut cache, "a\nbX\nc\n", None, 1.0).unwrap();
        assert!(Rc::ptr_eq(&before.runs[0], &after.runs[0]));
        assert!(!Rc::ptr_eq(&before.runs[1], &after.runs[1]));
        assert!(Rc::ptr_eq(&before.runs[2], &after.runs[2]));
        // The edited line changes its node instead of replacing it.
        assert_eq!(before.runs[1].key, after.runs[1].key);
    }

    #[test]
    fn a_line_keeps_its_key_when_lines_above_it_come_and_go() {
        let mut cache = None;
        let mut keys = |text: &str| -> Vec<RunKey> {
            let runs = A11yTextCache::runs(&mut cache, text, None, 1.0).unwrap();
            let keys: Vec<_> = runs.runs.iter().map(|run| run.key).collect();
            let unique: std::collections::HashSet<_> = keys.iter().collect();
            assert_eq!(unique.len(), keys.len(), "{text:?}");
            keys
        };
        let first = keys("a\nb\nc\nd\n");
        // The line right below the change may be captured again, those after it are not.
        let added = keys("a\nnew\nand\nb\nc\nd\n");
        assert_eq!(added[0], first[0]);
        assert_eq!(added[4..], first[2..]);
        let removed = keys("a\nc\nd\n");
        assert_eq!(removed[2..], first[3..]);
        keys("b\nx\ny\nc\nd");
        keys("");
        keys("b\nb\nb\n");
    }

    #[test]
    fn common_ends_are_counted_across_blocks() {
        for len in [0, 1, COMPARED_BYTES, COMPARED_BYTES * 2 + 7] {
            let text = vec![b'a'; len];
            assert_eq!(common_prefix(&text, &text), len);
            assert_eq!(common_suffix(&text, &text), len);
            for at in 0..len {
                let mut other = text.clone();
                other[at] = b'b';
                assert_eq!(common_prefix(&text, &other), at);
                assert_eq!(common_suffix(&text, &other), len - at - 1);
                other.remove(at);
                assert_eq!(common_prefix(&text, &other), len - 1);
                assert_eq!(common_suffix(&text, &other), len - 1);
            }
        }
    }
}
