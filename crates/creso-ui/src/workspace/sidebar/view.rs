//! The sidebar (Explorer, Git, Search, Projects, Extensions) as retained views.
//!
//! [`SidebarView`] draws the frame and the tab switcher from a pushed [`SidebarChrome`] and never
//! reads the workspace, so it is rebuilt only when what it shows changes. The Explorer is a
//! [`FilesView`] drawn from a pushed [`ExplorerModel`], the Git tab a [`GitPanelView`] drawn
//! from a pushed [`GitPanelModel`](crate::git_panel::model::GitPanelModel), the Outline an [`OutlineView`] drawn from a pushed
//! [`crate::sidebar::OutlineSource`], and extension panels render their own
//! [`crate::extension_panel::ExtensionPanel`] directly as cached views; the other tabs are a
//! cached [`SidebarBodyView`] that still renders through the workspace and is rebuilt when it
//! notifies.

use std::path::Path;

use crate::workspace::workspace_listener;
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Icon, Selectable, Sizable};
use creso_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StyleRefinement, Styled, Subscription, WeakEntity, Window, div, prelude::FluentBuilder as _,
    px,
};

use creso_core::SidebarPosition;
use creso_extensions::ExtensionIcon;

use super::chrome::SidebarChrome;
use crate::extension_panel::ExtensionPanel;
use crate::git_panel::{GitPanelView, SidebarTab, git_panel_model, sidebar_host};
use crate::pilot::{PilotHub, PilotIndicator, PilotProject};
use crate::sidebar::{ExplorerModel, FilesView, OutlineView};
use crate::window_chrome::panel_strip;
use crate::window_frame::WindowFrame;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::views::active_extension_panel;
use crate::workspace::focus_fallback::SIDEBAR_CONTEXT;

pub(crate) struct SidebarView {
    workspace: WeakEntity<CresoWorkspace>,
    frame: Entity<WindowFrame>,
    chrome: Option<SidebarChrome>,
    body: Entity<SidebarBodyView>,
    /// The Explorer, which renders from a pushed model instead of the workspace.
    files: Entity<FilesView>,
    /// The Git tab, which renders from a pushed model instead of the workspace.
    git: Entity<GitPanelView>,
    /// The Outline, fed only while its tab is shown.
    outline: Entity<OutlineView>,
    outline_shown: bool,
    /// The active extension panel view, rendered directly as a cached child so panel updates do
    /// not pass through [`SidebarBodyView`] and rewrite the workspace.
    extension_panel: Option<Entity<ExtensionPanel>>,
    /// Creso Pilot status, created once this window opens the Pilot (free until then) and
    /// drawn only while the Pilot runs or is paused.
    pilot: Option<Entity<PilotIndicator>>,
}

