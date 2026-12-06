use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;
use creso_core::{DEFAULT_SIDEBAR_WIDTH, SidebarPosition};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_sidebar_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new("Sidebar layout", query, &["sidebar", "explorer"]);
        section.row("Show sidebar", &["visibility"], |label| {
            self.render_sidebar_visibility_row(label, cx)
        });
        section.row("Sidebar position", &["left", "right"], |label| {
            self.render_sidebar_position_row(label, cx)
        });
        section.row("Sidebar width", &["reset width"], |label| {
            self.render_sidebar_width_row(label, cx)
        });
        section.finish(cx.theme().muted_foreground)
    }

    fn render_sidebar_position_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let pos = self.config.sidebar_position;
        self.render_setting_row(
            label,
            "Choose which side of the editor shows the sidebar",
            div()
                .flex()
                .flex_row()
                .gap_1()
                .child(Self::render_pill_choice(
                    "settings-sidebar-left",
                    "Left",
                    pos == SidebarPosition::Left,
                    cx,
                    |this, _, cx| this.set_sidebar_position(SidebarPosition::Left, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-sidebar-right",
                    "Right",
                    pos == SidebarPosition::Right,
                    cx,
                    |this, _, cx| this.set_sidebar_position(SidebarPosition::Right, cx),
                )),
            cx,
        )
    }

    fn render_sidebar_visibility_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let visible = self.config.sidebar_visible;
        self.render_setting_row(
            label,
            crate::actions::shortcut_text("Press {toggle_sidebar} to show or hide the sidebar"),
            Self::render_pill_choice(
                "settings-sidebar-visible",
                if visible { "On" } else { "Off" },
                visible,
                cx,
                |this, _, cx| this.toggle_sidebar(cx),
            ),
            cx,
        )
    }

    fn render_sidebar_width_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let width = self.config.sidebar_width;
        self.render_setting_row(
            label,
            "Drag the sidebar edge to resize it",
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(format!("{width:.0} px")),
                )
                .child(Self::render_step_button(
                    "settings-sidebar-width-reset",
                    "Reset",
                    cx,
                    |this, _, cx| {
                        this.config.set_sidebar_width(DEFAULT_SIDEBAR_WIDTH);
                        this.persist_config_async(cx);
                        cx.notify();
                    },
                )),
            cx,
        )
    }
}
