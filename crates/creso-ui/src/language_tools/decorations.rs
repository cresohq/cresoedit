//! Editor decorations from language tools: gutter icons, background highlights, underlines and
//! inline hints (`language.decorations`).
//!
//! Free when unused: an editor keeps [`EditorDecorations`] only while a tool that declares
//! `decorations = true` follows it and **Settings → Editor → Extension decorations** is on.
//! Highlights and underlines go into one editor decoration collection, which moves them with
//! edits and paints only the visible ones. Gutter icons and inline hints are asked for by the
//! editor for the visible rows during layout, from a shared [`DocumentDecorations`] that edits
//! move along; an unchanged version skips the redraw of the collection.

mod interaction;
mod providers;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use crate::workspace::CresoWorkspace;
use creso_core::Rope;
use creso_extension_api::language::DecorationSet;
use creso_extension_api::language::decorations::{GutterIcon, Tone, UnderlineStyle};
use creso_extensions::language_tools::{DecorationKind, DocumentDecorations, ItemData, StoredSet};
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::{
    EditorState, LineDecorationCollection, TextDecoration, TextDecorationCollection,
};
use creso_kit::{App, Entity, HighlightStyle, Hsla, UnderlineStyle as GpuiUnderline, px};

pub(crate) use self::interaction::{
    decoration_menu_entries, on_editor_mouse_down, on_editor_mouse_move, render_tooltip,
    toggle_decoration_set, toggle_setting,
};
use self::providers::{GutterIcons, Hints, Shared};

/// Opacity of a background highlight over its tone.
const BACKGROUND_OPACITY: f32 = 0.18;
/// Opacity of a dotted underline, which the editor draws as a faint straight line.
const DOTTED_OPACITY: f32 = 0.55;

/// The decorations of one editor for one language tool.
pub(crate) struct EditorDecorations {
    shared: Rc<RefCell<Shared>>,
    /// Package id of the extension, for hidden sets and commands.
    extension_id: String,
    highlights: TextDecorationCollection,
    gutter: LineDecorationCollection,
    /// The model version and theme colors the highlights were last drawn with.
    drawn: Option<(u64, [Hsla; 6])>,
    /// The gutter icon or hint under the pointer, for its tooltip.
    pub(super) hovered: Option<u64>,
}

impl EditorDecorations {
    /// Starts drawing decorations in `editor` for the extension `extension_id`.
    pub(super) fn new(
        extension_id: &str,
        editor: &Entity<EditorState>,
        text: Rope,
        cx: &mut App,
    ) -> Self {
        let shared = Rc::new(RefCell::new(Shared {
            model: DocumentDecorations::default(),
            text,
        }));
        let (highlights, gutter) = editor.update(cx, |editor, cx| {
            editor.set_inline_hint_provider(Some(Rc::new(Hints(Rc::clone(&shared)))), cx);
            (
                editor.create_decorations_collection(Vec::new(), cx),
                editor.create_line_decorations_collection(
                    Rc::new(GutterIcons(Rc::clone(&shared))),
                    cx,
                ),
            )
        });
        Self {
            shared,
            extension_id: extension_id.to_owned(),
            highlights,
            gutter,
            drawn: None,
            hovered: None,
        }
    }

    /// Package id of the extension.
    pub(crate) fn extension_id(&self) -> &str {
        &self.extension_id
    }

    /// Moves the items for one edit; `after` is the text after it.
    pub(super) fn edit(&self, range: &Range<usize>, new_len: usize, after: &Rope) {
        let mut shared = self.shared.borrow_mut();
        shared.model.edit(range, new_len);
        shared.text = after.clone();
    }

    /// The whole text was replaced: every item is gone until the next report.
    pub(super) fn replaced(&self, text: &Rope) {
        let mut shared = self.shared.borrow_mut();
        shared.model.clear();
        shared.text = text.clone();
    }

    /// Takes published sets for the current text, dropping the hidden ones. Returns whether
    /// anything changed.
    pub(super) fn accept(&self, sets: Vec<DecorationSet>, hidden: impl Fn(&str) -> bool) -> bool {
        let mut shared = self.shared.borrow_mut();
        let text = shared.text.clone();
        shared.model.accept(sets, &text, hidden)
    }

    /// Removes the set `id`, which the user turned off. Returns whether it was shown.
    pub(super) fn remove_set(&self, id: &str) -> bool {
        self.shared.borrow_mut().model.remove(id)
    }

    /// Ids and titles of the sets shown.
    pub(super) fn set_titles(&self) -> Vec<(String, String)> {
        self.shared
            .borrow()
            .model
            .sets()
            .iter()
            .map(|set| (set.id.clone(), set.title.clone()))
            .collect()
    }

