//! One row of the overview.

use std::path::{Path, PathBuf};

use creso_agents::AgentRunState;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use creso_kit::component::tooltip::Tooltip;
use creso_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use creso_kit::{
    AnyElement, App, ClickEvent, Context, Div, FontWeight, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _, rems,
};
use creso_projects::ProjectEntry;
use creso_ui_agents::away;
use creso_ui_chat::{ChatStatus, provider_icon};

use super::rows::{Chat, Key, Note, ProjectRow, Row};
use super::{Overview, dialogs};
use crate::app_state;
use crate::home_path::compact_home_path;
use crate::workspace::CresoWorkspace;

/// Every row has this height, so that a long list costs only what is on the screen.
const ROW_REMS: f32 = 1.625;
/// How far chats and notes stand below their project.
const INDENT_REMS: f32 = 1.25;

impl Overview {
    pub(super) fn render_row(&self, index: usize, row: &Row, cx: &Context<'_, Self>) -> AnyElement {
        let key = row.key();
        let is_selected = key.is_some() && key == self.selected;
        match row {
            Row::Here { folded } => {
                let name = tr!("computers.sidebar.local").to_owned();
                heading(
                    index,
                    None,
                    name,
                    folded.is_some(),
                    *folded,
                    is_selected,
                    cx,
                )
                .into_any_element()
            }
            Row::Computer {
                id,
                name,
                is_folded,
                count,
                trouble,
                can_retry,
            } => {
                let trouble = trouble.clone().map(|trouble| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(cx.theme().warning)
                        .child(trouble)
                });
                heading(
                    index,
                    Some(id.clone()),
                    name.clone(),
                    *is_folded,
                    *count,
                    is_selected,
                    cx,
                )
                .children(trouble)
                .child(computer_menu(index, id, name, *can_retry))
                .into_any_element()
            }
            Row::Project(project) => self
                .render_project(index, project, is_selected, cx)
                .into_any_element(),
            Row::Chat {
                project,
                chat,
                is_active,
            } => Self::render_chat(index, project, chat, *is_active, is_selected, cx)
                .into_any_element(),
            Row::Note { note, indented } => line(index, false, cx)
                .when(*indented, |row| row.pl(rems(INDENT_REMS + 0.5)))
                .text_color(cx.theme().muted_foreground)
                .child(div().min_w_0().truncate().child(note_text(note)))
                .tooltip(text_tooltip(note_text(note)))
                .into_any_element(),
            Row::Connect => line(index, is_selected, cx)
                .child(
                    Button::new("connect-computer")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Plug).xsmall())
                        .text_color(cx.theme().muted_foreground)
                        .label(tr!("computers.sidebar.connect"))
                        .on_click(|_, window, cx| dialogs::connect(window, cx)),
                )
                .into_any_element(),
        }
    }

    fn render_project(
        &self,
        index: usize,
        project: &ProjectRow,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let arrow = if project.is_expanded {
            LucideIcon::ChevronDown
        } else {
            LucideIcon::ChevronRight
        };
        let (toggled, focused) = (project.path.clone(), project.path.clone());
        let tip = crate::actions::shortcut_text(tr_template!("app.projects_panel.click_tip"));
        let tip = format!("{} · {tip}", place(project));
        line(index, is_selected, cx)
            .debug_selector(|| format!("overview-project-{}", project.name))
            .cursor_pointer()
            .when(project.is_active, |row| {
                row.bg(theme.secondary).font_weight(FontWeight::SEMIBOLD)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if crate::actions::is_command_click(event.modifiers()) {
                    app_state::open_project_in_new_window(toggled.clone(), cx);
                } else {
                    this.selected = Some(Key::Project(toggled.clone()));
                    this.toggle_expanded(&toggled, cx);
                    cx.notify();
                }
            }))
            .tooltip(text_tooltip(tip))
            .child(Icon::new(arrow).xsmall().text_color(muted))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(project.is_missing, |name| name.text_color(theme.danger))
                    .child(project.name.clone()),
            )
            .children(project.hint.clone().map(|hint| small(hint, muted)))
            .when(project.is_missing, |row| {
                row.child(small(
                    tr!("app.projects_panel.missing_note").to_owned(),
                    theme.danger,
                ))
            })
            .when(project.pinned, |row| {
                row.child(
                    Icon::new(LucideIcon::Star)
                        .xsmall()
                        .text_color(theme.warning),
                )
            })
            .child(div().flex_1())
            .children(project.work.map(|work| {
                dot(work, cx)
                    .id("work")
                    .tooltip(text_tooltip(work_text(work).to_owned()))
            }))
            .child(
                Button::new("focus-project")
                    .debug_selector(|| format!("overview-focus-{}", project.name))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(LucideIcon::FolderOpen).xsmall())
                    .accessibility_label(tr!("app.projects_panel.focus"))
                    .tooltip(format!(
                        "{}: {}",
                        tr!("app.projects_panel.focus"),
                        tr!("app.projects_panel.focus_tip")
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.focus_project(&focused, window, cx);
                    })),
            )
            .child(self.project_menu(project))
    }

    /// Everything else one can do with a project.
    fn project_menu(&self, project: &ProjectRow) -> impl creso_kit::IntoElement + use<> {
        let path = project.path.clone();
        let (is_missing, pinned) = (project.is_missing, project.pinned);
        let workspace = self.workspace.clone();
        Button::new("project-actions")
            .icon(Icon::new(IconName::Ellipsis))
            .ghost()
            .xsmall()
            .tooltip(tr!("app.projects_panel.actions"))
            .dropdown_menu(move |menu, _, cx| {
                let opened = path.clone();
                let menu = menu.item(
                    PopupMenuItem::new(tr!("app.projects_panel.new_window")).on_click(
                        move |_, _, cx| app_state::open_project_in_new_window(opened.clone(), cx),
                    ),
                );
                if creso_chats_client::away::is_away(&path) {
                    return menu;
                }
                let on = Actions {
                    workspace: workspace.clone(),
                    path: path.clone(),
                };
                let pinned_remote = (workspace.upgrade())
                    .is_some_and(|ws| ws.read(cx).config.remote.is_project_pinned(&path));
                local_menu(menu, &on, pinned, pinned_remote, is_missing)
            })
    }

    fn render_chat(
        index: usize,
        project: &Path,
        chat: &Chat,
        is_active: bool,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let (path, id) = (project.to_path_buf(), chat.id.clone());
        line(index, is_selected, cx)
            .debug_selector(|| format!("overview-chat-{}", chat.id))
            .pl(rems(INDENT_REMS))
            .cursor_pointer()
            .when(is_active, |row| {
                row.bg(theme.primary.opacity(0.28))
                    .font_weight(FontWeight::BOLD)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(Key::Chat(path.clone(), id.clone()));
                cx.notify();
                this.open_chat(&path, &id, window, cx);
            }))
            .tooltip(text_tooltip(format!(
                "{} · {}",
                chat.provider.display_name(),
                chat.title
            )))
            .child(provider_icon(chat.provider))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(chat.title.clone()),
            )
            .child(dot(chat.status, cx))
    }
}

