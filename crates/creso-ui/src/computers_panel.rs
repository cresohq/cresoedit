//! The other computers in the Projects sidebar, and opening their projects.

mod dialogs;

use std::path::{Path, PathBuf};

use creso_chats_client::computers::ComputerState;
use creso_chats_client::protocol::AwayProject;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use creso_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use creso_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};
use creso_ui_agents::away::{self, Computer};

use crate::app_state::{self, open_windows};

pub(crate) use dialogs::pair_again;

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
    })
}

/// Shows a project from a window that cannot switch to it: in the window that has it, or in a new
/// one. Needed for projects of other computers, and for every project in a window that shows one.
pub(crate) fn show_project(project: PathBuf, cx: &mut App) {
    // The window that was clicked is being updated.
    cx.defer(move |cx| {
        let shown = open_windows(cx).into_iter().find(|window| {
            let workspace = window.workspace.upgrade();
            workspace.is_some_and(|ws| ws.read(cx).launch_project_root().as_ref() == Some(&project))
        });
        let activated =
            shown.and_then(|window| window.update(cx, |_, window, _| window.activate_window()));
        if activated.is_none() {
            app_state::open_project_in_new_window(project, cx);
        }
    });
}

/// The projects whose name has `query` in it. All of them without a query.
fn matching<'a>(
    projects: &'a [AwayProject],
    query: &str,
) -> impl Iterator<Item = &'a AwayProject> + use<'a> {
    let query = query.trim().to_lowercase();
    projects
        .iter()
        .filter(move |project| project.name.to_lowercase().contains(&query))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Folded(Option<usize>),
    Open,
    Search,
}

fn section(folded: bool, searches: bool, count: Option<usize>) -> Option<Section> {
    if searches {
        (count? > 0).then_some(Section::Search)
    } else if folded {
        Some(Section::Folded(count))
    } else {
        Some(Section::Open)
    }
}

fn project_rows<'a>(
    known: Option<&'a [AwayProject]>,
    query: &str,
    folded: bool,
) -> Option<(Section, Vec<&'a AwayProject>)> {
    let searches = !query.trim().is_empty();
    let projects = known.unwrap_or_default();
    let rows = if searches {
        matching(projects, query).collect()
    } else if folded {
        Vec::new()
    } else {
        projects.iter().collect()
    };
    let count = if searches {
        Some(rows.len())
    } else {
        known.map(<[_]>::len)
    };
    Some((section(folded, searches, count)?, rows))
}

fn show_empty(mode: Section, state: &ComputerState, empty: bool) -> bool {
    mode == Section::Open && *state == ComputerState::Connected && empty
}

