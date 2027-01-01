//! The overview: all computers, their projects, and the chats of each, in one list.
//!
//! Both views of a window show it in the navigation ([`creso_ui_chat::AgentPanelLayout`]). It is a
//! view of its own with its own state, so the scroll position, the search, and what is expanded stay
//! while the window shows a single project. While it is hidden it listens to nothing and draws
//! nothing. Shown, it makes its rows again when something about the projects or chats changes, and
//! is only drawn again when a row differs.

mod context_menu;
mod dialogs;
mod row_view;
mod rows;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_chats_client::computers::{ComputerState, Path as Taken};
use creso_chats_client::copy::ChatKey;
use creso_chats_client::project::{StatusCounts, StoreLoadState, newest_first};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::base::actions::Cancel;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::{
    Input, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp,
};
use creso_kit::component::{Icon, Sizable as _};
use creso_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollStrategy, Styled as _, Subscription, UniformListScrollHandle,
    WeakEntity, Window, WindowId, div, px, uniform_list,
};
use creso_projects::ProjectEntry;
use creso_ui_agents::away::{self, Computer, Computers};
use creso_ui_agents::chats;
use creso_ui_chat::ChatStatus;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use crate::actions::DismissModal;
use crate::app_state::{self, AppState};
use crate::workspace::CresoWorkspace;

pub(crate) use dialogs::pair_again;
use rows::{
    Chat, Chats, Choices, Key, Known, Project, Row, Way, is_hidden, keep_order, rows, step,
};

/// What is wrong with the connection to `computer`, in a few words.
pub(crate) fn trouble(computer: &Computer) -> Option<String> {
    Some(match &computer.state {
        ComputerState::Connected => return None,
        ComputerState::Connecting => tr!("computers.sidebar.connecting").into(),
        ComputerState::NotReachable(_) => tr!("computers.sidebar.not_reachable").into(),
        ComputerState::NeedsUpdate { this: true, .. } => {
            tr!("computers.sidebar.needs_update_here").into()
        }
        ComputerState::NeedsUpdate { this: false, .. } => {
            tr!("computers.sidebar.needs_update_there", name = computer.name)
        }
        ComputerState::Revoked => tr!("computers.sidebar.revoked", name = computer.name),
        ComputerState::SmartOff => tr!("computers.sidebar.smart_off").into(),
    })
}

/// The way the data to `computer` takes, while that is known. What is wrong comes first. `on_a_mac`
/// adds what helps when a Mac uses the relay in its own network.
fn way(computer: &Computer, on_a_mac: bool) -> Option<Way> {
    if computer.state != ComputerState::Connected {
        return None;
    }
    let (label, explained) = match computer.path.as_ref()? {
        Taken::Lan => (
            tr!("computers.way.lan"),
            tr!("computers.way.lan_explained").into(),
        ),
        Taken::Tailscale => (
            tr!("computers.way.tailscale"),
            tr!("computers.way.tailscale_explained").into(),
        ),
        Taken::Address => (
            tr!("computers.way.address"),
            tr!(
                "computers.way.address_explained",
                address = computer.address
            ),
        ),
        Taken::Direct => (
            tr!("computers.way.direct"),
            tr!("computers.way.direct_explained").into(),
        ),
        Taken::Internet => (
            tr!("computers.way.internet"),
            tr!("computers.way.internet_explained").into(),
        ),
        Taken::Relay(name) => (tr!("computers.way.relay"), {
            let explained = tr!("computers.way.relay_explained", relay = name);
            if on_a_mac {
                // macOS sometimes blocks the local network although its switch is on.
                format!("{explained}\n{}", tr!("computers.way.relay_on_a_mac"))
            } else {
                explained
            }
        }),
    };
    Some(Way {
        label: label.into(),
        explained,
    })
}

