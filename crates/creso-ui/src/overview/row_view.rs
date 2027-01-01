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
    IntoElement as _, MouseButton, MouseDownEvent, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, WeakEntity, Window, div, prelude::FluentBuilder as _,
    rems,
};
use creso_projects::ProjectEntry;
use creso_ui_agents::away;
use creso_ui_chat::{ChatStatus, mark_background, mark_line, provider_icon};

use super::rows::{Chat, Key, Note, ProjectRow, Row, Way};
use super::{Overview, dialogs};
use crate::app_state;
use crate::home_path::compact_home_path;
use crate::workspace::CresoWorkspace;

/// The rows of a group, whose buttons show while the mouse is over the row.
const ROW_GROUP: &str = "overview-row";
/// Every row has this height, so that a long list costs only what is on the screen.
const ROW_REMS: f32 = 1.625;
/// How far chats and notes stand below their project.
const INDENT_REMS: f32 = 1.25;

impl Overview {
    pub(super) fn render_row(&self, index: usize, row: &Row, cx: &Context<'_, Self>) -> AnyElement {
        let key = row.key();
        let is_selected = self.marks_selected && key.is_some() && key == self.selected;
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
            Row::Remote => remote_title(cx).into_any_element(),
            Row::Computer {
                id,
                name,
                is_folded,
                count,
                trouble,
                way,
                only_relay,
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
                .children(way.as_ref().map(|way| way_label(index, way, cx)))
                .child(row_buttons(is_selected, cx).child(computer_menu(
                    index,
                    (id, name),
                    *can_retry,
                    way.as_ref(),
                    *only_relay,
                )))
                .into_any_element()
            }
            Row::Aside {
                is_open,
                count,
                work,
            } => Self::render_aside(index, *is_open, *count, *work, is_selected, cx)
                .into_any_element(),
            Row::Gap => div().h(rems(ROW_REMS)).into_any_element(),
            Row::Project(project) => self
                .render_project(index, project, is_selected, cx)
                .into_any_element(),
            Row::Chat {
                project,
                chat,
                is_active,
                is_read_aloud,
            } => Self::render_chat(index, project, chat, *is_active, is_selected, cx)
                .when(*is_read_aloud, |row| row.child(speaker(chat, cx)))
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
        let (toggled, focused) = (project.path.clone(), project.path.clone());
        let clicked = project.clone();
        let tip = crate::actions::shortcut_text(tr_template!("app.projects_panel.click_tip"));
        let tip = format!("{} · {tip}", place(project));
        line(index, is_selected, cx)
            .debug_selector(|| format!("overview-project-{}", project.name))
            .cursor_pointer()
            .when(project.is_active, |row| {
                row.font_weight(FontWeight::SEMIBOLD)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if crate::actions::is_command_click(event.modifiers()) {
                    app_state::open_project_in_new_window(toggled.clone(), cx);
                } else {
                    this.clicked(Key::Project(toggled.clone()), cx);
                    this.toggle_expanded(&toggled, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let (workspace, project) = (this.workspace.clone(), clicked.clone());
                    this.open_menu(event.position, window, cx, move |menu, cx| {
                        project_items(menu, &workspace, &project, cx)
                    });
                }),
            )
            .tooltip(text_tooltip(tip))
            .child(
                Icon::new(arrow(project.is_expanded))
                    .xsmall()
                    .text_color(muted),
            )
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
            .children(project.work.map(|work| work_dot(work, cx)))
            .child(
                row_buttons(is_selected, cx)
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
                    .child(self.project_menu(project)),
            )
    }

    /// Everything else one can do with a project.
    fn project_menu(&self, project: &ProjectRow) -> impl creso_kit::IntoElement + use<> {
        let (workspace, clicked) = (self.workspace.clone(), project.clone());
        let name = project.name.clone();
        Button::new("project-actions")
            .debug_selector(move || format!("overview-menu-{name}"))
            .icon(Icon::new(IconName::Ellipsis))
            .ghost()
            .xsmall()
            .tooltip(tr!("app.projects_panel.actions"))
            .dropdown_menu(move |menu, _, cx| project_items(menu, &workspace, &clicked, cx))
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
        let (menu_path, menu_id) = (path.clone(), id.clone());
        let (archived_path, archived_id) = (path.clone(), id.clone());
        line(index, is_selected, cx)
            .debug_selector(|| format!("overview-chat-{}", chat.id))
            .pl(rems(INDENT_REMS))
            .cursor_pointer()
            .text_color(if is_active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .when(chat.marked, |row| {
                row.bg(mark_background(theme))
                    .child(mark_line(theme.warning))
            })
            .when(is_active, |row| row.bg(theme.primary.opacity(0.28)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.clicked(Key::Chat(path.clone(), id.clone()), cx);
                this.open_chat(&path, &id, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.with_chat(&menu_path, &menu_id, cx, |chat, key, cx| {
                        chat.open_chat_menu(key, event.position, window, cx);
                    });
                }),
            )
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
            // An idle chat needs no mark, so that the others stand out.
            .when(chat.status != ChatStatus::Is(AgentRunState::Idle), |row| {
                row.child(dot(chat.status, cx))
            })
            .child(
                row_buttons(is_selected, cx).child(
                    Button::new("archive-chat")
                        .debug_selector(|| format!("overview-archive-{}", chat.id))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Inbox).xsmall())
                        .accessibility_label(tr!("agents.dock.archive_chat"))
                        .tooltip(tr!("agents.dock.archive_chat"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.with_chat(&archived_path, &archived_id, cx, |chat, key, cx| {
                                chat.archive_agent_session(key, cx);
                            });
                        })),
                ),
            )
    }

    /// The folder of the projects that are set aside.
    fn render_aside(
        index: usize,
        is_open: bool,
        count: usize,
        work: Option<ChatStatus>,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> Stateful<Div> {
        let muted = cx.theme().muted_foreground;
        line(index, is_selected, cx)
            .debug_selector(|| "overview-aside".into())
            .cursor_pointer()
            .text_color(muted)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.clicked(Key::Aside, cx);
                this.open_aside(!is_open, cx);
            }))
            .tooltip(text_tooltip(tr!("app.projects_panel.aside_tip").to_owned()))
            .child(Icon::new(arrow(is_open)).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(tr!("app.projects_panel.aside")),
            )
            .children(work.map(|work| work_dot(work, cx)))
            .when(!is_open, |row| row.child(count.to_string()))
    }
}