fn heading(
    id: Option<&str>,
    name: String,
    section: Section,
    cx: &App,
) -> impl creso_kit::IntoElement {
    let hover = cx.theme().sidebar_accent;
    let key = SharedString::from(format!("projects-fold-{}", id.unwrap_or_default()));
    let id = id.map(str::to_owned);
    div()
        .id(key)
        .flex()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0()
        .text_xs()
        .when(section != Section::Search, |row| {
            let arrow = if matches!(section, Section::Folded(_)) {
                LucideIcon::ChevronRight
            } else {
                LucideIcon::ChevronDown
            };
            row.cursor_pointer()
                .hover(move |row| row.bg(hover))
                .on_click(move |_, _, cx| away::toggle_projects(id.as_deref(), cx))
                .child(Icon::new(arrow).xsmall())
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(creso_kit::FontWeight::SEMIBOLD)
                .child(name),
        )
        .when_some(
            if let Section::Folded(count) = section {
                count
            } else {
                None
            },
            |row, count| row.child(count.to_string()),
        )
}

/// Without a live connection the local list always stays accessible.
pub(crate) fn local_heading(count: usize, query: &str, cx: &App) -> Option<(Div, bool)> {
    if !away::computers(cx)
        .iter()
        .any(|computer| computer.state == ComputerState::Connected)
    {
        return None;
    }
    let mode = section(
        away::folded(None, cx),
        !query.trim().is_empty(),
        Some(count),
    )?;
    let row = div().flex().px_1().child(heading(
        None,
        tr!("computers.sidebar.local").into(),
        mode,
        cx,
    ));
    Some((row, matches!(mode, Section::Folded(_))))
}

/// A section for every other computer, and how to add one. `current` is the project the window
/// shows. Reads only what is already known.
pub(crate) fn render_computers(query: &str, current: Option<&Path>, cx: &App) -> (Div, bool) {
    let searches = !query.trim().is_empty();
    let muted = cx.theme().muted_foreground;
    let sections = away::computers(cx).iter().enumerate();
    let sections = sections.filter_map(|(index, computer)| {
        let about = computer.about.as_deref();
        let projects = about.map(|about| about.projects.as_slice());
        let (mode, rows) = project_rows(projects, query, away::folded(Some(&computer.id), cx))?;
        Some(render_section(index, computer, mode, &rows, current, cx))
    });
    let mut sections = sections.peekable();
    let found = searches && sections.peek().is_some();
    let panel = div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_2()
        .children(sections)
        .children(away::broken(cx).map(|error| {
            div()
                .px_1()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(tr!("computers.sidebar.list_unreadable", error))
        }))
        .when(!searches, |panel| {
            panel.child(
                div().flex().child(
                    Button::new("connect-computer")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(LucideIcon::Plug).xsmall())
                        .text_color(muted)
                        .label(tr!("computers.sidebar.connect"))
                        .on_click(|_, window, cx| dialogs::connect(window, cx)),
                ),
            )
        });
    (panel, found)
}

fn render_section(
    index: usize,
    computer: &Computer,
    mode: Section,
    projects: &[&AwayProject],
    current: Option<&Path>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let trouble = trouble(computer);
    let color = match &computer.state {
        ComputerState::Connected => theme.success,
        ComputerState::Connecting => theme.muted_foreground,
        ComputerState::NotReachable(_)
        | ComputerState::NeedsUpdate { .. }
        | ComputerState::Revoked => theme.warning,
    };
    let state = trouble.unwrap_or_else(|| tr!("computers.sidebar.connected").into());
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_1()
                .child(heading(Some(&computer.id), computer.name.clone(), mode, cx))
                .child(render_actions(index, computer)),
        )
        .child(div().px_1().text_xs().text_color(color).child(state))
        .children(projects.iter().enumerate().map(|(row, project)| {
            let id = SharedString::from(format!("computer-project-{index}-{row}"));
            render_project(id, project, current == Some(&*project.path), cx)
        }))
        .when(
            show_empty(mode, &computer.state, projects.is_empty()),
            |section| {
                section.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!("computers.sidebar.no_projects", name = computer.name)),
                )
            },
        )
}

fn render_project(
    id: SharedString,
    project: &AwayProject,
    is_current: bool,
    cx: &App,
) -> impl creso_kit::IntoElement {
    let theme = cx.theme();
    let hover = theme.sidebar_accent;
    let path = project.path.clone();
    let folder = creso_chats_client::away::split(&project.path)
        .map_or_default(|(_, there): (_, PathBuf)| there.display().to_string());
    div()
        .id(id)
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .when(is_current, |row| row.bg(theme.secondary))
        .hover(move |row| row.bg(hover))
        .on_click(move |_, _, cx| show_project(path.clone(), cx))
        .text_xs()
        .child(div().truncate().child(project.name.clone()))
        .child(
            div()
                .truncate()
                .text_color(theme.muted_foreground)
                .child(folder),
        )
}

/// The menu of a computer.
fn render_actions(index: usize, computer: &Computer) -> impl creso_kit::IntoElement {
    let id = computer.id.clone();
    let name = computer.name.clone();
    // An update or another code helps the other states, not another attempt.
    let can_retry = matches!(computer.state, ComputerState::NotReachable(_));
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
                    .on_click(move |_, window, cx| pair_again(&pair, window, cx)),
            )
            .separator()
            .item(
                PopupMenuItem::new(tr!("computers.sidebar.remove"))
                    .on_click(move |_, window, cx| dialogs::remove(&remove, &removed, window, cx)),
            )
        })
}

#[cfg(test)]
mod tests;