pub(crate) struct Overview {
    workspace: WeakEntity<CresoWorkspace>,
    window_id: WindowId,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
    choices: Choices,
    /// Whether the saved projects are there, as far as that was looked up.
    exists: HashMap<PathBuf, bool>,
    /// The projects of this computer as the list shows them, since it was opened.
    order: Vec<PathBuf>,
    /// What the list shows.
    rows: Vec<Row>,
    /// The row the user chose last.
    selected: Option<Key>,
    /// The arrow keys chose it, so it is marked. A click needs no mark.
    marks_selected: bool,
    was_shown: bool,
    /// What can change the list. Empty while it is hidden.
    sources: Vec<Subscription>,
    /// The menu of a right click.
    context_menu: Option<context_menu::ContextMenu>,
    _filter_events: Subscription,
}

impl Overview {
    pub(crate) fn create(
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<Self> {
        let workspace = cx.weak_entity();
        cx.new(|cx| {
            let filter = cx.new(|cx| {
                InputState::new(window, cx).localized_placeholder(
                    || tr!("workspace.bootstrap.filter_projects"),
                    window,
                    cx,
                )
            });
            let filter_events = cx.subscribe_in(
                &filter,
                window,
                |this: &mut Self, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.choices.query = this.filter.read(cx).value().to_string();
                        this.selected = None;
                        this.refresh(cx);
                    }
                    InputEvent::PressEnter { .. } => this.choose_selected(window, cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
            Self {
                workspace,
                window_id: window.window_handle().window_id(),
                filter,
                scroll: UniformListScrollHandle::new(),
                choices: Choices::default(),
                exists: HashMap::new(),
                order: Vec::new(),
                rows: Vec::new(),
                selected: None,
                marks_selected: false,
                was_shown: false,
                sources: Vec::new(),
                context_menu: None,
                _filter_events: filter_events,
            }
        })
    }

    const fn is_shown(&self) -> bool {
        !self.sources.is_empty()
    }

    /// The navigation shows the list from now on, or not any more.
    pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<'_, Self>) {
        if self.is_shown() == shown {
            return;
        }
        self.sources.clear();
        self.context_menu = None;
        if !shown {
            return;
        }
        self.sources
            .push(cx.observe_global::<AppState>(Self::refresh));
        self.sources
            .push(cx.observe_global::<Computers>(Self::refresh));
        if let Some(workspace) = self.workspace.upgrade() {
            let panel = workspace.read_with(cx, |workspace, _| workspace.agent_panel.clone());
            self.sources
                .push(cx.observe(&workspace, |this, _, cx| this.follow_window(cx)));
            self.sources
                .push(cx.observe(&panel, |this, _, cx| this.follow_window(cx)));
        }
        // The most recent ones first again.
        self.order.clear();
        Self::look_up_folders(cx);
        self.follow_window(cx);
        self.refresh(cx);
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.filter.update(cx, |input, cx| input.focus(window, cx));
    }

    #[cfg(test)]
    pub(crate) fn scroll_top(&self) -> f32 {
        self.scroll.0.borrow().base_handle.offset().y.into()
    }

    #[cfg(test)]
    pub(crate) const fn has_context_menu(&self) -> bool {
        self.context_menu.is_some()
    }

    /// The window is closed: nobody needs the chats of the expanded projects any more.
    pub(crate) fn close(&mut self, cx: &mut Context<'_, Self>) {
        self.sources.clear();
        chats::list_projects(Vec::new(), self.window_id, cx);
    }

    /// Takes over which project and chat the window shows, and what it reads aloud.
    fn follow_window(&mut self, cx: &mut Context<'_, Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let workspace = workspace.read(cx);
        let project = workspace.shown_project().map(Path::to_path_buf);
        let panel = workspace.agent_panel.read(cx);
        let chat = (project.as_deref())
            .filter(|project| panel.is_attached_to(project))
            .and_then(|_| workspace.chat().agent_state(cx).active_chat_id.clone());
        let read_aloud = (workspace.chat().agent_state(cx).chats_read_aloud())
            .map(str::to_owned)
            .collect();
        if !self.was_shown
            && let Some(project) = &project
        {
            // The list begins with the chats the user just saw.
            self.was_shown = true;
            self.choices.expanded.insert(project.clone());
        } else if self.choices.project == project
            && self.choices.chat == chat
            && self.choices.read_aloud == read_aloud
        {
            return;
        }
        self.choices.project = project;
        self.choices.chat = chat;
        self.choices.read_aloud = read_aloud;
        self.refresh(cx);
    }

    /// Makes the rows again, and draws them if they changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        if !self.is_shown() {
            return;
        }
        let mut known = self.known(cx);
        keep_order(&mut known.here, &mut self.order);
        let listed = (known.here.iter())
            .filter(|project| !project.is_missing && self.choices.expanded.contains(&project.path))
            .filter(|project| !is_hidden(project, &self.choices))
            .map(|project| project.path.clone())
            .collect();
        chats::list_projects(listed, self.window_id, cx);
        let rows = rows(&known, &self.choices);
        if self.rows != rows {
            self.rows = rows;
            cx.notify();
        }
    }

    fn known(&self, cx: &App) -> Known {
        let here = app_state::project_store(cx).filter_projects("");
        let computers = away::computers(cx);
        Known {
            here: here
                .into_iter()
                .map(|entry| self.project_here(entry, cx))
                .collect(),
            computers: computers
                .iter()
                .map(|computer| self.computer(computer, cx))
                .collect(),
            here_has_heading: (computers.iter())
                .any(|computer| computer.state == ComputerState::Connected),
            here_folded: away::folded(None, cx),
            broken: away::broken(cx).map(str::to_owned),
        }
    }

    fn project_here(&self, entry: &ProjectEntry, cx: &App) -> Project {
        let is_expanded = self.choices.expanded.contains(&entry.root_path);
        let (work, chats) = chats_of(&entry.root_path, is_expanded, cx);
        Project {
            path: entry.root_path.clone(),
            name: entry.name.clone(),
            pinned: entry.pinned,
            set_aside: entry.set_aside,
            is_missing: self.exists.get(&entry.root_path) == Some(&false),
            work,
            chats,
        }
    }

    fn computer(&self, computer: &Computer, cx: &App) -> rows::Computer {
        let about = computer.about.as_deref();
        let projects = about.map(|about| {
            let projects = about.projects.iter().map(|project| {
                let is_expanded = self.choices.expanded.contains(&project.path);
                let (work, chats) = chats_of(&project.path, is_expanded, cx);
                Project {
                    path: project.path.clone(),
                    name: project.name.clone(),
                    pinned: false,
                    set_aside: false,
                    is_missing: false,
                    work,
                    chats,
                }
            });
            projects.collect()
        });
        rows::Computer {
            id: computer.id.clone(),
            name: computer.name.clone(),
            folded: away::folded(Some(&computer.id), cx),
            trouble: trouble(computer),
            way: way(computer, cfg!(target_os = "macos")),
            only_relay: computer.only_relay,
            is_connected: computer.state == ComputerState::Connected,
            // An update or another code helps the other states, not another attempt.
            can_retry: matches!(computer.state, ComputerState::NotReachable(_)),
            projects,
        }
    }

    /// Looks up which of the saved folders are there, off the UI thread.
    pub(crate) fn look_up_folders(cx: &Context<'_, Self>) {
        let paths: Vec<PathBuf> = app_state::project_store(cx)
            .filter_projects("")
            .into_iter()
            .map(|entry| entry.root_path.clone())
            .collect();
        cx.spawn(async move |this, cx| {
            let exists = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        // Projects on an SSH host count as present: it is asked once connected.
                        let exists = |path: &Path| creso_ssh::is_remote(path) || path.is_dir();
                        paths
                            .into_iter()
                            .map(|path| (path.clone(), exists(&path)))
                            .collect()
                    },
                )
                .await;
            // The window may be closed by now.
            let _ = this.update(cx, |this, cx| {
                this.exists = exists;
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn set_expanded(&mut self, project: &Path, expand: bool, cx: &mut Context<'_, Self>) {
        if expand {
            self.choices.expanded.insert(project.to_path_buf());
        } else {
            self.choices.expanded.remove(project);
        }
        self.refresh(cx);
    }

    fn toggle_expanded(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        let expand = !self.choices.expanded.contains(project);
        self.set_expanded(project, expand, cx);
    }

    /// Moves the chosen row with the arrow keys.
    fn move_selection(&mut self, by: isize, cx: &mut Context<'_, Self>) {
        if let Some((index, key)) = step(&self.rows, self.selected.as_ref(), by) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            self.selected = Some(key);
            self.marks_selected = true;
            cx.notify();
        }
    }

    /// Starts from `key` when the arrow keys are used next.
    fn clicked(&mut self, key: Key, cx: &mut Context<'_, Self>) {
        self.selected = Some(key);
        self.marks_selected = false;
        cx.notify();
    }

    fn open_aside(&mut self, open: bool, cx: &mut Context<'_, Self>) {
        self.choices.aside_open = open;
        self.refresh(cx);
    }

    /// Unfolds or folds the chosen row. Returns whether the key was for the list: with a search,
    /// it moves the cursor in the field.
    fn unfold_selection(&mut self, unfold: bool, cx: &mut Context<'_, Self>) -> bool {
        if !self.choices.query.is_empty() {
            return false;
        }
        match self.selected.clone() {
            Some(Key::Project(project)) => self.set_expanded(&project, unfold, cx),
            Some(Key::Aside) => self.open_aside(unfold, cx),
            Some(Key::Chat(project, _)) if !unfold => {
                self.selected = Some(Key::Project(project));
                cx.notify();
            }
            Some(Key::Computer(id)) if away::folded(id.as_deref(), cx) == unfold => {
                away::toggle_projects(id.as_deref(), cx);
            }
            Some(_) => {}
            None => return false,
        }
        true
    }

    /// Enter: what a click on the chosen row does, and for a project what its button does. A
    /// search chooses its first project by itself.
    fn choose_selected(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let is_project = |key: &Key| matches!(key, Key::Project(_));
        let first = || self.rows.iter().filter_map(Row::key).find(is_project);
        let searches = !self.choices.query.trim().is_empty();
        let chosen = self.selected.clone();
        match chosen.or_else(|| searches.then(first).flatten()) {
            Some(Key::Project(project)) => self.focus_project(&project, window, cx),
            Some(Key::Chat(project, chat)) => self.open_chat(&project, &chat, window, cx),
            Some(Key::Computer(id)) => away::toggle_projects(id.as_deref(), cx),
            Some(Key::Aside) => self.open_aside(!self.choices.aside_open, cx),
            Some(Key::Connect) => dialogs::connect(window, cx),
            None => {}
        }
    }

    fn focus_project(&self, project: &Path, window: &mut Window, cx: &mut Context<'_, Self>) {
        // The workspace may be gone with its window.
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.focus_project(project, window, cx);
        });
    }

    fn open_chat(
        &self,
        project: &Path,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.open_chat_of(project, chat, window, cx);
        });
    }

    /// Does something with an open chat of any project. The window stays with its own.
    fn with_chat(
        &self,
        project: &Path,
        chat: &str,
        cx: &mut App,
        run: impl FnOnce(&mut creso_ui_chat::Chat, ChatKey, &mut creso_ui_chat::ChatContext<'_>),
    ) {
        // It may be archived by now.
        let Some(key) = chats::chat_by_id(project, chat, cx).map(|chat| chat.chat_key) else {
            return;
        };
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.with_chat(cx, |chat, cx| run(chat, key, cx));
        });
    }

    fn leave(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.choices.query.is_empty() {
            self.filter
                .update(cx, |input, cx| input.set_value("", window, cx));
            return;
        }
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.toggle_overview(window, cx);
        });
    }
}

