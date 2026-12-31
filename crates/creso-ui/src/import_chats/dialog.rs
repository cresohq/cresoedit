//! In-app dialog opened from the Projects sidebar to pick and import external chats.

use std::collections::BTreeSet;
use std::path::PathBuf;

use creso_agents::ExternalTool;
use creso_chats_client::protocol::{
    Answer, Command, ExternalChatCandidate, ExternalChatKey, ExternalChatScan, ImportCommand,
};
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::checkbox::Checkbox;
use creso_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use creso_kit::{
    Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, ParentElement as _,
    ScrollHandle, StatefulInteractiveElement, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use creso_projects::ProjectEntry;
use creso_ui_agents::chats;
use creso_ui_shared::clock_format::day_and_time_label;
use jiff::ZonedDateTime;

use crate::home_path::compact_home_path;
use crate::modals::{ActiveModal, modal_card};
use crate::workspace::CresoWorkspace;

/// State of the Projects sidebar "Import chats" dialog.
pub(crate) struct ImportChatsModal {
    project: PathBuf,
    project_name: String,
    scanning: bool,
    importing: bool,
    scan: ExternalChatScan,
    selected: BTreeSet<(ExternalTool, String)>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    error: Option<String>,
}

impl ImportChatsModal {
    /// Whether an import is currently running, keeping the modal open until finished.
    pub(crate) const fn is_importing(&self) -> bool {
        self.importing
    }

    fn toggle_chat(&mut self, tool: ExternalTool, external_id: String) {
        let key = (tool, external_id);
        if !self.selected.remove(&key) {
            self.selected.insert(key);
        }
    }

    fn toggle_tool(&mut self, tool: ExternalTool) {
        let tool_keys: Vec<(ExternalTool, String)> = self
            .scan
            .chats
            .iter()
            .filter(|c| c.tool == tool)
            .map(|c| (c.tool, c.external_id.clone()))
            .collect();
        let all_selected = tool_keys.iter().all(|key| self.selected.contains(key));
        if all_selected {
            for key in tool_keys {
                self.selected.remove(&key);
            }
        } else {
            for key in tool_keys {
                self.selected.insert(key);
            }
        }
    }
}

/// Opens the Import Chats dialog for `entry` (works for both open and closed local projects).
pub(crate) fn open_import_chats_dialog(
    ws: &mut CresoWorkspace,
    entry: &ProjectEntry,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let project = entry.root_path.clone();
    let project_name = entry.name.clone();
    let focus_handle = cx.focus_handle();
    ws.present_modal(
        ActiveModal::ImportChats(Box::new(ImportChatsModal {
            project: project.clone(),
            project_name,
            scanning: true,
            importing: false,
            scan: ExternalChatScan::default(),
            selected: BTreeSet::new(),
            scroll: ScrollHandle::new(),
            focus_handle: focus_handle.clone(),
            error: None,
        })),
        Some(focus_handle),
        window,
        cx,
    );

    cx.spawn_in(window, async move |this, cx| {
        let Ok(rx) = cx.update(|_, cx| {
            chats::answer(
                Command::Import(ImportCommand::ScanChats {
                    project: project.clone(),
                }),
                cx,
            )
        }) else {
            return;
        };
        let result = rx.recv().await;
        let _ = this.update(cx, |ws, cx| {
            let Some(ActiveModal::ImportChats(modal)) = &mut ws.modal.active else {
                return;
            };
            if modal.project != project {
                return;
            }
            modal.scanning = false;
            match result {
                Ok(Ok(Answer::ExternalChats(scan))) => {
                    modal.selected = scan
                        .chats
                        .iter()
                        .map(|c| (c.tool, c.external_id.clone()))
                        .collect();
                    modal.scan = scan;
                }
                Ok(Err(err)) => {
                    modal.error = Some(err.text());
                }
                _ => {
                    modal.error = Some(String::from(tr!("app.import_chats.could_not_search")));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn submit_import_chats(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let (project, selection) = {
        let Some(ActiveModal::ImportChats(modal)) = &mut ws.modal.active else {
            return;
        };
        if modal.scanning || modal.importing || modal.selected.is_empty() {
            return;
        }
        modal.importing = true;
        modal.error = None;
        let selection: Vec<ExternalChatKey> = modal
            .selected
            .iter()
            .map(|(tool, external_id)| ExternalChatKey {
                tool: *tool,
                external_id: external_id.clone(),
            })
            .collect();
        (modal.project.clone(), selection)
    };
    cx.notify();

    cx.spawn_in(window, async move |this, cx| {
        let Ok(rx) = cx.update(|_, cx| {
            chats::answer(
                Command::Import(ImportCommand::ImportChats {
                    project: project.clone(),
                    selection: Some(selection),
                }),
                cx,
            )
        }) else {
            return;
        };
        let result = rx.recv().await;
        let _ = this.update_in(cx, |ws, window, cx| {
            match result {
                Ok(Ok(Answer::ImportedChats(report))) => {
                    if let Some(ActiveModal::ImportChats(modal)) = &mut ws.modal.active
                        && modal.project == project
                    {
                        modal.importing = false;
                        ws.dismiss_modal(window, cx);
                    }
                    if !report.imported.is_empty() {
                        super::record_import_report(ws, report, super::ImportRun::new().1, cx);
                    }
                }
                Ok(Err(err)) => {
                    if let Some(ActiveModal::ImportChats(modal)) = &mut ws.modal.active
                        && modal.project == project
                    {
                        modal.importing = false;
                        modal.error = Some(err.text());
                    }
                }
                _ => {
                    if let Some(ActiveModal::ImportChats(modal)) = &mut ws.modal.active
                        && modal.project == project
                    {
                        modal.importing = false;
                        modal.error = Some(String::from(tr!("app.import_chats.could_not_import")));
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Renders the Import Chats modal card.
pub(crate) fn render_import_chats_card(
    modal: &ImportChatsModal,
    ws: &CresoWorkspace,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let selected_count = modal.selected.len();
    let path_label = compact_home_path(&modal.project);

    let body = if modal.scanning {
        div()
            .py_6()
            .text_sm()
            .text_color(muted)
            .child(tr!("app.import_chats.searching"))
            .into_any_element()
    } else if modal.scan.chats.is_empty() {
        div()
            .py_4()
            .text_sm()
            .text_color(muted)
            .child(tr!("app.import_chats.none_found"))
            .into_any_element()
    } else {
        render_grouped_chats(
            modal,
            crate::clock_format::is_12_hour(ws.config.clock_format),
            cx,
        )
        .into_any_element()
    };

    let unreadable_note = (!modal.scanning && modal.scan.unreadable > 0).then(|| {
        div()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.secondary.opacity(0.5))
            .text_xs()
            .text_color(muted)
            .child(tr_n!(
                "app.import_chats.unreadable_note",
                modal.scan.unreadable
            ))
    });

    let footer = div()
        .flex()
        .flex_row()
        .justify_end()
        .gap_2()
        .pt_2()
        .border_t_1()
        .border_color(theme.border)
        .child(
            Button::new("cancel-import-chats")
                .small()
                .ghost()
                .label(if modal.scan.chats.is_empty() && !modal.scanning {
                    tr!("common.close")
                } else {
                    tr!("common.cancel")
                })
                .disabled(modal.importing)
                .on_click(cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx))),
        )
        .when(!modal.scanning && !modal.scan.chats.is_empty(), |row| {
            row.child(
                Button::new("submit-import-chats")
                    .small()
                    .primary()
                    .label(tr_n!("app.import_chats.import_button", selected_count))
                    .loading(modal.importing)
                    .disabled(modal.importing || selected_count == 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        submit_import_chats(this, window, cx);
                    })),
            )
        });

    modal_card(
        "import-chats-card",
        544.0,
        tr!("app.import_chats.title"),
        Some(modal.project_name.clone()),
        Some(&modal.focus_handle),
        cx,
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .truncate()
                    .child(path_label),
            )
            .child(body)
            .children(unreadable_note)
            .when_some(modal.error.clone(), |card, error| {
                card.child(div().text_xs().text_color(theme.danger).child(error))
            })
            .child(footer),
    )
}

fn render_grouped_chats(
    modal: &ImportChatsModal,
    twelve_hour: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let now = ZonedDateTime::now();
    let mut list = div()
        .id("import-chats-list")
        .track_scroll(&modal.scroll)
        .overflow_y_scroll()
        .max_h(rems(20.0))
        .flex()
        .flex_col()
        .gap_2p5();

    let mut row_idx = 0usize;
    for &tool in ExternalTool::ALL {
        let group: Vec<&ExternalChatCandidate> =
            modal.scan.chats.iter().filter(|c| c.tool == tool).collect();
        if group.is_empty() {
            continue;
        }
        list = list.child(render_tool_section(
            modal,
            tool,
            &group,
            &mut row_idx,
            &now,
            twelve_hour,
            cx,
        ));
    }

    list
}

fn render_tool_section(
    modal: &ImportChatsModal,
    tool: ExternalTool,
    group: &[&ExternalChatCandidate],
    row_idx: &mut usize,
    now: &ZonedDateTime,
    twelve_hour: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let disabled = modal.importing;
    let selected_in_tool = group
        .iter()
        .filter(|c| modal.selected.contains(&(c.tool, c.external_id.clone())))
        .count();
    let all_selected = selected_in_tool == group.len();

    let mut section = div().flex().flex_col().gap_1().child(
        div()
            .id(("import-tool-header", tool as usize))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .bg(theme.secondary.opacity(0.45))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ActiveModal::ImportChats(modal)) = &mut this.modal.active
                    && !modal.importing
                {
                    modal.toggle_tool(tool);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Checkbox::new(("import-tool-cb", tool as usize))
                            .checked(all_selected)
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(ActiveModal::ImportChats(modal)) =
                                    &mut this.modal.active
                                    && !modal.importing
                                {
                                    modal.toggle_tool(tool);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(tool.display_name()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("{selected_in_tool}/{}", group.len())),
            ),
    );

    for &candidate in group {
        let idx = *row_idx;
        *row_idx = row_idx.saturating_add(1);
        section = section.child(render_chat_row(
            modal,
            tool,
            candidate,
            idx,
            now,
            twelve_hour,
            cx,
        ));
    }

    section
}

fn render_chat_row(
    modal: &ImportChatsModal,
    tool: ExternalTool,
    candidate: &ExternalChatCandidate,
    idx: usize,
    now: &ZonedDateTime,
    twelve_hour: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let checked = modal
        .selected
        .contains(&(candidate.tool, candidate.external_id.clone()));
    let id_for_row = candidate.external_id.clone();
    let id_for_cb = candidate.external_id.clone();
    let date_label = day_and_time_label(candidate.updated_at_secs, now, twelve_hour);

    div()
        .id(("import-chat-row", idx))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.45)))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(ActiveModal::ImportChats(modal)) = &mut this.modal.active
                && !modal.importing
            {
                modal.toggle_chat(tool, id_for_row.clone());
                cx.notify();
            }
        }))
        .child(
            Checkbox::new(("import-chat-cb", idx))
                .checked(checked)
                .disabled(modal.importing)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(ActiveModal::ImportChats(modal)) = &mut this.modal.active
                        && !modal.importing
                    {
                        modal.toggle_chat(tool, id_for_cb.clone());
                        cx.notify();
                    }
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .text_color(theme.foreground)
                .child(candidate.title.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(date_label),
        )
}
