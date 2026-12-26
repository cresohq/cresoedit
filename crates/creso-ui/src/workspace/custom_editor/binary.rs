//! Routing binary files and attaching viewers.

use std::path::{Path, PathBuf};

use creso_core::{CoreError, DecodeError, DocumentId};
use gpui_kit::{Context, Window};

use super::workspace::{Load, default_for, load_tab};
use crate::workspace::{CresoWorkspace, StatusLevel, StatusNotice};

/// The extension the binary file hint links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HintExtension {
    /// The PDF Viewer, for `.pdf` files.
    PdfViewer,
    /// The Hex Editor, for every other file.
    HexEditor,
}

impl HintExtension {
    /// The extension that opens `path` when none is installed that takes it.
    pub(crate) fn for_path(path: &Path) -> Self {
        if creso_core::FileKind::from_path(path) == creso_core::FileKind::Pdf {
            Self::PdfViewer
        } else {
            Self::HexEditor
        }
    }

    /// Search text that finds the extension in the Extensions sidebar.
    pub(crate) fn filter(self) -> &'static str {
        match self {
            Self::PdfViewer => tr!("extensions.binary.pdf_viewer"),
            Self::HexEditor => tr!("extensions.binary.hex_editor"),
        }
    }

    /// Label of the hint's link.
    pub(crate) fn link_label(self) -> &'static str {
        match self {
            Self::PdfViewer => tr!("extensions.binary.show_pdf_viewer"),
            Self::HexEditor => tr!("extensions.binary.show_hex_editor"),
        }
    }
}

/// Creates the view of a video, sound, or custom editor tab. `false` for every other kind of tab.
pub(crate) fn attach_viewer_tab(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    focus: bool,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> bool {
    let Some(doc) = ws.tabs.document(doc_id) else {
        return false;
    };
    if doc.is_media() {
        ws.attach_video_view(doc_id, focus, window, cx);
        true
    } else if doc.is_custom() {
        super::workspace::attach_view(ws, doc_id, focus, window, cx)
    } else {
        false
    }
}

/// Open a binary file in an extension editor (the default
/// editor for its type, else one that takes any binary file), or the status bar points to the
/// extension that would open it ([`HintExtension`]). PDFs always come here: they never open as
/// text. `false` for every other failure.
pub(crate) fn open_binary_file(
    ws: &mut CresoWorkspace,
    path: &Path,
    error: &CoreError,
    load: Load,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) -> bool {
    if !matches!(error, CoreError::Decode(DecodeError::Binary)) || creso_ssh::is_remote(path) {
        return false;
    }
    if crate::workspace::extensions::custom_editors::inventory_pending(ws) {
        // Restored before the extensions loaded: which editor opens it is decided once they have.
        ws.extensions
            .custom_editors
            .awaiting_inventory
            .push((path.to_path_buf(), load));
        return true;
    }
    route_binary(ws, path.to_path_buf(), load, window, cx);
    true
}

/// Opens the binary files that waited for the extension inventory. Runs after every inventory
/// load; does nothing when none waits.
pub(crate) fn open_awaiting_inventory(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if crate::workspace::extensions::custom_editors::inventory_pending(ws) {
        return;
    }
    for (path, load) in std::mem::take(&mut ws.extensions.custom_editors.awaiting_inventory) {
        route_binary(ws, path, load, window, cx);
    }
    for (path, load) in std::mem::take(&mut ws.extensions.custom_editors.awaiting_editor) {
        if let Some(choice) = default_for(ws, &path) {
            load_tab(path, choice, load, window, cx);
        } else if waits_for_update(ws, &path) {
            ws.extensions
                .custom_editors
                .awaiting_editor
                .push((path, load));
        }
    }
}

/// Whether `path` would open in an installed extension once that is updated (PDF Viewer 1.x
/// after its kind was retired): the tab then waits instead of leaving the session.
fn waits_for_update(ws: &CresoWorkspace, path: &Path) -> bool {
    HintExtension::for_path(path) == HintExtension::PdfViewer
        && crate::workspace::extensions::custom_editors::needs_update(
            ws,
            creso_extensions::addons::PDF_VIEWER,
        )
}

/// Opens `path` in the default editor for its type, else one that takes any binary file, else
/// shows the hint. A PDF never falls back to a binary viewer: its hint leads to the PDF Viewer.
fn route_binary(
    ws: &mut CresoWorkspace,
    path: PathBuf,
    load: Load,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let fallback = HintExtension::for_path(&path) == HintExtension::HexEditor;
    let choice = default_for(ws, &path).or_else(|| {
        fallback
            .then(|| ws.extensions.custom_editors.binary_fallback())
            .flatten()
    });
    if let Some(choice) = choice {
        load_tab(path, choice, load, window, cx);
    } else {
        show_binary_hint(ws, &path);
        let waiting = &ws.extensions.custom_editors.awaiting_editor;
        if waits_for_update(ws, &path) && !waiting.iter().any(|(parked, _)| *parked == path) {
            ws.extensions
                .custom_editors
                .awaiting_editor
                .push((path, load));
        }
    }
}

/// A file that looks binary could not open as text and no extension's editor takes it: says so
/// in the status bar with a link to the extension that would open it. Nothing is installed.
fn show_binary_hint(ws: &mut CresoWorkspace, path: &Path) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let extension = HintExtension::for_path(path);
    let message = match extension {
        HintExtension::PdfViewer => {
            tr!("extensions.binary.needs_an_extension_that_opens_pdfs", name)
        }
        HintExtension::HexEditor => tr!("extensions.binary.looks_binary_and_cannot_open_as", name),
    };
    ws.status.notice_held_until = None;
    ws.status.notice = Some(StatusNotice {
        level: StatusLevel::BinaryHint(extension),
        message,
    });
}

/// Hides the status bar notice (the binary file hint's Dismiss).
pub(crate) fn dismiss_notice(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.status.notice_held_until = None;
    if ws.status.notice.take().is_some() {
        cx.notify();
    }
}

/// Opens the Extensions sidebar at the extension the binary file hint names.
pub(crate) fn show_extension(
    ws: &mut CresoWorkspace,
    extension: HintExtension,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.status.notice_held_until = None;
    ws.status.notice = None;
    ws.open_filtered_extensions(extension.filter(), window, cx);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::HintExtension;

    #[test]
    fn pdfs_point_to_the_pdf_viewer_and_other_files_to_the_hex_editor() {
        for pdf in ["paper.pdf", "/docs/SCAN.PDF"] {
            let extension = HintExtension::for_path(Path::new(pdf));
            assert_eq!(extension, HintExtension::PdfViewer);
            assert_eq!(extension.filter(), "pdf viewer");
        }
        for other in ["image.bin", "archive.pdf.zip", "pdf", "notes.txt"] {
            let extension = HintExtension::for_path(Path::new(other));
            assert_eq!(extension, HintExtension::HexEditor, "{other}");
            assert_eq!(extension.filter(), "hex editor");
        }
        assert_eq!(HintExtension::PdfViewer.link_label(), "Show PDF Viewer");
    }
}