/// What the agents of the project at `path` do, and its open chats if somebody wants to see them.
fn chats_of(path: &Path, with_chats: bool, cx: &App) -> (Option<ChatStatus>, Chats) {
    let (Some(project), Some(profiles)) =
        (chats::project(path, cx), chats::at(path, cx).profiles())
    else {
        return (None, Chats::Unknown);
    };
    let work = work(project.status_counts(profiles, std::time::SystemTime::now()));
    if !with_chats {
        return (work, Chats::Unknown);
    }
    let chats = if project.load_error.is_some() {
        Chats::Unreadable
    } else if project.load_state == StoreLoadState::Loaded {
        // A chat that is being started has no id yet.
        let open = project.visible_chats(profiles);
        let open = open.filter(|chat| !chat.chat_id.is_empty()).collect();
        let open = newest_first(open, |chat| chat.opened_at_ms);
        let chats = open.into_iter().map(|chat| Chat {
            id: chat.chat_id.clone(),
            title: chat.title.clone(),
            provider: chat.provider,
            status: ChatStatus::of(chat),
            marked: chat.marked,
        });
        Chats::Known(chats.collect())
    } else {
        Chats::Unknown
    };
    (work, chats)
}

/// The most urgent thing in a project.
const fn work(counts: StatusCounts) -> Option<ChatStatus> {
    use creso_agents::AgentRunState::{WaitingForApproval, Working};
    if counts.approvals > 0 {
        Some(ChatStatus::Is(WaitingForApproval))
    } else if counts.working > 0 {
        Some(ChatStatus::Is(Working))
    } else if counts.background > 0 {
        Some(ChatStatus::Background)
    } else {
        None
    }
}

