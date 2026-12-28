//! Lightweight editor breadcrumb bar (`src › Services › OrderService.php › createOrder`).

use crate::workspace::render_cx::RenderCx;
use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::RopeExt as _;
use creso_kit::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px, rems,
};
use creso_projects::active_symbols_at_line;

use crate::workspace::CresoWorkspace;

/// A single path segment displayed in the editor breadcrumb strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BreadcrumbPathSegment {
    /// Segment display name (folder or file basename).
    pub(crate) label: String,
    /// Full filesystem path represented by this segment.
    pub(crate) full_path: PathBuf,
    /// `true` for parent directories, `false` for the leaf file itself.
    pub(crate) is_dir: bool,
}

/// Splits `file_path` relative to `project_root` into ordered clickable breadcrumb segments.
pub(crate) fn path_breadcrumb_segments(
    file_path: &Path,
    project_root: Option<&Path>,
) -> Vec<BreadcrumbPathSegment> {
    let (base, rel) = project_root.map_or((None, file_path), |root| {
        file_path
            .strip_prefix(root)
            .map_or((None, file_path), |stripped| (Some(root), stripped))
    });

    let components: Vec<&std::ffi::OsStr> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s),
            _ => None,
        })
        .collect();

    if components.is_empty() {
        return Vec::new();
    }

    let mut acc = base.map_or_else(
        || {
            if file_path.is_absolute() {
                PathBuf::from("/")
            } else {
                PathBuf::new()
            }
        },
        Path::to_path_buf,
    );

    let last_idx = components.len().saturating_sub(1);
    let mut segments = Vec::with_capacity(components.len());
    for (idx, comp) in components.into_iter().enumerate() {
        acc.push(comp);
        segments.push(BreadcrumbPathSegment {
            label: comp.to_string_lossy().into_owned(),
            full_path: acc.clone(),
            is_dir: idx < last_idx,
        });
    }
    segments
}

impl CresoWorkspace {
    /// Renders the compact breadcrumb strip above an active text editor, when relevant.
    pub(crate) fn render_editor_breadcrumbs(
        &self,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Option<AnyElement> {
        let doc = self.tabs.document(doc_id)?;
        let slot = self.editors.get(&doc_id)?;

        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.as_path());
        let path_segments = doc
            .path()
            .map_or_default(|p| path_breadcrumb_segments(p, project_root));

        let cursor_line = {
            let editor = slot.state.read(cx);
            let offset = editor.cursor().min(editor.text().len());
            editor.text().offset_to_point(offset).row + 1
        };
        let symbol_chain = active_symbols_at_line(&slot.cached_symbols, cursor_line);

        if path_segments.is_empty() && symbol_chain.is_empty() {
            return None;
        }

        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let sep_color = theme.muted_foreground.opacity(0.5);
        let hover_bg = theme.secondary_hover;
        let accent = theme.primary;

        let mut bar = div()
            .id(("editor-breadcrumbs", doc_id.raw()))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .h(rems(1.45))
            .w_full()
            .flex_shrink_0()
            .px_2p5()
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border.opacity(0.6))
            .overflow_x_hidden()
            .text_xs();

        let mut need_sep = false;

        for (idx, seg) in path_segments.into_iter().enumerate() {
            if need_sep {
                bar = bar.child(div().text_color(sep_color).child("›"));
            }
            need_sep = true;

            let full_path = seg.full_path;
            let is_dir = seg.is_dir;
            let label = seg.label;
            let mut item = div()
                .id(("crumb-path", (doc_id.raw() << 16) ^ idx as u64))
                .px_1()
                .rounded_sm()
                .whitespace_nowrap()
                .text_color(if is_dir { muted } else { fg });

            if is_dir {
                item = item
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg).text_color(fg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.config.sidebar_visible = true;
                        this.reveal_folder_in_explorer(&full_path, cx);
                    }));
            }
            bar = bar.child(item.child(label));
        }

        for (idx, sym) in symbol_chain.into_iter().enumerate() {
            if need_sep {
                bar = bar.child(div().text_color(sep_color).child("›"));
            }
            need_sep = true;

            let name = sym.name.clone();
            let badge = sym.kind.badge();
            bar = bar.child(
                div()
                    .id(("crumb-sym", (doc_id.raw() << 16) ^ (idx as u64 + 1024)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .text_color(fg)
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_quick_open_with_prefix("@", window, cx);
                    }))
                    .child(div().text_color(accent).child(badge))
                    .child(name),
            );
        }

        // Keep layout compact and push trailing space to the right.
        bar = bar.child(div().flex_1().min_w(px(0.0)));
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::path_breadcrumb_segments;

    #[test]
    fn splits_relative_project_path_into_dir_and_file_segments() {
        let root = Path::new("/workspace/shop");
        let file = Path::new("/workspace/shop/src/Services/OrderService.php");
        let segments = path_breadcrumb_segments(file, Some(root));
        assert_eq!(segments.len(), 3);

        let labels: Vec<&str> = segments.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, vec!["src", "Services", "OrderService.php"]);

        let flags: Vec<bool> = segments.iter().map(|s| s.is_dir).collect();
        assert_eq!(flags, vec![true, true, false]);

        assert_eq!(
            segments.first().map(|s| &s.full_path),
            Some(&PathBuf::from("/workspace/shop/src"))
        );
        assert_eq!(
            segments.get(1).map(|s| &s.full_path),
            Some(&PathBuf::from("/workspace/shop/src/Services"))
        );
    }
}
