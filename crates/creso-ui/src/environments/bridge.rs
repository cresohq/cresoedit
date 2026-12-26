//! Workspace wiring for environments: the status bar menu, Quick Open choices, confirming
//! Production, `.env` import, and opening Settings → Environments.
//!
//! Free functions over [`CresoWorkspace`] so the coordinator does not grow another `impl` file.

use std::path::{Path, PathBuf};

use creso_projects::environments::{import_name_for, parse_dotenv};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, AppContext as _, Context, PathPromptOptions, Pixels, Point, Window};

use super::choices::{EnvironmentChoice, menu_entries};
use super::registry;
use crate::settings_modal::SettingsCategory;
use crate::workspace::CresoWorkspace;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// Runs a choice of the status bar environment menu.
#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(crate) struct ChooseEnvironment {
    pub(crate) choice: EnvironmentChoice,
}

/// Root of the window's project, if one is open.
pub(crate) fn active_root(ws: &CresoWorkspace) -> Option<PathBuf> {
    ws.explorer.tree.as_ref().map(|tree| tree.root_path.clone())
}

/// Reads the environments of the project that just opened (once per session and project).
pub(crate) fn load_project_environments(root: &Path, cx: &mut gpui_kit::App) {
    registry::ensure_loaded(root, cx);
}

/// Opens the environment menu of the status bar at `position`.
pub(crate) fn open_environment_menu(
    ws: &CresoWorkspace,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(project) = active_root(ws).and_then(|root| registry::project(cx, &root)) else {
        return;
    };
    let mut menu = NativeMenu::new();
    for entry in menu_entries(&project.set) {
        menu = match entry {
            Some(entry) => menu.menu_with_check(
                entry.label,
                entry.checked,
                Box::new(ChooseEnvironment {
                    choice: entry.choice,
                }),
            ),
            None => menu.separator(),
        };
    }
    menu.show(position, window, cx);
}

/// `ChooseEnvironment` action handler (status bar menu).
pub(crate) fn on_choose_environment(
    ws: &mut CresoWorkspace,
    action: &ChooseEnvironment,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    choose(ws, action.choice.clone(), window, cx);
}

/// Runs `choice` from the status bar menu or Quick Open.
pub(crate) fn choose(
    ws: &mut CresoWorkspace,
    choice: EnvironmentChoice,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let Some(root) = active_root(ws) else {
        ws.set_error(tr!("environments.shared.open_a_project_folder_to_use"));
        cx.notify();
        return;
    };
    match choice {
        EnvironmentChoice::Select(id) => request_switch(ws, root, id, window, cx),
        EnvironmentChoice::New => {
            match registry::modify(&root, cx, |set| {
                Ok(set.add(tr!("environments.shared.environment")))
            }) {
                Ok(id) => open_manage(ws, Some(&id), window, cx),
                Err(err) => report(ws, err, cx),
            }
        }
        EnvironmentChoice::ImportDotEnv => import_dotenv(root, window, cx),
        EnvironmentChoice::Manage => open_manage(ws, None, window, cx),
    }
}

/// Switches to `id`, asking first when the target is a production environment.
pub(crate) fn request_switch(
    ws: &mut CresoWorkspace,
    root: PathBuf,
    id: Option<String>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let target = registry::project(cx, &root).and_then(|project| {
        id.as_deref().map(|id| {
            (
                project.set.switch_needs_confirmation(Some(id)),
                project.set.get(id).map(|env| env.name.clone()),
            )
        })
    });
    let Some((true, name)) = target else {
        apply_switch(ws, &root, id.as_deref(), cx);
        return;
    };
    let name = name.unwrap_or_default();
    let answer = crate::modals::ConfirmDialog::new(
        "environment-switch",
        tr!("environments.environments.switch_to", name),
    )
    .detail(tr!(
        "environments.environments.this_looks_like_a_production"
    ))
    .secondary(tr!("common.cancel"))
    .danger(tr!("environments.environments.switch"))
    .open(window, cx);
    cx.spawn_in(window, async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = this.update(cx, |ws, cx| apply_switch(ws, &root, id.as_deref(), cx));
    })
    .detach();
}

