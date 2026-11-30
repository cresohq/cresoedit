use super::settings_query_matches;
use crate::workspace::CresoWorkspace;
use creso_core::icon_pack::FolderIconStyle;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Context, Div, ParentElement, Styled, div};

impl CresoWorkspace {
    pub(super) fn render_settings_icons(&self, query: &str, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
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
        let mut styles = div().flex().gap_1();
        for (style, id, label) in [
            (FolderIconStyle::Uniform, "uniform-folders", "Uniform"),
            (
                FolderIconStyle::Semantic,
                "semantic-folders",
                "By folder type",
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

        let show_pack =
            settings_query_matches(query, &["icon", "icons", "icon pack", "file icons", "pack"]);
        let show_folders = settings_query_matches(
            query,
            &["icon", "icons", "folder icons", "folder", "semantic"],
        );

        let mut section = div().flex().flex_col().gap_2();
        if query.is_empty() {
            section = section.child(div().text_xs().text_color(muted).child("ICON PACK"));
        }
        if show_pack {
            section = section
                .child(self.render_setting_row("Icon pack", "File and folder icons", dropdown, cx))
                .child(Self::directory_button(
                    "icon-packs",
                    "Open icon packs folder",
                    cx,
                ));
        }
        if show_folders {
            section = section.child(self.render_setting_row(
                "Folder icons",
                "Use a single folder icon or match icons by folder name",
                styles,
                cx,
            ));
        }
        section
    }
}
