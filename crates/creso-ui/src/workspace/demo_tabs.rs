//! Demo tabs for a first look at the editor (File → Open Demo Tabs).

use creso_core::{Document, LanguageId};
use gpui_kit::{Context, Window};

use super::CresoWorkspace;
use crate::actions::shortcut_text;

impl CresoWorkspace {
    pub(crate) fn open_demo_tabs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let demos = [
            ("demo.rs", LanguageId::Rust),
            ("workspace.ts", LanguageId::TypeScript),
            ("ProjectRepository.php", LanguageId::Php),
        ];

        for (name, language) in demos {
            let doc_id = self
                .tabs
                .open_scratch(name, language, language.sample_snippet());
            self.attach_editor_for_document(doc_id, true, window, cx);
            self.layout.open_in_focused(doc_id);
        }

        if let Some(first_id) = self.tabs.documents().first().map(Document::id) {
            self.tabs.select_by_id(first_id);
            let focused = self.layout.focused_pane();
            if let Some(pane) = self.layout.pane_mut(focused) {
                pane.select_doc(first_id);
            }
        }
        self.modal.pending_close = None;
        self.git.active_diff = None;
        self.focus_active_editor(window, cx);
        self.set_info(shortcut_text(
            "Opened demo tabs (Rust · TypeScript · PHP) — press {quick_open} to find a file",
        ));
        self.update_window_title(window, cx);
        cx.notify();
    }
}
