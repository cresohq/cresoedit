//! Find References (⇧F12): asks the tool that follows the focused file and lists the answer
//! grouped by file, with line previews read off the UI thread.

use std::collections::HashMap;
use std::path::Path;

use creso_extensions::language_tools::{Navigation, group_by_file};
use creso_kit::component::input::Rope;
use creso_kit::{AppContext as _, Context, Window};

use super::references::{ReferenceGroup, build_group};
use super::references_view::{ReferencesEvent, ReferencesView};
use super::text::{self, FileText};
use super::{FindReferences, NavigationModal, focused_cursor, send_locate, track};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

/// [`FindReferences`] handler.
pub(crate) fn on_find_references(
    ws: &mut CresoWorkspace,
    _: &FindReferences,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let sent = focused_cursor(ws, cx)
        .and_then(|(doc_id, offset)| send_locate(ws, doc_id, Navigation::References, offset, cx));
    let Some(sent) = sent else {
        ws.set_info(tr!(
            "language_tools.find_references.no_extension_offers_references_for"
        ));
        cx.notify();
        return;
    };
    let extension = sent.extension;
    ws.set_info(tr!(
        "language_tools.find_references.finding_references",
        extension
    ));
    cx.notify();
    let reply = sent.reply;
    let task = cx.spawn_in(window, async move |this, cx| {
        let answer = reply.recv().await.unwrap_or_else(|_| {
            Err(String::from(tr!(
                "language_tools.shared.the_extension_stopped"
            )))
        });
        let locations = match answer {
            Ok(Some(locations)) if !locations.items.is_empty() => locations,
            Ok(_) => {
                let _ = this.update(cx, |ws, cx| {
                    ws.set_info(tr!("language_tools.find_references.no_references_found"));
                    cx.notify();
                });
                return;
            }
            Err(error) => {
                let _ = this.update(cx, |ws, cx| {
                    ws.set_error(tr!(
                        "language_tools.find_references.find_references",
                        extension,
                        error
                    ));
                    cx.notify();
                });
                return;
            }
        };
        let grouped = group_by_file(locations.items);
        let Ok((open, root)) = this.update(cx, |ws, cx| {
            (
                super::open_texts(ws, grouped.iter().map(|(path, _)| path.as_str()), cx),
                super::project_root(ws),
            )
        }) else {
            return;
        };
        let groups = cx
            .background_executor()
            .spawn(async move { build_groups(&grouped, &open, root.as_deref()) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.set_info(super::references::summary(&groups));
            open_list(ws, groups, window, cx);
        });
    });
    track(ws, task);
}

/// The groups of an answer, reading files that are not open. Blocks.
fn build_groups(
    grouped: &[(String, Vec<std::ops::Range<usize>>)],
    open: &HashMap<String, Rope>,
    root: Option<&Path>,
) -> Vec<ReferenceGroup> {
    grouped
        .iter()
        .map(|(path, ranges)| {
            let file = open.get(path).map_or_else(
                || text::read_file(Path::new(path), text::MAX_READ_BYTES),
                |rope| FileText::Text(rope.to_string()),
            );
            build_group(path, ranges, &file, root)
        })
        .collect()
}

/// Shows the references list.
fn open_list(
    ws: &mut CresoWorkspace,
    groups: Vec<ReferenceGroup>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let view = cx.new(|cx| ReferencesView::new(groups, cx));
    let subscription = cx.subscribe_in(
        &view,
        window,
        |ws, _, event: &ReferencesEvent, window, cx| match event {
            ReferencesEvent::Open(row) => {
                ws.dismiss_modal(window, cx);
                ws.open_file_at_location_selecting(
                    row.path.clone(),
                    row.line,
                    row.column,
                    row.length,
                    window,
                    cx,
                );
            }
        },
    );
    let focus = view.read(cx).focus_handle.clone();
    ws.present_modal(
        ActiveModal::Navigation(NavigationModal::References {
            view,
            _subscription: subscription,
        }),
        Some(focus),
        window,
        cx,
    );
}
