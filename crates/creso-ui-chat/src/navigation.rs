//! Where a window shows the conversation, the code, and the list of all projects.
//!
//! A window is either an agent window (the conversation in the middle) or an editor window (the code
//! in the middle, the chat in the dock beside it). In both, the navigation shows either the chats of
//! one project or the overview of all projects. [`Places`] decides what a shortcut or click makes of
//! that; the header that switches is drawn at the same place in both.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
};
use creso_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, Styled as _, div, rems,
};

use super::{AgentPanelView, Chat, ChatContext, surface::AgentPanelEvent};

/// Height of the header, so that nothing below it moves when its buttons change.
const HEADER_REMS: f32 = 1.75;

/// What a window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each view keeps its own sidebar, so these are independent"
)]
pub struct Places {
    /// The conversation is in the middle instead of the code.
    pub agent: bool,
    /// The navigation lists all projects instead of the chats of this one.
    pub overview: bool,
    /// The chat is beside the code, when that is in the middle.
    pub dock: bool,
    /// The chats are beside the conversation, when that is in the middle.
    pub rail: bool,
    /// The sidebar was hidden while it showed all projects, and shows them again.
    pub hidden_overview: bool,
}

impl Places {
    /// Whether the sidebar with the chats is on the screen, whatever it lists.
    const fn has_sidebar(self) -> bool {
        self.overview || if self.agent { self.rail } else { self.dock }
    }

    /// Whether the space beside the code is taken. The overview takes it also while the chat is
    /// hidden.
    pub const fn has_dock(self) -> bool {
        !self.agent && (self.dock || self.overview)
    }

    /// Whether the conversation is on the screen.
    pub const fn has_chat(self) -> bool {
        self.agent || (self.dock && !self.overview)
    }

    /// Hides the sidebar with whatever it shows, or brings it back with that. What is in the middle
    /// stays there.
    const fn toggle_sidebar(self) -> Self {
        let show = !self.has_sidebar();
        Self {
            overview: show && self.hidden_overview,
            hidden_overview: !show && self.overview,
            dock: if self.agent { self.dock } else { show },
            rail: if self.agent { show } else { self.rail },
            ..self
        }
    }

    /// The code goes to the middle, and the conversation beside it.
    const fn show_code(self) -> Self {
        if !self.agent {
            return self;
        }
        Self {
            agent: false,
            overview: false,
            dock: true,
            ..self
        }
    }

    /// Somebody wants to see a chat. An agent window keeps its navigation.
    const fn show_chat(self) -> Self {
        if self.agent {
            return self;
        }
        Self {
            overview: false,
            dock: true,
            ..self
        }
    }
}

impl Chat {
    /// What this window shows.
    pub fn places(&self) -> Places {
        Places {
            agent: self.is_chat_fullscreen(),
            overview: self.is_overview_open(),
            dock: self.config().agent_dock_visible,
            rail: !self.config().agent_rail_collapsed,
            hidden_overview: self.is_overview_hidden(),
        }
    }

    fn set_places(&mut self, places: Places, cx: &mut ChatContext<'_>) {
        self.set_chat_fullscreen(places.agent);
        self.set_overview_open(places.overview, cx);
        self.set_overview_hidden(places.hidden_overview);
        let config = self.config();
        if (config.agent_dock_visible, config.agent_rail_collapsed) != (places.dock, !places.rail) {
            let config = self.config_mut();
            config.agent_dock_visible = places.dock;
            config.agent_rail_collapsed = !places.rail;
            self.save_config(cx);
        }
        cx.notify();
    }

    /// Hides or shows the sidebar with the chats. Returns what the window shows now.
    pub(super) fn toggle_sidebar_place(&mut self, cx: &mut ChatContext<'_>) -> Places {
        let places = self.places().toggle_sidebar();
        self.set_places(places, cx);
        places
    }

    /// An agent window shows the code for the time being.
    pub(super) fn make_room_for_code(&mut self, cx: &mut ChatContext<'_>) {
        let places = self.places().show_code();
        if places != self.places() {
            self.set_places(places, cx);
        }
    }

    /// Makes room for the chat unless it is on the screen.
    pub fn make_chat_visible(&mut self, cx: &mut ChatContext<'_>) {
        let places = self.places().show_chat();
        if places != self.places() {
            self.set_places(places, cx);
        }
    }
}

