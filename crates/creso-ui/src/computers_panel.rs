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

/// A section for every other computer, and how to add one. `current` is the project the window
/// shows. Reads only what is already known.
pub(crate) fn render_computers(query: &str, current: Option<&Path>, cx: &App) -> Div {
    let searches = !query.trim().is_empty();
    let muted = cx.theme().muted_foreground;
    let sections = away::computers(cx).iter().enumerate();
    let sections = sections.filter_map(|(index, computer)| {
        let about = computer.about.as_deref();
        let projects = about.map_or(&[][..], |about| &about.projects);
        let shown: Vec<_> = matching(projects, query).collect();
        (!searches || !shown.is_empty())
            .then(|| render_section(index, computer, &shown, current, cx))
    });
    div()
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
        })
}

fn render_section(
    index: usize,
    computer: &Computer,
    projects: &[&AwayProject],
    current: Option<&Path>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let trouble = trouble(computer);
    let has_projects = !projects.is_empty();
    let color = match &computer.state {
        ComputerState::Connected => theme.success,
        ComputerState::Connecting => theme.muted_foreground,
        ComputerState::NotReachable(_)
        | ComputerState::NeedsUpdate { .. }
        | ComputerState::Revoked => theme.warning,
    };
    let waits = trouble.is_some() || has_projects;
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .child(computer.name.clone()),
                )
                .child(render_actions(index, computer)),
        )
        .child(div().px_1().text_xs().text_color(color).child(state))
        .children(projects.iter().enumerate().map(|(row, project)| {
            let id = SharedString::from(format!("computer-project-{index}-{row}"));
            render_project(id, project, current == Some(&*project.path), cx)
        }))
        .when(!waits, |section| {
            section.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("computers.sidebar.no_projects", name = computer.name)),
            )
        })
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
