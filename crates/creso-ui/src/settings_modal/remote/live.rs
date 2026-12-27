//! Settings → Remote → Live: whether paired devices may add projects, and where new ones go.

use std::path::PathBuf;

use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::{Context, Div, IntoElement, PathPromptOptions, SharedString, Window};
use tracing::warn;

use crate::home_path::compact_home_path;
use crate::settings_modal::section::SettingsSection;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(super) fn render_remote_live_section(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let mut section = SettingsSection::new(
            tr_key!("settings.remote.live"),
            query,
            &["voice", "phone app", "conversation", "projects"],
        );
        section.row(
            tr_key!("settings.remote.let_paired_devices_add_projects"),
            &["create project", "new project", "security"],
            |label| {
                self.render_setting_row(
                    label,
                    tr!("settings.remote.in_a_live_conversation_make_saved"),
                    Self::render_switch(
                        "settings-remote-live-projects",
                        label,
                        self.config.remote.live_project_changes,
                        cx,
                        Self::toggle_live_project_changes,
                    ),
                    cx,
                )
            },
        );
        if self.config.remote.live_project_changes || !section.query().is_empty() {
            section.row(
                tr_key!("settings.remote.folder_for_new_projects"),
                &["directory", "create project"],
                |label| {
                    let folder = &self.config.remote.live_projects_folder;
                    let about = if folder.as_os_str().is_empty() {
                        String::from(tr!("settings.remote.no_folder_chosen"))
                    } else {
                        compact_home_path(folder)
                    };
                    let choose = Button::new("settings-remote-live-folder")
                        .small()
                        .label(tr!("settings.remote.choose_folder"))
                        .on_click(cx.listener(|_, _, _, cx| Self::choose_live_folder(cx)))
                        .into_any_element();
                    self.render_setting_row(label, about, choose, cx)
                },
            );
        }
        section.finish(cx.theme().muted_foreground)
    }

    fn toggle_live_project_changes(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.remote.live_project_changes = !self.config.remote.live_project_changes;
        self.persist_config_async(cx);
        cx.notify();
    }

    fn set_live_folder(&mut self, folder: PathBuf, cx: &mut Context<'_, Self>) {
        self.config.remote.live_projects_folder = folder;
        self.persist_config_async(cx);
        cx.notify();
    }

    fn choose_live_folder(cx: &Context<'_, Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(tr!("settings.remote.choose_folder"))),
        });
        cx.spawn(async move |weak, cx| {
            let chosen = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(err)) => {
                    warn!(?err, "Native folder dialog for Live projects failed");
                    None
                }
            };
            if let Some(folder) = chosen {
                let _ = weak.update(cx, |this, cx| this.set_live_folder(folder, cx));
            }
        })
        .detach();
    }
}