impl AgentPanelView {
    /// The switch between Agent and Editor, and the way to all projects and back.
    pub(super) fn render_navigation_header(&self, cx: &Context<'_, Self>) -> Div {
        let agent = self.is_fullscreen();
        let is_away = self.state.is_away();
        let overview = self.overview().is_some();
        let theme = cx.theme();
        let side = |id: &'static str, label: &'static str, selected: bool| {
            let button = Button::new(id).xsmall().ghost().label(label);
            let button = if selected {
                button
                    .bg(theme.primary.opacity(0.28))
                    .text_color(theme.foreground)
            } else {
                button.text_color(theme.muted_foreground)
            };
            button
                .selected(selected)
                .on_click(cx.listener(move |_, _, _, cx| {
                    if !selected {
                        cx.emit(AgentPanelEvent::ToggleFullscreen);
                    }
                }))
        };
        let agent_tip = tr_template!("agents.navigation.agent_tip");
        let editor_tip = if is_away {
            tr!("agents.navigation.editor_away").into()
        } else {
            creso_ui_shared::actions::shortcut_text(tr_template!("agents.navigation.editor_tip"))
        };
        div()
            .debug_selector(|| "navigation-header".into())
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_1()
            .h(rems(HEADER_REMS))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_md()
                    .bg(theme.secondary)
                    .child(
                        side("navigation-agent", tr!("agents.navigation.agent"), agent)
                            .tooltip(creso_ui_shared::actions::shortcut_text(agent_tip)),
                    )
                    .child(
                        side("navigation-editor", tr!("agents.navigation.editor"), !agent)
                            .disabled(is_away)
                            .tooltip(editor_tip),
                    ),
            )
            .child(
                Button::new("navigation-overview")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Folder).xsmall())
                    .label(tr!("agents.navigation.all_projects"))
                    .selected(overview)
                    .tooltip(creso_ui_shared::actions::shortcut_text(if overview {
                        tr_template!("agents.navigation.back_to_project")
                    } else {
                        tr_template!("agents.navigation.show_all_projects")
                    }))
                    .on_click(self.workspace_listener(|this, _, window, cx| {
                        this.toggle_overview(window, cx);
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Places;

    /// What is set of agent, overview, dock, rail, and hidden overview.
    fn places(text: &str) -> Places {
        Places {
            agent: text.contains('a'),
            overview: text.contains('o'),
            dock: text.contains('d'),
            rail: text.contains('r'),
            hidden_overview: text.contains('h'),
        }
    }

    #[test]
    fn shortcuts_and_clicks_lead_to_the_expected_view() {
        type Step = fn(Places) -> Places;
        let (toggle, chat, code): (Step, Step, Step) =
            (Places::toggle_sidebar, Places::show_chat, Places::show_code);
        for (name, step, from, to) in [
            ("the dock opens", toggle, "", "d"),
            ("the dock closes", toggle, "d", ""),
            ("the list of the agent closes", toggle, "ar", "a"),
            ("the list of the agent opens", toggle, "a", "ar"),
            ("the dock is not the agent's", toggle, "adr", "ad"),
            ("the agent's list is not the dock's", toggle, "dr", "r"),
            ("all projects close beside the code", toggle, "od", "h"),
            ("and over a hidden chat", toggle, "o", "h"),
            ("all projects come back beside the code", toggle, "h", "od"),
            ("all projects close beside the agent", toggle, "aor", "ah"),
            ("and over a hidden list", toggle, "ao", "ah"),
            (
                "all projects come back beside the agent",
                toggle,
                "ah",
                "aor",
            ),
            ("a chat opens beside the code", chat, "", "d"),
            (
                "a chat replaces all projects beside the code",
                chat,
                "o",
                "d",
            ),
            ("the agent keeps all projects", chat, "ao", "ao"),
            ("the agent keeps its chats", chat, "a", "a"),
            ("a file covers the agent", code, "aor", "dr"),
            ("a file in the editor changes nothing", code, "o", "o"),
        ] {
            assert_eq!(step(places(from)), places(to), "{name}");
        }
    }

    #[test]
    fn the_overview_takes_the_place_of_the_chat_beside_the_code() {
        for (from, dock, chat) in [
            ("", false, false),
            ("d", true, true),
            ("o", true, false),
            ("od", true, false),
            ("a", false, true),
            ("ao", false, true),
            ("ad", false, true),
        ] {
            assert_eq!(places(from).has_dock(), dock, "{from}");
            assert_eq!(places(from).has_chat(), chat, "{from}");
        }
    }
}
