//! Minimap geometry: where each buffer line sits, the viewport rectangle, markers, and the
//! editor scroll offsets that clicks and drags ask for. All values are logical pixels relative
//! to the top of the minimap.

/// Tallest row a line gets; short files do not stretch to the full minimap height.
pub(crate) const MAX_ROW_HEIGHT: f32 = 2.0;
/// Width of one text column.
pub(crate) const COLUMN_WIDTH: f32 = 1.0;
/// The viewport rectangle never gets thinner than this, so it stays visible and grabbable.
const MIN_VIEWPORT_HEIGHT: f32 = 6.0;
/// Markers are at least this tall, so a single line stays visible in a long file.
const MIN_MARKER_HEIGHT: f32 = 2.0;

/// A vertical extent in the minimap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Span {
    pub(crate) top: f32,
    pub(crate) height: f32,
}

impl Span {
    pub(crate) fn bottom(self) -> f32 {
        self.top + self.height
    }

    pub(crate) fn contains(self, y: f32) -> bool {
        y >= self.top && y <= self.bottom()
    }
}

/// Rows of `line_count` lines scaled to fit `available_height`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MinimapLayout {
    pub(crate) line_count: usize,
    pub(crate) row_height: f32,
    pub(crate) content_height: f32,
}

impl MinimapLayout {
    pub(crate) fn new(line_count: usize, available_height: f32) -> Self {
        let line_count = line_count.max(1);
        let lines = to_f32(line_count);
        let available = if available_height.is_finite() {
            available_height.max(0.0)
        } else {
            0.0
        };
        let row_height = (available / lines).min(MAX_ROW_HEIGHT);
        Self {
            line_count,
            row_height,
            content_height: row_height * lines,
        }
    }

    /// Top of `line`.
    pub(crate) fn line_y(&self, line: usize) -> f32 {
        to_f32(line.min(self.line_count)) * self.row_height
    }

    /// The (fractional) line at `y`, clamped to the file.
    pub(crate) fn line_at(&self, y: f32) -> f64 {
        if self.row_height <= 0.0 || !y.is_finite() {
            return 0.0;
        }
        let max = to_f64(self.line_count) - 1.0;
        (f64::from(y) / f64::from(self.row_height)).clamp(0.0, max.max(0.0))
    }

    /// The viewport rectangle for the visible lines `first..last` (fractional buffer lines),
    /// clamped into the content and at least [`MIN_VIEWPORT_HEIGHT`] tall.
    pub(crate) fn viewport(&self, first: f64, last: f64) -> Span {
        let row = f64::from(self.row_height);
        let height = ((last - first).max(0.0) * row).max(f64::from(MIN_VIEWPORT_HEIGHT));
        let content = f64::from(self.content_height);
        let height = height.min(content.max(f64::from(MIN_VIEWPORT_HEIGHT)));
        let top = (first * row).clamp(0.0, (content - height).max(0.0));
        Span {
            top: narrow(top),
            height: narrow(height),
        }
    }

    /// The marker for lines `first..=last`.
    pub(crate) fn marker(&self, first: usize, last: usize) -> Span {
        let top = self.line_y(first);
        let bottom = self.line_y(last.max(first).saturating_add(1));
        Span {
            top,
            height: (bottom - top).max(MIN_MARKER_HEIGHT),
        }
    }
}

/// Merges overlapping or touching spans, so dense markers paint as few quads as possible.
pub(crate) fn merge_spans(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.top <= last.bottom() + 0.5 => {
                last.height = last.height.max(span.bottom() - last.top);
            }
            _ => merged.push(span),
        }
    }
    merged
}

/// Press position and exact editor offset, including wrapped display rows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    pub(crate) grab: f32,
    pub(crate) origin: Option<(f32, f64)>,
}

impl Drag {
    pub(crate) fn original_scroll(self, y: f32) -> Option<f64> {
        self.origin
            .filter(|(start, _)| (y - start).abs() < f32::EPSILON)
            .map(|(_, scroll)| scroll)
    }
}

/// Where in the viewport rectangle a press at `y` grabs it. A press outside the rectangle
/// grabs its middle, so the editor first centers on the pressed line and then follows the drag.
pub(crate) fn grab_offset(viewport: Span, y: f32, actual_top: f32) -> f32 {
    if viewport.contains(y) {
        y - actual_top
    } else {
        viewport.height / 2.0
    }
}

/// Editor scroll offset (`<= 0`) that puts display row `row` (fractional) at the top.
pub(crate) fn scroll_for_top_row(row: f64, line_height: f64) -> f64 {
    if !row.is_finite() || !line_height.is_finite() {
        return 0.0;
    }
    -(row.max(0.0) * line_height)
}

fn to_f32(value: usize) -> f32 {
    num_traits::ToPrimitive::to_f32(&value).unwrap_or(f32::MAX)
}

fn to_f64(value: usize) -> f64 {
    num_traits::ToPrimitive::to_f64(&value).unwrap_or(f64::MAX)
}

fn narrow(value: f64) -> f32 {
    num_traits::ToPrimitive::to_f32(&value).unwrap_or(0.0)
}

#[cfg(test)]
mod tests;
