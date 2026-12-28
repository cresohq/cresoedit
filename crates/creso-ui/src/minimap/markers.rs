//! Git changes and Find in File hits in minimap coordinates, merged into as few spans as
//! possible and cached until the text, the marks, the search, or the size change.

use std::ops::Range;
use std::rc::Rc;

use creso_core::Rope;
use creso_git::GutterChangeKind;
use creso_kit::component::input::RopeExt as _;

use super::layout::{MinimapLayout, Span, merge_spans};

/// What a marker shows; each kind has its own color and lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum MarkerKind {
    Added,
    Modified,
    Deleted,
    SearchHit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MinimapMarker {
    pub(super) kind: MarkerKind,
    pub(super) span: Span,
}

/// Everything the cached markers depend on.
#[derive(Debug, PartialEq)]
pub(super) struct MarkerKey {
    pub(super) revision: u64,
    pub(super) git_generation: u64,
    /// The editor's shared search-hit list. Holding it keeps its address from being reused.
    pub(super) search: Option<SharedHits>,
    pub(super) layout: MinimapLayout,
}

/// A search-hit list compared by identity: the editor replaces the list on every new search.
#[derive(Debug)]
pub(super) struct SharedHits(pub(super) Rc<Vec<Range<usize>>>);

impl PartialEq for SharedHits {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Markers for lines given as `(kind, first, last)` (inclusive), merged per kind.
pub(super) fn build_markers(
    layout: &MinimapLayout,
    lines: impl IntoIterator<Item = (MarkerKind, usize, usize)>,
) -> Vec<MinimapMarker> {
    let mut by_kind: Vec<(MarkerKind, Vec<Span>)> = Vec::new();
    for (kind, first, last) in lines {
        let span = layout.marker(first, last);
        match by_kind.iter_mut().find(|(existing, _)| *existing == kind) {
            Some((_, spans)) => spans.push(span),
            None => by_kind.push((kind, vec![span])),
        }
    }
    by_kind.sort_by_key(|(kind, _)| *kind);
    by_kind
        .into_iter()
        .flat_map(|(kind, spans)| {
            merge_spans(spans)
                .into_iter()
                .map(move |span| MinimapMarker { kind, span })
        })
        .collect()
}

/// Lines `(first, last)` (inclusive) covered by the byte `range` of `text`. Empty ranges, such as
/// Git deletion boundaries, cover the line they sit on.
pub(super) fn byte_range_lines(text: &Rope, range: &Range<usize>) -> (usize, usize) {
    let first = text.offset_to_point(range.start).row;
    let last = if range.end > range.start {
        text.offset_to_point(range.end - 1).row
    } else {
        first
    };
    (first, last.max(first))
}

/// Marker kind of a Git change.
pub(super) const fn git_kind(kind: GutterChangeKind) -> MarkerKind {
    match kind {
        GutterChangeKind::Added => MarkerKind::Added,
        GutterChangeKind::Modified => MarkerKind::Modified,
        GutterChangeKind::Deleted => MarkerKind::Deleted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_merged_per_kind_and_ordered() {
        let layout = MinimapLayout::new(10, 100.0);
        let markers = build_markers(
            &layout,
            [
                (MarkerKind::SearchHit, 3, 3),
                (MarkerKind::Added, 0, 1),
                (MarkerKind::SearchHit, 4, 4),
                (MarkerKind::Added, 7, 7),
            ],
        );
        let kinds: Vec<_> = markers.iter().map(|marker| marker.kind).collect();
        assert_eq!(
            kinds,
            vec![MarkerKind::Added, MarkerKind::Added, MarkerKind::SearchHit]
        );
        let hits: Vec<_> = markers
            .iter()
            .filter(|marker| marker.kind == MarkerKind::SearchHit)
            .map(|marker| marker.span)
            .collect();
        assert_eq!(
            hits,
            vec![Span {
                top: 6.0,
                height: 4.0
            }]
        );
    }

    #[test]
    fn byte_ranges_map_to_inclusive_lines() {
        let text = Rope::from_str("one\ntwo\nthree\n");
        // `two\n` ends right before line 2 starts.
        assert_eq!(byte_range_lines(&text, &(4..8)), (1, 1));
        assert_eq!(byte_range_lines(&text, &(0..10)), (0, 2));
        assert_eq!(byte_range_lines(&text, &(8..8)), (2, 2));
        // Ranges past the end (stale marks after an edit) clamp to the last line.
        assert_eq!(byte_range_lines(&text, &(100..120)), (3, 3));
    }
}