    /// Draws what changed since the last call: highlights and underlines into the editor's
    /// collection, and a relayout for gutter icons and hints. Skips all work when the model's
    /// version is the one drawn.
    pub(super) fn redraw(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        let theme = cx.theme();
        let drawn = Some((self.shared.borrow().model.version(), palette(theme)));
        if self.drawn == drawn {
            return;
        }
        self.drawn = drawn;
        let highlights = highlight_specs(&self.shared.borrow().model);
        let decorations = highlights
            .into_iter()
            .map(|(range, spec)| {
                TextDecoration::new(range, highlight_style(spec, |tone| tone_color(tone, theme)))
            })
            .collect();
        self.highlights.set(decorations, cx);
        editor.update(cx, |_, cx| cx.notify());
    }

    /// Removes everything this drew from an editor that stays open.
    pub(super) fn clear(&self, editor: &Entity<EditorState>, cx: &mut App) {
        self.highlights.clear(cx);
        self.gutter.dispose(cx);
        editor.update(cx, |editor, cx| editor.set_inline_hint_provider(None, cx));
    }

    pub(super) fn shared(&self) -> std::cell::Ref<'_, Shared> {
        self.shared.borrow()
    }
}

/// How a highlight or underline is drawn, before theme colors are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HighlightSpec {
    /// A faint background.
    Background(Tone),
    /// An underline.
    Underline(Tone, UnderlineStyle),
}

/// Every highlight and underline of the model, in set order so later sets paint over earlier
/// ones.
pub(crate) fn highlight_specs(model: &DocumentDecorations) -> Vec<(Range<usize>, HighlightSpec)> {
    model
        .sets()
        .iter()
        .filter(|set| {
            matches!(
                set.kind,
                DecorationKind::Background | DecorationKind::Underline
            )
        })
        .flat_map(StoredSet::items)
        .filter_map(|item| match &item.data {
            ItemData::Background(tone) => {
                Some((item.range.clone(), HighlightSpec::Background(*tone)))
            }
            ItemData::Underline(tone, style) => {
                Some((item.range.clone(), HighlightSpec::Underline(*tone, *style)))
            }
            ItemData::Gutter(_) | ItemData::Hint(_) => None,
        })
        .collect()
}

fn highlight_style(spec: HighlightSpec, color: impl Fn(Tone) -> Hsla) -> HighlightStyle {
    match spec {
        HighlightSpec::Background(tone) => HighlightStyle {
            background_color: Some(color(tone).opacity(BACKGROUND_OPACITY)),
            ..HighlightStyle::default()
        },
        HighlightSpec::Underline(tone, style) => {
            let color = color(tone);
            HighlightStyle {
                underline: Some(GpuiUnderline {
                    color: Some(if style == UnderlineStyle::Dotted {
                        color.opacity(DOTTED_OPACITY)
                    } else {
                        color
                    }),
                    thickness: px(1.),
                    wavy: style == UnderlineStyle::Wavy,
                }),
                ..HighlightStyle::default()
            }
        }
    }
}

/// Color of a tone in the current theme.
pub(crate) fn tone_color(tone: Tone, theme: &creso_kit::component::Theme) -> Hsla {
    match tone {
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Error => theme.danger,
        Tone::Info => theme.info,
        Tone::Muted => theme.muted_foreground,
        Tone::Accent => theme.primary,
        // Tones of newer SDK versions.
        _ => theme.foreground,
    }
}

/// Every tone's color in `theme`, to notice a theme change.
fn palette(theme: &creso_kit::component::Theme) -> [Hsla; 6] {
    [
        Tone::Success,
        Tone::Warning,
        Tone::Error,
        Tone::Info,
        Tone::Muted,
        Tone::Accent,
    ]
    .map(|tone| tone_color(tone, theme))
}

/// Draws the highlights of every decorated editor again after the theme changed. Editors whose
/// colors stayed the same return at once; without decorations nothing happens.
pub(crate) fn theme_changed(ws: &mut CresoWorkspace, cx: &mut App) {
    for slot in ws.editors.values_mut() {
        if let Some(decorations) = slot
            .language
            .as_mut()
            .and_then(|tools| tools.decorations.as_mut())
        {
            decorations.redraw(&slot.state, cx);
        }
    }
}

/// Asset path of a gutter icon.
pub(crate) const fn icon_path(icon: GutterIcon) -> &'static str {
    match icon {
        GutterIcon::Check => "icons/check.svg",
        GutterIcon::Cross => "icons/circle-x.svg",
        GutterIcon::Warning => "icons/triangle-alert.svg",
        GutterIcon::Info => "icons/info.svg",
        GutterIcon::Star => "icons/star.svg",
        GutterIcon::Bookmark => "icons/bookmark.svg",
        GutterIcon::Flag => "icons/flag.svg",
        GutterIcon::Bug => "icons/bug.svg",
        GutterIcon::Lightbulb => "icons/lightbulb.svg",
        GutterIcon::Plus => "icons/plus.svg",
        GutterIcon::Minus => "icons/minus.svg",
        // The circle, and icons of newer SDK versions.
        _ => "icons/circle.svg",
    }
}

#[cfg(test)]
mod tests;
