use super::controls::button_group;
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
        let mut section = SettingsSection::new(
            tr_key!("settings.sidebar.sidebar_layout"),
            query,
            &["sidebar", "explorer"],
        );
        section.row(
            tr_key!("settings.shared.show_sidebar"),
            &["visibility"],
            |label| self.render_sidebar_visibility_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.sidebar_position"),
            &["left", "right"],
            |label| self.render_sidebar_position_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.sidebar_width"),
            &["reset width"],
            |label| self.render_sidebar_width_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.animate_file_drags"),
            &["drag", "animation", "motion", "files"],
            |label| self.render_animate_file_drags_row(label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_sidebar_position_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let pos = self.config.sidebar_position;
        self.render_setting_row(
            label,
            tr!("settings.sidebar.choose_which_side_of_the_editor"),
            button_group()
                .child(Self::render_pill_choice(
                    "settings-sidebar-left",
                    tr!("settings.sidebar.left"),
                    pos == SidebarPosition::Left,
                    cx,
                    |this, _, cx| this.set_sidebar_position(SidebarPosition::Left, cx),
                ))
                .child(Self::render_pill_choice(
                    "settings-sidebar-right",
                    tr!("settings.sidebar.right"),
                    pos == SidebarPosition::Right,
                    cx,
                    |this, _, cx| this.set_sidebar_position(SidebarPosition::Right, cx),
                )),
            cx,
        )
    }

    fn render_animate_file_drags_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let animate = self.config.explorer_animate_drags;
        self.render_setting_row(
            label,
            tr!("settings.sidebar.slide_dragged_explorer_files_from"),
            Self::render_switch(
                "settings-explorer-animate-drags",
                label,
                animate,
                cx,
                |this, _, cx| {
                    this.config.explorer_animate_drags = !this.config.explorer_animate_drags;
                    this.persist_config_async(cx);
                    cx.notify();
                },
            ),
            cx,
        )
    }

    fn render_sidebar_visibility_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let visible = self.config.sidebar_visible;
        self.render_setting_row(
            label,
            crate::actions::shortcut_text(tr_template!(
                "settings.sidebar.press_to_show_or_hide_the"
            )),
            Self::render_switch(
                "settings-sidebar-visible",
                label,
                visible,
                cx,
                Self::toggle_sidebar,
            ),
            cx,
        )
    }

    fn render_sidebar_width_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let width = self.config.sidebar_width;
        self.render_setting_row(
            label,
            tr!("settings.sidebar.drag_the_sidebar_edge_to_resize"),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(div().text_xs().text_color(muted).child(tr!(
                    "settings.sidebar.px",
                    width = format_args!("{width:.0}")
                )))
                .child(Self::render_step_button(
                    "settings-sidebar-width-reset",
                    tr!("common.reset"),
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