/// The frame of every row.
fn line(index: usize, is_selected: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let hover = theme.sidebar_accent;
    div()
        .id(("overview-row", index))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .h(rems(ROW_REMS))
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(if is_selected {
            theme.primary
        } else {
            theme.transparent
        })
        .text_xs()
        .hover(move |row| row.bg(hover))
}

fn heading(
    index: usize,
    id: Option<String>,
    name: String,
    is_folded: bool,
    count: Option<usize>,
    is_selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let arrow = if is_folded {
        LucideIcon::ChevronRight
    } else {
        LucideIcon::ChevronDown
    };
    let muted = cx.theme().muted_foreground;
    line(index, is_selected, cx)
        .debug_selector(|| format!("overview-computer-{name}"))
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .on_click(move |_, _, cx| away::toggle_projects(id.as_deref(), cx))
        .child(Icon::new(arrow).xsmall())
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(count.map(|count| count.to_string()))
}

fn small(text: String, color: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::NORMAL)
        .text_color(color)
        .child(text)
}

fn dot(status: ChatStatus, cx: &App) -> Div {
    div()
        .size(rems(0.375))
        .flex_shrink_0()
        .rounded_full()
        .bg(status.color(cx))
}

fn text_tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> creso_kit::AnyView + 'static {
    let text = SharedString::from(text);
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

fn work_text(work: ChatStatus) -> &'static str {
    match work {
        ChatStatus::Is(AgentRunState::WaitingForApproval) => tr!("app.projects_panel.approval"),
        _ => tr!("app.projects_panel.working"),
    }
}

/// Where a project is, as its computer writes it.
fn place(project: &ProjectRow) -> String {
    match creso_chats_client::away::split(&project.path) {
        Some((_, there)) => there.display().to_string(),
        None => compact_home_path(&project.path),
    }
}

