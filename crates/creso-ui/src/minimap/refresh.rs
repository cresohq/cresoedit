//! Brings a minimap's picture up to date: waits for typing to pause, restyles the changed lines,
//! rasterizes off the UI thread, and swaps the GPU image.

#![expect(
    clippy::future_not_send,
    reason = "The refresh runs on the foreground executor and borrows GPUI's non-Send AsyncApp and the UI-thread minimap state"
)]

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use creso_core::{DocumentId, Rope};
use creso_kit::component::input::{EditorState, RopeExt as _};
use creso_kit::{App, AsyncApp, Hsla, RenderImage, Rgba, WeakEntity};

use super::lines::{self, LineRuns, LineSplice, Rgba8, StyleRun};
use super::raster::rasterize;
use super::{Minimap, Picture, StyleKey, Target, retire_image};
use crate::workspace::CresoWorkspace;

/// Wait for this long without edits before restyling, so typing never pays for the minimap.
const EDIT_DEBOUNCE: Duration = Duration::from_millis(300);
/// Wait before retrying a picture without syntax colors (the highlighter may still be parsing)
/// and before re-checking freshly edited lines.
const COLOR_RETRY_DELAY: Duration = Duration::from_secs(1);
/// Uncolored rebuilds before accepting that the file has no syntax colors.
const MAX_COLOR_RETRIES: u8 = 5;
/// Lines restyled per UI-thread step; the task yields between steps so frames keep flowing.
const CHUNK_LINES: usize = 400;

/// Where the refresh reads the editor and its revision from.
#[derive(Clone)]
pub(super) struct RefreshSource {
    pub(super) workspace: WeakEntity<CresoWorkspace>,
    pub(super) editor: WeakEntity<EditorState>,
    pub(super) doc_id: DocumentId,
}

impl RefreshSource {
    fn revision(&self, cx: &AsyncApp) -> Option<u64> {
        self.workspace
            .read_with(cx, |ws, _| {
                ws.editors.get(&self.doc_id).map(|slot| slot.revision)
            })
            .ok()
            .flatten()
    }
}

impl Minimap {
    /// Starts the refresh task unless one is running or nothing is stale.
    pub(super) fn ensure_fresh(&self, source: &RefreshSource, cx: &App) {
        {
            let mut state = self.0.borrow_mut();
            if state.busy || !state.stale() {
                return;
            }
            state.busy = true;
        }
        let minimap = self.clone();
        let source = source.clone();
        let task = cx.spawn(async move |cx: &mut AsyncApp| {
            minimap.refresh(&source, cx).await;
            minimap.0.borrow_mut().busy = false;
        });
        self.0.borrow_mut().task = Some(task);
    }

    async fn refresh(&self, source: &RefreshSource, cx: &AsyncApp) {
        loop {
            let delay = {
                let state = self.0.borrow();
                if state.retry_colors || state.recheck.is_some() {
                    COLOR_RETRY_DELAY
                } else {
                    EDIT_DEBOUNCE
                }
            };
            let Some(revision) = settle(source, delay, cx).await else {
                return;
            };
            let Some(target) = self.0.borrow().target else {
                return;
            };
            let lines_stale = self.0.borrow().lines_stale(&target);
            if lines_stale && !self.restyle(source, revision, &target, cx).await {
                if self.0.borrow().large {
                    return;
                }
                // The text changed while restyling; start over after the next pause.
                continue;
            }
            self.redraw(source, cx).await;
            if !self.0.borrow().stale() {
                return;
            }
        }
    }

