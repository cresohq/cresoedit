//! `Snippets: Configure Snippets`: opens the user snippet file of the current
//! language, creating it with `{}` first.

use creso_core::snippets::{ensure_user_snippet_file, user_snippets_dir};
use creso_core::{Document, LanguageId};
use creso_kit::{Context, Window};

use crate::workspace::CresoWorkspace;

/// Opens `<app_support>/snippets/<language>.json` in a tab.
pub(crate) fn configure_snippets(
    workspace: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let language = workspace
        .active_focused_document()
        .map_or(LanguageId::PlainText, Document::language);
    let dir = user_snippets_dir();
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { ensure_user_snippet_file(&dir, language) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match result {
                Ok(path) => ws.open_paths_async(vec![path], window, cx),
                Err(err) => ws.set_error(tr!("app.configure.could_not_open_the_snippet_file", err)),
            }
            cx.notify();
        });
    })
    .detach();
}
