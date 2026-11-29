use super::settings_query_matches;
use crate::workspace::CresoWorkspace;
use creso_core::{DEFAULT_SIDEBAR_WIDTH, SidebarPosition};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_sidebar_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let show_position =
            settings_query_matches(query, &["sidebar", "position", "left", "right", "side"]);
        let show_visible = settings_query_matches(
            query,
            &["sidebar", "show sidebar", "visible", "width", "explorer"],
        );
        let show_confirm = settings_query_matches(
            query,
            &[
                "sidebar",
                "confirm",
                "deletion",
                "delete",
                "file deletion",
                "explorer",
            ],
        );

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("SIDEBAR"));
        }
        if show_position {
            section = section.child(self.render_sidebar_position_row(cx));
        }
        if show_visible {
            section = section.child(self.render_sidebar_visibility_row(cx));
        }
        if show_confirm {
            let confirm_delete = self.config.confirm_delete;
            section = section.child(self.render_setting_row(
                "Confirm file deletion",
                "Ask before deleting files in the Explorer (⌘Z can undo)",
                Self::render_pill_choice(
                    "settings-confirm-delete",
                    if confirm_delete { "On" } else { "Off" },
                    confirm_delete,
                    cx,
                    |this, _, cx| this.toggle_confirm_delete(cx),
                ),
                cx,
            ));
        }
        section
    }

    fn render_sidebar_position_row(&self, cx: &Context<'_, Self>) -> Div {
        let pos = self.config.sidebar_position;
        self.render_setting_row(
            "Sidebar position",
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

    fn render_sidebar_visibility_row(&self, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let visible = self.config.sidebar_visible;
        let width = self.config.sidebar_width;
        self.render_setting_row(
            "Show sidebar",
            "Press ⌘B to show or hide the sidebar",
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
                ))
                .child(Self::render_pill_choice(
                    "settings-sidebar-visible",
                    if visible { "On" } else { "Off" },
                    visible,
                    cx,
                    |this, _, cx| this.toggle_sidebar(cx),
                )),
            cx,
        )
    }
}