    /// Restyles the lines that changed since the last picture (or a pending re-check). Returns
    /// `false` when the text changed meanwhile or the file is in large-file mode.
    async fn restyle(
        &self,
        source: &RefreshSource,
        revision: u64,
        target: &Target,
        cx: &AsyncApp,
    ) -> bool {
        let Ok(text) = source
            .editor
            .read_with(cx, |editor, _| editor.text().clone())
        else {
            return false;
        };
        let (previous, recheck) = {
            let state = self.0.borrow();
            let same_style = state.lines_style == Some(target.style) && !state.retry_colors;
            (
                same_style.then(|| (state.text.clone(), Arc::clone(&state.lines))),
                state.recheck.clone(),
            )
        };
        let new_text = text.clone();
        let old_text = previous.as_ref().and_then(|(text, _)| text.clone());
        let (large, changed) = cx
            .background_executor()
            .spawn(async move {
                let large = creso_core::rope_exceeds_syntax_highlight_limits(&new_text);
                let changed = old_text.map_or_else(
                    || Some(LineSplice::full(0, new_text.lines_len())),
                    |old| lines::changed_lines(&old, &new_text),
                );
                (large, changed)
            })
            .await;
        if large {
            self.enter_large_file_mode(revision);
            notify(source, cx);
            return false;
        }
        let full = previous.is_none();
        let old_lines = previous.map_or_else(Vec::new, |(_, lines)| lines.as_ref().clone());
        // Unchanged text with a pending re-check restyles the recently edited lines again, in
        // case the highlighter had not reparsed yet.
        let splice = changed.or_else(|| {
            recheck.map(|rows| LineSplice {
                start: rows.start,
                old_end: rows.end,
                new_end: rows.end,
            })
        });
        let mut lines = old_lines.clone();
        let (ready, restyled) = if let Some(splice) = splice {
            let Some(result) =
                restyle_lines(source, revision, &text, splice, &old_lines, target, cx).await
            else {
                return false;
            };
            let restyled = result.splice.start..result.splice.new_end;
            lines::splice_lines(&mut lines, result.splice, result.lines);
            (result.ready, Some(restyled))
        } else {
            (true, None)
        };
        let mut state = self.0.borrow_mut();
        let colored = ready && (!full || has_color(&lines, target.style.foreground));
        state.retry_colors = !colored && state.uncolored_retries < MAX_COLOR_RETRIES;
        if state.retry_colors {
            state.uncolored_retries += 1;
        }
        // Edited lines get one more look once the highlighter had time to reparse.
        state.recheck = if full || changed.is_none() {
            None
        } else {
            restyled
        };
        state.lines = Arc::new(lines);
        state.text = Some(text);
        state.lines_revision = Some(revision);
        state.lines_style = Some(target.style);
        state.lines_generation = state.lines_generation.wrapping_add(1);
        true
    }

    fn enter_large_file_mode(&self, revision: u64) {
        let mut state = self.0.borrow_mut();
        state.large = true;
        state.large_revision = Some(revision);
        if let Some(picture) = state.picture.take() {
            retire_image(picture.image);
        }
    }

    /// While hidden in large-file mode, checks again off the UI thread after edits, so the
    /// minimap comes back once the file is small enough.
    pub(super) fn recheck_large_file(&self, source: &RefreshSource, revision: u64, cx: &App) {
        {
            let mut state = self.0.borrow_mut();
            if state.busy || !state.large || state.large_revision == Some(revision) {
                return;
            }
            state.busy = true;
        }
        let minimap = self.clone();
        let source = source.clone();
        let task = cx.spawn(async move |cx: &mut AsyncApp| {
            if let Some(revision) = settle(&source, EDIT_DEBOUNCE, cx).await
                && let Ok(text) = source
                    .editor
                    .read_with(cx, |editor, _| editor.text().clone())
            {
                let large = cx
                    .background_executor()
                    .spawn(async move { creso_core::rope_exceeds_syntax_highlight_limits(&text) })
                    .await;
                let mut state = minimap.0.borrow_mut();
                state.large = large;
                state.large_revision = Some(revision);
                drop(state);
                if !large {
                    notify(&source, cx);
                }
            }
            minimap.0.borrow_mut().busy = false;
        });
        self.0.borrow_mut().task = Some(task);
    }