/// Something about the chats of a project changed, other than what an agent writes.
pub(crate) fn chats_changed(cx: &mut App) {
    for window in app_state::open_windows(cx) {
        let Some(workspace) = window.workspace.upgrade() else {
            continue;
        };
        let overview = workspace.read(cx).navigation.overview.clone();
        if overview.read(cx).is_shown() {
            overview.update(cx, Overview::refresh);
        }
    }
}

impl Render for Overview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("Overview");
        div()
            .debug_selector(|| "overview".into())
            .key_context("Overview")
            // Before the field, which has one line and ignores them.
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.move_selection(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.move_selection(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                if this.unfold_selection(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                if this.unfold_selection(true, cx) {
                    cx.stop_propagation();
                }
            }))
            // The app binds `escape` to `DismissModal`, which wins over the field and the menu.
            .capture_action(cx.listener(|this, _: &DismissModal, window, cx| {
                if this.context_menu.is_some() {
                    cx.stop_propagation();
                    window.dispatch_action(Box::new(Cancel), cx);
                } else if this.filter.read(cx).focus_handle(cx).is_focused(window) {
                    cx.stop_propagation();
                    this.leave(window, cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.filter).small()),
                    )
                    .child(
                        Button::new("overview-add-folder")
                            .ghost()
                            .small()
                            .icon(Icon::new(LucideIcon::FolderPlus))
                            .tooltip(crate::actions::shortcut_text(tr_template!(
                                "app.projects_panel.open_project_folder"
                            )))
                            .on_click(cx.listener(|this, _, window, cx| {
                                // The workspace may be gone with its window.
                                let _ = this.workspace.update(cx, |_, cx| {
                                    CresoWorkspace::open_folder_dialog(window, cx);
                                });
                            })),
                    ),
            )
            .child(
                div().flex_1().min_h(px(0.0)).w_full().child(
                    uniform_list(
                        "overview-rows",
                        self.rows.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|index| {
                                    let row = this.rows.get(index)?;
                                    Some(this.render_row(index, row, cx))
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.scroll),
                ),
            )
            .children(self.context_menu.as_ref().map(context_menu::ContextMenu::render))
    }
}

#[cfg(test)]
mod tests;
