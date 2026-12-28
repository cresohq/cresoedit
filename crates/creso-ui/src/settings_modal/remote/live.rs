//! Settings → Remote → Live: whether paired devices may add projects, and where new ones go.

use std::path::PathBuf;

use crate::path_picker::pick_folder;
use creso_kit::component::{ActiveTheme, Sizable, button::Button};
use creso_kit::{Context, Div, IntoElement, Window};

use crate::home_path::compact_home_path;
use crate::settings_modal::section::SettingsSection;
use crate::workspace::CresoWorkspace;

pub(super) fn render_section(
    ws: &CresoWorkspace,
    query: &str,
    cx: &Context<'_, CresoWorkspace>,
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
            ws.render_toggle_row(
                label,
                tr!("settings.remote.in_a_live_conversation_make_saved"),
                "settings-remote-live-projects",
                ws.config.remote.live_project_changes,
                cx,
                toggle_live_project_changes,
            )
        },
    );
    if ws.config.remote.live_project_changes || !section.query().is_empty() {
        section.row(
            tr_key!("settings.remote.folder_for_new_projects"),
            &["directory", "create project"],
            |label| {
                let folder = &ws.config.remote.live_projects_folder;
                let about = if folder.as_os_str().is_empty() {
                    String::from(tr!("settings.remote.no_folder_chosen"))
                } else {
                    compact_home_path(folder)
                };
                let choose = Button::new("settings-remote-live-folder")
                    .small()
                    .label(tr!("settings.remote.choose_folder"))
                    .on_click(cx.listener(|_, _, _, cx| choose_live_folder(cx)))
                    .into_any_element();
                ws.render_setting_row(label, about, choose, cx)
            },
        );
    }
    section.finish(cx.theme().muted_foreground)
}

fn toggle_live_project_changes(
    ws: &mut CresoWorkspace,
    _: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.config.remote.live_project_changes = !ws.config.remote.live_project_changes;
    ws.persist_config_async(cx);
    cx.notify();
}

fn set_live_folder(ws: &mut CresoWorkspace, folder: PathBuf, cx: &mut Context<'_, CresoWorkspace>) {
    ws.config.remote.live_projects_folder = folder;
    ws.persist_config_async(cx);
    cx.notify();
}

fn choose_live_folder(cx: &Context<'_, CresoWorkspace>) {
    let picked = pick_folder(tr!("settings.remote.choose_folder"), cx);
    cx.spawn(async move |weak, cx| {
        if let Ok(Some(folder)) = picked.await {
            let _ = weak.update(cx, |ws, cx| set_live_folder(ws, folder, cx));
        }
    })
    .detach();
}