    /// Rasterizes the current lines at the current size and swaps the picture.
    async fn redraw(&self, source: &RefreshSource, cx: &AsyncApp) {
        let (lines, generation, spec) = {
            let state = self.0.borrow();
            let Some(target) = state.target else {
                return;
            };
            if !state.picture_stale(&target) {
                return;
            }
            (
                Arc::clone(&state.lines),
                state.lines_generation,
                target.raster_spec(),
            )
        };
        let image = cx
            .background_executor()
            .spawn(async move {
                let pixels = rasterize(&lines, &spec);
                image::RgbaImage::from_raw(spec.width, spec.height, pixels)
                    .map(|buffer| Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
            })
            .await;
        let Some(image) = image else {
            return;
        };
        let mut state = self.0.borrow_mut();
        if let Some(old) = state.picture.replace(Picture {
            image,
            spec,
            lines_generation: generation,
        }) {
            retire_image(old.image);
        }
        drop(state);
        notify(source, cx);
    }
}

/// Waits until the editor revision stops changing for `delay`; `None` once the editor is gone.
async fn settle(source: &RefreshSource, delay: Duration, cx: &AsyncApp) -> Option<u64> {
    let mut revision = source.revision(cx)?;
    loop {
        cx.background_executor().timer(delay).await;
        let now = source.revision(cx)?;
        if now == revision {
            return Some(revision);
        }
        revision = now;
    }
}

/// Restyled lines and the (possibly extended) range they replace.
struct Restyled {
    splice: LineSplice,
    lines: Vec<LineRuns>,
    /// `false` when the highlighter was not ready and the lines are uncolored.
    ready: bool,
}

/// Styles lines `splice.start..splice.new_end` in UI-thread steps of [`CHUNK_LINES`], then keeps
/// going until the colors match `old_lines` again ([`lines::settled_len`]).
async fn restyle_lines(
    source: &RefreshSource,
    revision: u64,
    text: &Rope,
    mut splice: LineSplice,
    old_lines: &[LineRuns],
    target: &Target,
    cx: &AsyncApp,
) -> Option<Restyled> {
    let total = text.lines_len();
    let mut lines = Vec::with_capacity(splice.new_end.saturating_sub(splice.start));
    let mut ready = true;
    let mut start = splice.start;
    // Past the edited range, compare with the old lines until the colors settle.
    let extend = !old_lines.is_empty();
    loop {
        let editing = start < splice.new_end;
        if !editing && (!extend || start >= total) {
            break;
        }
        let end = if editing {
            (start + CHUNK_LINES).min(splice.new_end)
        } else {
            (start + CHUNK_LINES).min(total)
        };
        if source.revision(cx)? != revision {
            return None;
        }
        let chunk = source
            .editor
            .read_with(cx, |editor, _| {
                style_chunk(editor, text, start..end, target.style)
            })
            .ok()??;
        ready &= chunk.ready;
        if editing {
            lines.extend(chunk.lines);
        } else {
            let old_start = splice.old_end;
            let old = old_lines.get(old_start..).unwrap_or_default();
            let settled = lines::settled_len(old, &chunk.lines, end >= total);
            let take = settled.unwrap_or(chunk.lines.len());
            lines.extend(chunk.lines.into_iter().take(take));
            splice.old_end = (splice.old_end + take).min(old_lines.len());
            splice.new_end += take;
            if settled.is_some() {
                break;
            }
        }
        start = end;
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
    }
    Some(Restyled {
        splice,
        lines,
        ready,
    })
}

/// Styled lines of one chunk.
struct StyledChunk {
    lines: Vec<LineRuns>,
    ready: bool,
}

/// Runs of lines `rows` of `text`, colored by the editor's highlighter. `None` when the editor
/// text is not `text` any more.
fn style_chunk(
    editor: &EditorState,
    text: &Rope,
    rows: Range<usize>,
    style: StyleKey,
) -> Option<StyledChunk> {
    if editor.text().len() != text.len() {
        return None;
    }
    let start = text.line_start_offset(rows.start);
    let end = if rows.end >= text.lines_len() {
        text.len()
    } else {
        text.line_start_offset(rows.end)
    };
    let styles = editor.syntax_styles(&(start..end));
    let ready = styles.is_some();
    let styles: Vec<StyleRun> = styles
        .unwrap_or_default()
        .into_iter()
        .map(|(range, style)| (range, style.color.map(rgba8)))
        .collect();
    let chunk = text.slice(start..end).to_string();
    Some(StyledChunk {
        lines: lines::chunk_runs(
            &chunk,
            start,
            rows.len(),
            &styles,
            style.foreground,
            style.tab_size,
        ),
        ready,
    })
}

fn has_color(lines: &[LineRuns], foreground: Rgba8) -> bool {
    lines
        .iter()
        .any(|line| line.iter().any(|run| run.color != foreground))
}

/// Repaints the pane showing the editor, without touching the workspace.
fn notify(source: &RefreshSource, cx: &AsyncApp) {
    if let Some(editor) = source.editor.upgrade() {
        cx.update(|cx| cx.notify(editor.entity_id()));
    }
}

/// `color` as straight 8-bit RGBA.
pub(super) fn rgba8(color: Hsla) -> Rgba8 {
    let rgba = Rgba::from(color);
    let channel = |value: f32| {
        num_traits::ToPrimitive::to_u8(&(value.clamp(0.0, 1.0) * 255.0).round()).unwrap_or(0)
    };
    [
        channel(rgba.r),
        channel(rgba.g),
        channel(rgba.b),
        channel(rgba.a),
    ]
}