impl SidebarView {
    pub(crate) fn create(
        frame: Entity<WindowFrame>,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Entity<Self> {
        let workspace = cx.weak_entity();
        let body = cx.new(|_| SidebarBodyView {
            workspace: workspace.clone(),
        });
        let files = cx.new(|cx| FilesView::new(workspace.clone(), cx.weak_entity()));
        let git = cx.new(|_| GitPanelView::new(sidebar_host(workspace.clone())));
        let outline = cx.new(|_| OutlineView::new(workspace.clone()));
        cx.new(|_| Self {
            workspace,
            frame,
            chrome: None,
            body,
            files,
            git,
            outline,
            outline_shown: false,
            extension_panel: None,
            pilot: None,
        })
    }

    /// Follows the window's Creso Pilot runner.
    pub(crate) fn set_pilot(&mut self, pilot: Entity<PilotProject>, cx: &mut Context<'_, Self>) {
        let indicator = if let Some(indicator) = &self.pilot {
            indicator.clone()
        } else {
            let workspace = self.workspace.clone();
            let host = crate::pilot::window_actions(workspace);
            let indicator = cx.new(|_| PilotIndicator::new(host));
            self.pilot = Some(indicator.clone());
            cx.notify();
            indicator
        };
        indicator.update(cx, |indicator, cx| indicator.set_pilot(pilot, cx));
    }

    /// Lets the indicator follow the window's new project: its runner if one exists, else none.
    /// Stays free (no indicator, no subscription) while no Pilot was opened for either project.
    pub(crate) fn follow_project_pilot(&mut self, project: &Path, cx: &mut Context<'_, Self>) {
        if let Some(indicator) = &self.pilot {
            indicator.update(cx, |indicator, cx| indicator.follow_project(project, cx));
        } else if let Some(pilot) = PilotHub::get(project, cx) {
            self.set_pilot(pilot, cx);
        }
    }

    /// Keeps the frame in sync with every workspace notification, starting after mount.
    pub(crate) fn install(
        subscriptions: &mut Vec<Subscription>,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        subscriptions.push(cx.observe_self(Self::sync));
        cx.defer_in(window, |ws, _, cx| Self::sync(ws, cx));
    }

    fn sync(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
        let chrome = SidebarChrome::from_workspace(ws);
        // Only the shown tab needs its model; switching to a tab notifies and syncs it.
        let explorer = (chrome.tab == SidebarTab::Files).then(|| ExplorerModel::from_workspace(ws));
        let git = (chrome.tab == SidebarTab::Git).then(|| git_panel_model(ws));
        // The Outline gets a source only while it is visible; hiding it drops its data and its
        // editor observation, so a closed Outline costs nothing.
        let outline = (chrome.tab == SidebarTab::Outline && ws.config.sidebar_visible)
            .then(|| ws.outline_source(cx));
        let extension_panel = (chrome.tab == SidebarTab::Extension)
            .then(|| active_extension_panel(ws))
            .flatten();
        ws.sidebar_view.update(cx, |view, cx| {
            if let Some(model) = explorer {
                view.files
                    .update(cx, |files, cx| files.set_model(model, cx));
            }
            if let Some(model) = git {
                view.git.update(cx, |git, cx| git.set_model(model, cx));
            }
            if outline.is_some() || view.outline_shown {
                view.outline_shown = outline.is_some();
                view.outline
                    .update(cx, |view, cx| view.set_source(outline, cx));
            }
            let panel_changed = view.extension_panel != extension_panel;
            if panel_changed {
                view.extension_panel = extension_panel;
            }
            let chrome_changed = view.chrome.as_ref() != Some(&chrome);
            if chrome_changed {
                view.chrome = Some(chrome);
            }
            if panel_changed || chrome_changed {
                cx.notify();
            }
        });
    }

    fn listener<E: ?Sized>(
        &self,
        handler: impl Fn(&mut CresoWorkspace, &E, &mut Window, &mut Context<'_, CresoWorkspace>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        workspace_listener(&self.workspace, handler)
    }

    fn render_tab_switcher(&self, chrome: &SidebarChrome, cx: &App) -> impl IntoElement {
        let button = |id: String, icon: Icon, label: String, active: bool| {
            Button::new(id)
                .icon(icon)
                .tooltip(label)
                .ghost()
                .small()
                .selected(active)
                .flex_1()
        };
        let tab = chrome.tab;
        let file_icon = |path: &'static str| Icon::default().path(path);
        let extensions = chrome.extensions.iter().map(|extension| {
            let icon = match extension.icon {
                ExtensionIcon::Puzzle => IconName::Puzzle,
                ExtensionIcon::Notebook => IconName::NotebookPen,
            };
            let id = extension.id.clone();
            button(
                format!("sidebar-extension-{}", extension.id),
                Icon::new(icon),
                extension.name.clone(),
                extension.selected,
            )
            .min_w(px(30.0))
            .on_click(self.listener(move |ws, _, window, cx| {
                ws.select_extension_id(&id, window, cx);
            }))
        });
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                button(
                    "sidebar-tab-files".into(),
                    file_icon("sidebar/files.svg"),
                    tr!("explorer.sidebar.files").into(),
                    tab == SidebarTab::Files,
                )
                .on_click(self.listener(|ws, _, _, cx| {
                    ws.sidebar_tab = SidebarTab::Files;
                    cx.notify();
                })),
            )
            .child(
                button(
                    "sidebar-tab-search".into(),
                    file_icon("sidebar/search.svg"),
                    crate::actions::shortcut_text(tr_template!("explorer.sidebar.search")).into(),
                    tab == SidebarTab::Search,
                )
                .on_click(self.listener(|ws, _, window, cx| ws.focus_project_search(window, cx))),
            )
            .child(
                button(
                    "sidebar-tab-projects".into(),
                    file_icon("sidebar/folder.svg"),
                    crate::actions::shortcut_text(tr_template!("explorer.sidebar.projects")).into(),
                    tab == SidebarTab::Projects,
                )
                .on_click(self.listener(|ws, _, window, cx| ws.open_project_manager(window, cx))),
            )
            .child(
                button(
                    "sidebar-tab-git".into(),
                    file_icon("sidebar/source-control.svg"),
                    chrome.git_tab_label(),
                    tab == SidebarTab::Git,
                )
                .on_click(self.listener(|ws, _, window, cx| ws.open_git_panel(window, cx))),
            )
            .when(chrome.outline, |row| {
                row.child(
                    button(
                        "sidebar-tab-outline".into(),
                        file_icon("sidebar/outline.svg"),
                        tr!("explorer.sidebar.outline").into(),
                        tab == SidebarTab::Outline,
                    )
                    .on_click(self.listener(|ws, _, window, cx| ws.open_outline_panel(window, cx))),
                )
            })
            .child(extension_button(
                button(
                    "sidebar-extensions".into(),
                    Icon::new(IconName::Package),
                    tr!("explorer.sidebar.extensions").into(),
                    tab == SidebarTab::Extensions,
                )
                .min_w(px(30.0))
                .on_click(
                    self.listener(|ws, _, window, cx| ws.open_extensions_manager(window, cx)),
                ),
                chrome.extension_updates,
                cx,
            ))
            .children(extensions)
    }
}

fn extension_button(button: Button, count: usize, cx: &App) -> impl IntoElement {
    if count == 0 {
        return button.into_any_element();
    }
    // The button clips its contents. Keep the counter outside its label.
    let badge = div()
        .absolute()
        .top(px(-3.))
        .right(px(-2.))
        .rounded_full()
        .min_w(px(14.))
        .px(px(3.))
        .bg(cx.theme().primary)
        .text_color(cx.theme().primary_foreground)
        .text_size(px(10.))
        .line_height(px(14.))
        .text_center()
        .child(count.to_string());
    let tooltip = format!(
        "{} · {}",
        tr!("explorer.sidebar.extensions"),
        tr_n!("extensions.update_all.extension_updates_available", count)
    );
    div()
        .relative()
        .flex()
        .flex_1()
        .min_w(px(38.))
        .child(button.tooltip(tooltip))
        .child(badge)
        .into_any_element()
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("SidebarView");
        let Some(chrome) = self.chrome.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let strip = panel_strip(
            "sidebar-window-drag-strip",
            chrome.position,
            window.is_fullscreen(),
            &self.frame,
            cx,
        );
        let mut container = div()
            // Lets hiding the sidebar tell whether it held the focus.
            .key_context(SIDEBAR_CONTEXT)
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(chrome.width))
            .h_full()
            .bg(theme.sidebar)
            .border_color(theme.border)
            .px_2p5()
            .pb_2p5()
            .pt(if strip.is_some() {
                px(0.0)
            } else {
                px(8.0)
            })
            .gap_2();
        container = match chrome.position {
            SidebarPosition::Right => container.border_l_1(),
            SidebarPosition::Left => container.border_r_1(),
        };
        container
            .children(strip)
            .children(chrome.switcher.then(|| self.render_tab_switcher(chrome, cx)))
            .children(self.pilot.clone())
            // Its slot is the height the switcher leaves; the cache does not stretch the body.
            .child({
                let slot = StyleRefinement::default()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0));
                match chrome.tab {
                    SidebarTab::Files => self.files.clone().cached(slot).into_any_element(),
                    SidebarTab::Git => self.git.clone().cached(slot).into_any_element(),
                    SidebarTab::Outline => self.outline.clone().cached(slot).into_any_element(),
                    SidebarTab::Extension => {
                        if let Some(panel) = &self.extension_panel {
                            panel.clone().cached(slot).into_any_element()
                        } else {
                            self.body.clone().cached(slot).into_any_element()
                        }
                    }
                    _ => self.body.clone().cached(slot).into_any_element(),
                }
            })
            .into_any_element()
    }
}

/// The active sidebar tab's content.
pub(crate) struct SidebarBodyView {
    workspace: WeakEntity<CresoWorkspace>,
}

impl Render for SidebarBodyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("SidebarBodyView");
        // Updating (not just reading) gives the render helpers the workspace context their
        // listeners need. Like a read, it rebuilds the body whenever the workspace notifies.
        self.workspace
            .update(cx, |ws, cx| ws.render_sidebar_body(cx).into_any_element())
            .unwrap_or_else(|_| div().into_any_element())
    }
}