const fn arrow(is_open: bool) -> LucideIcon {
    if is_open {
        LucideIcon::ChevronDown
    } else {
        LucideIcon::ChevronRight
    }
}

/// The buttons of a row, over its right end. They show while the mouse is over the row or the arrow
/// keys chose it, and take no room from the name otherwise.
fn row_buttons(is_selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    // What the row looks like under the mouse, but opaque: the buttons cover its dot.
    let hovered = theme.sidebar.blend(theme.sidebar_accent);
    div()
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .flex()
        .flex_row()
        .items_center()
        .rounded_sm()
        .bg(theme.sidebar)
        .group_hover(ROW_GROUP, move |buttons| buttons.visible().bg(hovered))
        .when(!is_selected, Styled::invisible)
}

/// The frame of every row.
fn line(index: usize, is_selected: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let hover = theme.sidebar_accent;
    div()
        .id(("overview-row", index))
        .group(ROW_GROUP)
        .relative()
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
    let muted = cx.theme().muted_foreground;
    line(index, is_selected, cx)
        .debug_selector(|| format!("overview-computer-{name}"))
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .on_click(move |_, _, cx| away::toggle_projects(id.as_deref(), cx))
        .child(Icon::new(arrow(!is_folded)).xsmall())
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(count.map(|count| count.to_string()))
}

/// The title above the other computers, with a line between them and the projects here.
fn remote_title(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .debug_selector(|| "overview-remote".into())
        .flex()
        .items_center()
        .w_full()
        .h(rems(ROW_REMS))
        .px_1()
        .border_t_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.foreground)
        .child(tr!("computers.sidebar.remote"))
}