fn apply_switch(ws: &mut CresoWorkspace, root: &Path, id: Option<&str>, cx: &mut WorkspaceCx<'_>) {
    let result = registry::modify(root, cx, |set| {
        set.select(id)?;
        Ok(set.active_environment().map(|env| env.name.clone()))
    });
    match result {
        Ok(Some(name)) => ws.set_info(tr!(
            "environments.environments.environment_is_active_for_new",
            name
        )),
        Ok(None) => ws.set_info(tr!(
            "environments.environments.no_environment_new_processes_use_the"
        )),
        Err(err) => ws.set_error(err),
    }
    cx.notify();
}

/// Creates the Settings → Environments editor when that page opens.
pub(crate) fn open_settings_page(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let root = active_root(ws);
    if let Some(root) = &root {
        registry::ensure_loaded(root, cx);
    }
    let workspace = cx.weak_entity();
    if let Some(crate::modals::ActiveModal::Settings(settings)) = &mut ws.modal.active
        && settings.environments.is_none()
    {
        settings.environments =
            Some(cx.new(|cx| super::EnvironmentEditor::new(workspace, root, window, cx)));
    }
}

/// Opens Settings → Environments, editing `select` (or the active environment).
pub(crate) fn open_manage(
    ws: &mut CresoWorkspace,
    select: Option<&str>,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    if !matches!(
        &ws.modal.active,
        Some(crate::modals::ActiveModal::Settings(_))
    ) {
        ws.open_settings_modal(window, cx);
    }
    ws.set_settings_category(SettingsCategory::Environments, window, cx);
    if let Some(crate::modals::ActiveModal::Settings(settings)) = &ws.modal.active
        && let Some(editor) = settings.environments.clone()
    {
        editor.update(cx, |editor, cx| editor.select(select, window, cx));
    }
}

/// Asks for a `.env` file and imports it as a new environment (the file is only read).
pub(crate) fn import_dotenv(root: PathBuf, window: &Window, cx: &WorkspaceCx<'_>) {
    let prompt = if cfg!(target_os = "macos") {
        tr!("environments.environments.import_env_file_shows_hidden_files")
    } else {
        tr!("environments.environments.import_env_file")
    };
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = receiver.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let file_name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let read = cx
            .background_executor()
            .spawn(async move { read_dotenv(&path) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| match read {
            Ok(text) => finish_import(ws, &root, &file_name, &text, window, cx),
            Err(err) => report(
                ws,
                tr!("environments.environments.could_not_read", file_name, err),
                cx,
            ),
        });
    })
    .detach();
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn read_dotenv(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

fn finish_import(
    ws: &mut CresoWorkspace,
    root: &Path,
    file_name: &str,
    text: &str,
    window: &mut Window,
    cx: &mut WorkspaceCx<'_>,
) {
    let import = parse_dotenv(text);
    let count = import.vars.len();
    let skipped = import.issues.len();
    let name = import_name_for(file_name);
    match registry::modify(root, cx, move |set| {
        Ok(set.add_with_vars(&name, import.vars))
    }) {
        Ok(id) => {
            let skipped = match skipped {
                0 => String::new(),
                1 => tr!("environments.environments.n_1_line_skipped").to_owned(),
                n => tr!("environments.environments.lines_skipped", n),
            };
            ws.set_info(tr!(
                "environments.environments.imported_variables_from_the_file_was",
                count,
                file_name,
                skipped
            ));
            open_manage(ws, Some(&id), window, cx);
            cx.notify();
        }
        Err(err) => report(ws, err, cx),
    }
}

fn report(ws: &mut CresoWorkspace, message: String, cx: &mut WorkspaceCx<'_>) {
    ws.set_error(message);
    cx.notify();
}
