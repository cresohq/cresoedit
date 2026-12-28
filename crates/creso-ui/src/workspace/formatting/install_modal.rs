//! Opens the missing-formatter modal ([`crate::formatter_install`]) and acts on its answer.

use std::path::Path;

use creso_core::DocumentId;
use creso_kit::{AppContext as _, Context, Focusable as _, Window};

use super::FormatTrigger;
use crate::formatter_install::{FormatterInstall, FormatterInstallEvent, InstallRequest};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Asks to install `tool`, missing while formatting `doc_id` (a `language` file). Never replaces
/// another open modal. `offer_dismiss` adds "Don't show again".
pub(super) fn open_formatter_install(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    trigger: FormatTrigger,
    (tool, offer_dismiss): (&'static str, bool),
    language: &'static str,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if ws.modal.active.is_some() {
        return;
    }
    let directory = ws
        .tabs
        .document(doc_id)
        .and_then(|doc| doc.path())
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            ws.explorer
                .tree
                .as_ref()
                .map(|index| index.root_path.clone())
        });
    let request = InstallRequest {
        tool,
        language,
        offer_dismiss,
        directory,
    };
    let prompt = cx.new(|cx| FormatterInstall::new(request, cx));
    let subscription = cx.subscribe_in(
        &prompt,
        window,
        move |ws, _, event: &FormatterInstallEvent, window, cx| match event {
            FormatterInstallEvent::Cancel => ws.dismiss_modal(window, cx),
            FormatterInstallEvent::InstallCancelled => {
                ws.dismiss_modal(window, cx);
                ws.set_info(tr!("workspace.install_modal.cancelled_the_install", tool));
            }
            FormatterInstallEvent::Installed => {
                ws.dismiss_modal(window, cx);
                ws.set_info(tr!("workspace.install_modal.installed", tool));
                // A save already went through unformatted: format and save again.
                let retry = match trigger {
                    FormatTrigger::Manual => FormatTrigger::Manual,
                    FormatTrigger::Save { .. } => FormatTrigger::Save { close_after: false },
                };
                ws.start_format(doc_id, retry, window, cx);
            }
        },
    );
    let focus = prompt.read(cx).focus_handle(cx);
    ws.present_modal(
        ActiveModal::FormatterInstall {
            prompt,
            _subscription: subscription,
        },
        Some(focus),
        window,
        cx,
    );
}

/// Escape or a click outside during an install: stops the install first (the modal closes once
/// the installer exited). `false` when no install runs and the modal may close now.
pub(crate) fn cancel_formatter_install(ws: &CresoWorkspace, cx: &mut WorkspaceCx<'_>) -> bool {
    let Some(ActiveModal::FormatterInstall { prompt, .. }) = &ws.modal.active else {
        return false;
    };
    if !prompt.read(cx).is_installing() {
        return false;
    }
    prompt.update(cx, FormatterInstall::cancel);
    true
}

/// Stores "Don't show again" of the missing-formatter modal that is closing now (dismissed or
/// replaced by another modal).
pub(crate) fn remember_formatter_install_choice(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let Some(ActiveModal::FormatterInstall { prompt, .. }) = &ws.modal.active else {
        return;
    };
    let prompt = prompt.read(cx);
    let (tool, dont_show_again) = (prompt.tool(), prompt.dont_show_again());
    if dont_show_again && ws.config.dismiss_formatter_prompt(tool) {
        ws.persist_config_async(cx);
    }
}

/// Settings → Editor: asks again about every missing formatter on save.
pub(crate) fn reset_formatter_prompts(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    if ws.config.reset_formatter_prompts() {
        ws.persist_config_async(cx);
        ws.set_info(tr!(
            "workspace.install_modal.format_on_save_asks_again_about"
        ));
    }
    cx.notify();
}