fn note_text(note: &Note) -> String {
    match note {
        Note::NoProjects => tr!("app.projects_panel.no_saved_projects_yet_add_a").into(),
        Note::NoMatches => tr!("app.projects_panel.no_matching_projects").into(),
        Note::NoProjectsOn(name) => tr!("computers.sidebar.no_projects", name),
        Note::NoChats => tr!("app.projects_panel.no_chats").into(),
        Note::LoadingChats => tr!("app.projects_panel.loading_chats").into(),
        Note::ChatsUnreadable => tr!("app.projects_panel.chats_unreadable").into(),
        Note::ComputersUnreadable(error) => tr!("computers.sidebar.list_unreadable", error),
    }
}

/// The project a menu is for.
#[derive(Clone)]
struct Actions {
    workspace: WeakEntity<CresoWorkspace>,
    path: PathBuf,
}

impl Actions {
    fn item(
        &self,
        label: &'static str,
        run: impl Fn(&mut CresoWorkspace, &Path, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> PopupMenuItem {
        let Self { workspace, path } = self.clone();
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            // The window may be closed by now.
            let _ = workspace.update(cx, |workspace, cx| run(workspace, &path, window, cx));
        })
    }

    /// An item that needs what is saved about the project.
    fn entry_item(
        &self,
        label: &'static str,
        run: fn(&mut CresoWorkspace, &ProjectEntry, &mut Window, &mut Context<'_, CresoWorkspace>),
    ) -> PopupMenuItem {
        self.item(label, move |workspace, path, window, cx| {
            if let Some(entry) = app_state::project_store(cx).get(path).cloned() {
                run(workspace, &entry, window, cx);
            }
        })
    }
}

fn local_menu(
    menu: PopupMenu,
    on: &Actions,
    pinned: bool,
    pinned_remote: bool,
    is_missing: bool,
) -> PopupMenu {
    let pin = if pinned {
        tr!("app.projects_panel.unpin")
    } else {
        tr!("app.projects_panel.pin")
    };
    let remote = if pinned_remote {
        tr!("app.projects_panel.always_available_via_remote_companion")
    } else {
        tr!("app.projects_panel.keep_available_via_remote_companion")
    };
    menu.item(on.item(pin, |_, path, _, cx| {
        CresoWorkspace::toggle_project_pin(path, cx);
    }))
    .item(on.item(remote, |workspace, path, _, cx| {
        workspace.toggle_remote_pinned_project(path, cx);
    }))
    // Folders on an SSH host are renamed there.
    .when(!is_missing && !creso_ssh::is_remote(&on.path), |menu| {
        menu.item(on.entry_item(
            tr!("app.projects_panel.import_chats"),
            crate::import_chats::open_import_chats_dialog,
        ))
        .item(on.entry_item(
            tr!("app.projects_panel.rename"),
            crate::project_rename::open_rename_project,
        ))
    })
    .separator()
    .item(on.item(
        tr!("app.projects_panel.remove"),
        |workspace, path, _, cx| {
            workspace.remove_saved_project(path, cx);
        },
    ))
}

/// What one can do with another computer.
fn computer_menu(
    index: usize,
    id: &str,
    name: &str,
    can_retry: bool,
) -> impl creso_kit::IntoElement + use<> {
    let (id, name) = (id.to_owned(), name.to_owned());
    Button::new(("computer-actions", index))
        .icon(Icon::new(IconName::Ellipsis))
        .ghost()
        .xsmall()
        .tooltip(tr!("computers.sidebar.actions"))
        .dropdown_menu(move |menu, _, _| {
            let retry = id.clone();
            let (rename, renamed) = (id.clone(), name.clone());
            let pair = id.clone();
            let (remove, removed) = (id.clone(), name.clone());
            menu.when(can_retry, |menu| {
                menu.item(
                    PopupMenuItem::new(tr!("computers.sidebar.try_now"))
                        .on_click(move |_, _, cx| away::try_now(&retry, cx)),
                )
            })
            .item(
                PopupMenuItem::new(tr!("computers.sidebar.rename"))
                    .on_click(move |_, window, cx| dialogs::rename(&rename, &renamed, window, cx)),
            )
            .item(
                PopupMenuItem::new(tr!("computers.sidebar.pair_again"))
                    .on_click(move |_, window, cx| dialogs::pair_again(&pair, window, cx)),
            )
            .separator()
            .item(
                PopupMenuItem::new(tr!("computers.sidebar.remove"))
                    .on_click(move |_, window, cx| dialogs::remove(&remove, &removed, window, cx)),
            )
        })
}
