use super::controls::button_group;
use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;
use creso_core::icon_pack::FolderIconStyle;
use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div, ParentElement};

impl CresoWorkspace {
    pub(super) fn render_settings_icons(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.icons.file_folder_icons"),
            query,
            &["icons"],
        );
        section.row(
            tr_key!("settings.shared.icon_pack"),
            &["file icons"],
            |label| self.render_icon_pack_row(label, cx),
        );
        section.row(
            tr_key!("settings.shared.folder_icons"),
            &["semantic", "folder type"],
            |label| self.render_folder_icons_row(label, cx),
        );
        section.row(
            tr_key!("settings.icons.open_icon_packs_folder"),
            &["icon directory"],
            |label| Self::directory_button("icon-packs", label, cx),
        );
        section.finish(cx.theme().muted_foreground)
    }

    fn render_icon_pack_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let dropdown = Self::choice_menu(
            "settings-icon-pack",
            self.icon_packs.choices(),
            &self.config.icon_pack,
            cx,
            |ws, id, _, cx| {
                ws.config.icon_pack = id;
                ws.persist_config_async(cx);
                cx.notify();
            },
        );
        self.render_setting_row(
            label,
            tr!("settings.icons.file_and_folder_icons"),
            dropdown,
            cx,
        )
    }

    fn render_folder_icons_row(&self, label: &'static str, cx: &Context<'_, Self>) -> Div {
        let mut styles = button_group();
        for (style, id, label) in [
            (
                FolderIconStyle::Uniform,
                "uniform-folders",
                tr!("settings.icons.uniform"),
            ),
            (
                FolderIconStyle::Semantic,
                "semantic-folders",
                tr!("settings.icons.by_folder_type"),
            ),
        ] {
            styles = styles.child(Self::render_pill_choice(
                id,
                label,
                self.config.folder_icon_style == style,
                cx,
                move |ws, _, cx| {
                    ws.config.folder_icon_style = style;
                    ws.persist_config_async(cx);
                    cx.notify();
                },
            ));
        }

        self.render_setting_row(
            label,
            tr!("settings.icons.use_a_single_folder_icon_or"),
            styles,
            cx,
        )
    }
}