/// Marks the chat that is read aloud, left of its icon. It takes no room, so the title stays.
fn speaker(chat: &Chat, cx: &App) -> Div {
    div()
        .debug_selector(|| format!("overview-speaker-{}", chat.id))
        .absolute()
        .left(rems(0.25))
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .child(
            Icon::new(LucideIcon::Volume2)
                .xsmall()
                .text_color(cx.theme().primary),
        )
}

/// The way to a computer, quieter than its name, which gets the room first.
fn way_label(index: usize, way: &Way, cx: &App) -> Stateful<Div> {
    small(way.label.clone(), cx.theme().muted_foreground)
        .id(("overview-way", index))
        .debug_selector(|| String::from("overview-way"))
        .flex_shrink_0()
        .max_w(rems(7.0))
        // The button for the menu appears here. It must not cover the label.
        .mr(rems(1.5))
        .tooltip(text_tooltip(way.explained.clone()))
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

/// What the agents of a project do.
fn work_dot(work: ChatStatus, cx: &App) -> Stateful<Div> {
    dot(work, cx)
        .id("work")
        .tooltip(text_tooltip(work_text(work).to_owned()))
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

/// The menu of a project, for its button and for a right click.
fn project_items(
    menu: PopupMenu,
    workspace: &WeakEntity<CresoWorkspace>,
    project: &ProjectRow,
    cx: &App,
) -> PopupMenu {
    let path = &project.path;
    let opened = path.clone();
    let menu = menu.item(
        PopupMenuItem::new(tr!("app.projects_panel.new_window"))
            .on_click(move |_, _, cx| app_state::open_project_in_new_window(opened.clone(), cx)),
    );
    if creso_chats_client::away::is_away(path) {
        return menu;
    }
    let on = Actions {
        workspace: workspace.clone(),
        path: path.clone(),
    };
    let pinned_remote =
        (workspace.upgrade()).is_some_and(|ws| ws.read(cx).config.remote.is_project_pinned(path));
    let marks = (project.pinned, project.set_aside);
    local_menu(menu, &on, marks, pinned_remote, project.is_missing)
}

fn local_menu(
    menu: PopupMenu,
    on: &Actions,
    (pinned, set_aside): (bool, bool),
    pinned_remote: bool,
    is_missing: bool,
) -> PopupMenu {
    let pin = if pinned {
        tr!("app.projects_panel.unpin")
    } else {
        tr!("app.projects_panel.pin")
    };
    let aside = if set_aside {
        tr!("app.projects_panel.bring_back")
    } else {
        tr!("app.projects_panel.set_aside")
    };
    let remote = if pinned_remote {
        tr!("app.projects_panel.always_available_via_remote_companion")
    } else {
        tr!("app.projects_panel.keep_available_via_remote_companion")
    };
    menu.item(on.item(pin, |_, path, _, cx| {
        CresoWorkspace::toggle_project_pin(path, cx);
    }))
    .item(on.item(aside, |_, path, _, cx| {
        app_state::toggle_project_aside(path, cx);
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
    (id, name): (&str, &str),
    can_retry: bool,
    way: Option<&Way>,
    only_relay: Option<bool>,
) -> impl creso_kit::IntoElement + use<> {
    let (id, name) = (id.to_owned(), name.to_owned());
    let way = way.cloned();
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
            let relay = id.clone();
            // The same as the tooltip of the label, for the keyboard.
            menu.when_some(way.clone(), |menu, way| {
                menu.item(
                    PopupMenuItem::new(tr!("computers.sidebar.way"))
                        .on_click(move |_, window, cx| dialogs::explain_way(&way, window, cx)),
                )
            })
            .when(can_retry, |menu| {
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
            .when_some(only_relay, |menu, only_relay| {
                menu.item(
                    PopupMenuItem::new(tr!("computers.sidebar.only_relay"))
                        .checked(only_relay)
                        .on_click(move |_, _, cx| away::use_only_relay(&relay, !only_relay, cx)),
                )
            })
            .separator()
            .item(
                PopupMenuItem::new(tr!("computers.sidebar.remove"))
                    .on_click(move |_, window, cx| dialogs::remove(&remove, &removed, window, cx)),
            )
        })
}
