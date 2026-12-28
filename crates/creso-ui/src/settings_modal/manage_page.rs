//! Settings pages that hold one editor, such as Environments and Workspace Profiles.

use creso_i18n::Key;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme as _, Sizable as _};
use creso_kit::{Context, Entity, ParentElement as _, Render, Styled as _, Window, div};

use super::section::SettingsSection;
use crate::workspace::CresoWorkspace;

pub(super) struct ManagePage {
    /// What the page is about, shown above the editor.
    pub(super) about: Key,
    /// Label of the row a settings search shows instead of the editor.
    pub(super) manage: Key,
    pub(super) id: &'static str,
    pub(super) keywords: &'static [&'static str],
    /// Opens the page from that row.
    pub(super) open: fn(&mut CresoWorkspace, &mut Window, &mut Context<'_, CresoWorkspace>),
}

impl ManagePage {
    /// Adds `editor`, or during a search a row that opens the page.
    pub(super) fn fill<E: Render>(
        &self,
        ws: &CresoWorkspace,
        section: &mut SettingsSection<'_>,
        editor: Option<&Entity<E>>,
        cx: &Context<'_, CresoWorkspace>,
    ) {
        let about = self.about.text();
        if let Some(editor) = editor {
            section.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(about),
            );
            section.child(editor.clone());
            return;
        }
        let open = self.open;
        section.row(self.manage, self.keywords, |label| {
            ws.render_setting_row(
                label,
                about,
                Button::new(self.id)
                    .small()
                    .primary()
                    .label(tr!("settings.shared.manage"))
                    .on_click(cx.listener(move |ws, _, window, cx| open(ws, window, cx))),
                cx,
            )
        });
    }
}
