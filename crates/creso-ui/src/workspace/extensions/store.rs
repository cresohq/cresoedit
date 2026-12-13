mod commands;
pub(crate) use commands::StatusCommand;
mod filter;
mod languages;

use std::sync::Arc;

use creso_extensions::Extension;
use creso_extensions::addons::{
    AddonCommand, AddonError, AddonKind, AddonManifest, AddonRuntime, AddonStore, COLOR_PICKER,
    EditorAccess, Incompatibility, InstalledAddon, Inventory, Release, StoreCatalog,
};
use creso_extensions::color_api::ColorProvider;
use creso_extensions::image_api::{ImageTool, RasterFormat};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{
    AppContext, Context, Div, Entity, IntoElement, ParentElement, PathPromptOptions, Styled,
    Subscription, Window, div,
};

use super::super::CresoWorkspace;
use super::panel::{NATIVE_EXTENSION_PERMISSIONS, extension_row, message};
use filter::{matches_query, matches_type};

/// Whether the add-on store is being changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Idle,
    /// A change or load runs; `reload_after` when another reload was asked for meanwhile.
    Running {
        reload_after: bool,
    },
}

pub(super) struct Addons {
    buttons: Arc<[StatusCommand]>,
    inventory: Option<Inventory>,
    bundled_color_picker: Option<AddonManifest>,
    generation: u64,
    catalog: Option<Arc<StoreCatalog>>,
    checked_catalog: bool,
    checking_catalog: bool,
    change: Change,
    /// Inventory revision of all windows this window has read (see `broadcast`).
    seen_revision: u64,
    local_error: Option<String>,
    catalog_error: Option<String>,
    search: Entity<InputState>,
    _search_sub: Subscription,
}

impl Addons {
    pub(super) const fn seen_revision(&self) -> u64 {
        self.seen_revision
    }

    pub(super) const fn set_seen_revision(&mut self, revision: u64) {
        self.seen_revision = revision;
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search extensions…"));
        let search_sub = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            inventory: None,
            buttons: Arc::default(),
            bundled_color_picker: AddonStore::bundled_color_picker().ok(),
            generation: 0,
            catalog: None,
            checked_catalog: false,
            checking_catalog: false,
            change: Change::Idle,
            seen_revision: 0,
            local_error: None,
            catalog_error: None,
            search,
            _search_sub: search_sub,
        }
    }

    pub(super) const fn inventory_pending(&self) -> bool {
        self.inventory.is_none() && self.local_error.is_none()
    }

    pub(super) fn installed(&self) -> &[InstalledAddon] {
        self.inventory
            .as_ref()
            .map_or(&[], |inventory| &inventory.installed)
    }

    pub(super) fn find(&self, id: &str) -> Option<&InstalledAddon> {
        self.installed()
            .iter()
            .find(|addon| addon.manifest.id == id)
    }

    pub(super) fn document_providers(&self) -> impl Iterator<Item = &Extension> {
        self.installed()
            .iter()
            .filter_map(|addon| match addon.runtime.as_ref()? {
                AddonRuntime::DocumentProvider(extension) => Some(extension),
                AddonRuntime::Extension(runtime) => runtime.sidebar(),
                _ => None,
            })
    }

    fn releases(&self) -> &[Release] {
        self.catalog
            .as_ref()
            .map_or(&[], |catalog| catalog.releases())
    }

    fn release(&self, id: &str) -> Option<&Release> {
        let releases = self
            .releases()
            .iter()
            .filter(|release| release.manifest.id == id);
        releases
            .clone()
            .find(|release| release.manifest.compatible())
            .or_else(|| releases.into_iter().next())
    }
}

impl CresoWorkspace {
    pub(super) fn load_addons(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.update_addons(window, cx, false, |_| Ok(()));
    }

    /// Runs `operation` on the store, then tells the other windows to reload.
    fn change_addons(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
        operation: impl FnOnce(&AddonStore) -> Result<(), AddonError> + Send + 'static,
    ) {
        self.update_addons(window, cx, true, operation);
    }

    fn update_addons(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
        announce: bool,
        operation: impl FnOnce(&AddonStore) -> Result<(), AddonError> + Send + 'static,
    ) {
        let state = &mut self.extensions.addons;
        if let Change::Running { reload_after } = &mut state.change {
            // A reload asked for meanwhile runs once the current change is done, so a change
            // another window made is never missed.
            *reload_after |= !announce;
            return;
        }
        state.change = Change::Running {
            reload_after: false,
        };
        state.local_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = AddonStore::for_user()?;
                    operation(&store)?;
                    store.inventory()
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let color_picker_was_enabled = ws.color_picker_enabled();
                let state = &mut ws.extensions.addons;
                let reload_after = matches!(state.change, Change::Running { reload_after: true });
                state.change = Change::Idle;
                match result {
                    Ok(inventory) => {
                        if announce {
                            state.seen_revision = super::broadcast::announce(cx);
                        }
                        state.buttons = commands::status_commands(&inventory.installed);
                        state.inventory = Some(inventory);
                        state.generation = state.generation.wrapping_add(1);
                        for viewer in ws.image_viewers.values_mut() {
                            viewer.edit = None;
                        }
                    }
                    Err(error) => state.local_error = Some(error.to_string()),
                }
                // Without an inventory, PDF tabs show the install prompt instead of waiting.
                ws.sync_pdf_tool(cx);
                if color_picker_was_enabled || ws.color_picker_enabled() {
                    ws.refresh_all_color_previews(window, cx);
                }
                super::views::rebuild_extension_views(ws, cx);
                super::custom_editors::rebuild(ws, cx);
                crate::workspace::custom_editor::text_tabs::refresh(ws, window, cx);
                crate::workspace::custom_editor::binary::open_awaiting_inventory(ws, window, cx);
                if ws.sidebar_tab == super::SidebarTab::Extension
                    && !ws.extensions.has_active_panel()
                {
                    ws.open_extensions_manager(window, cx);
                }
                if !ws.color_picker_enabled()
                    && matches!(
                        ws.modal.active,
                        Some(crate::modals::ActiveModal::ColorPicker { .. })
                    )
                {
                    ws.dismiss_modal(window, cx);
                }
                if reload_after {
                    ws.load_addons(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn refresh_addon_catalog_if_needed(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.extensions.addons.checked_catalog {
            self.refresh_addon_catalog(window, cx);
        }
    }

    pub(super) fn refresh_addon_catalog(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let state = &mut self.extensions.addons;
        if state.checking_catalog {
            return;
        }
        state.checked_catalog = true;
        state.checking_catalog = true;
        state.catalog_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { StoreCatalog::fetch() })
                .await;
            let _ = this.update(cx, |ws, cx| {
                let state = &mut ws.extensions.addons;
                state.checking_catalog = false;
                match result {
                    Ok(catalog) => state.catalog = Some(Arc::new(catalog)),
                    Err(error) => state.catalog_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_addon(window: &Window, cx: &Context<'_, Self>, trusted_native: bool) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if trusted_native {
                "Install trusted executable ZIP (runs with your user permissions)".into()
            } else {
                "Install CresoEdit add-on ZIP".into()
            }),
        });
        cx.spawn_in(window, async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |ws, window, cx| {
                        ws.change_addons(window, cx, move |store| {
                            if trusted_native {
                                store.install_trusted_local(&path)
                            } else {
                                store.install_local(&path)
                            }
                        });
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |ws, cx| {
                    ws.extensions.addons.local_error = Some(error.to_string());
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    pub(crate) fn color_picker_enabled(&self) -> bool {
        self.color_provider().is_some()
    }

    pub(crate) fn color_provider(&self) -> Option<&ColorProvider> {
        let addon = self.extensions.addons.find(COLOR_PICKER)?;
        let Some(AddonRuntime::ColorPicker(provider)) = addon.runtime.as_ref() else {
            return None;
        };
        Some(provider)
    }

    pub(crate) fn image_actions(
        &self,
        format: RasterFormat,
    ) -> impl Iterator<Item = (&ImageTool, &AddonCommand)> {
        self.extensions
            .addons
            .installed()
            .iter()
            .flat_map(move |addon| {
                let tool = match &addon.runtime {
                    Some(AddonRuntime::ImageTool(tool))
                        if addon.manifest.image_formats.contains(&format) =>
                    {
                        Some(tool)
                    }
                    _ => None,
                };
                tool.into_iter().flat_map(|tool| {
                    addon
                        .manifest
                        .commands
                        .iter()
                        .map(move |command| (tool, command))
                })
            })
    }

    pub(crate) const fn addon_generation(&self) -> u64 {
        self.extensions.addons.generation
    }

    pub(crate) fn addon_buttons(&self) -> Arc<[StatusCommand]> {
        Arc::clone(&self.extensions.addons.buttons)
    }

    #[cfg(test)]
    pub(crate) fn show_addon_button_for_perf(&mut self, cx: &mut Context<'_, Self>) {
        self.extensions.addons.buttons = Arc::from([StatusCommand {
            addon: "example.text-tools".into(),
            command: "count".into(),
            label: "Count words".into(),
            tooltip: "Text Tools: Count Selected Words".into(),
        }]);
        cx.notify();
    }

    pub(crate) fn matching_addon_commands(&self, query: &str) -> Vec<(String, String, String)> {
        let filter = query.trim_start().trim_start_matches('>').to_lowercase();
        self.extensions
            .addons
            .installed()
            .iter()
            .filter(|addon| addon.enabled && addon.manifest.kind != AddonKind::ImageTool)
            .flat_map(|addon| {
                let filter = &filter;
                addon.manifest.commands.iter().filter_map(move |command| {
                    let label = format!("{}: {}", addon.manifest.name, command.label);
                    matches_query(filter, &[&label, &addon.manifest.id])
                        .then(|| (addon.manifest.id.clone(), command.id.clone(), label))
                })
            })
            .collect()
    }

    pub(crate) fn run_addon_command(
        &mut self,
        addon_id: &str,
        command: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        commands::run(self, addon_id, command, window, cx);
    }

    pub(super) fn render_addons(&self, filter: &str, cx: &Context<'_, Self>) -> (Div, bool) {
        let state = &self.extensions.addons;
        let mut content = div().flex().flex_col().gap_2();
        content = content.children(
            Self::addon_status_messages(state)
                .into_iter()
                .map(|text| message(text, cx)),
        );
        let mut rendered = false;
        if let Some(bundled) = &state.bundled_color_picker {
            let installed = state.find(COLOR_PICKER);
            let release = state.release(COLOR_PICKER);
            let manifest = installed.map_or(bundled, |addon| &addon.manifest);
            if matches_type(
                filter,
                "extension",
                &[&manifest.name, &manifest.id, &manifest.description],
            ) {
                content = content.child(self.render_addon(manifest, installed, release, cx));
                rendered = true;
            }
        }
        for installed in state
            .installed()
            .iter()
            .filter(|addon| addon.manifest.id != COLOR_PICKER)
        {
            let manifest = &installed.manifest;
            if matches_type(
                filter,
                "extension",
                &[&manifest.name, &manifest.id, &manifest.description],
            ) {
                content = content.child(self.render_addon(
                    manifest,
                    Some(installed),
                    state.release(&manifest.id),
                    cx,
                ));
                rendered = true;
            }
        }
        let mut previous_id = "";
        for release in state.releases() {
            let id = &release.manifest.id;
            if release.manifest.kind == AddonKind::Language
                || id == previous_id
                || id == COLOR_PICKER
                || state.find(id).is_some()
            {
                continue;
            }
            previous_id = id;
            let release = state.release(id).unwrap_or(release);
            let manifest = &release.manifest;
            if matches_type(
                filter,
                "extension",
                &[&manifest.name, &manifest.id, &manifest.description],
            ) {
                content = content.child(self.render_addon(manifest, None, Some(release), cx));
                rendered = true;
            }
        }
        (content, rendered)
    }

    pub(crate) fn open_language_extensions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.open_filtered_extensions("type:language", window, cx);
    }

    /// Shows the Extensions view with `filter` in its search field.
    pub(crate) fn open_filtered_extensions(
        &mut self,
        filter: &'static str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.dismiss_modal(window, cx);
        self.config.sidebar_visible = true;
        self.open_extensions_manager(window, cx);
        let search = &self.extensions.addons.search;
        search.update(cx, |input, cx| input.set_value(filter, window, cx));
    }

    fn addon_status_messages(state: &Addons) -> Vec<&str> {
        let mut messages: Vec<_> = state
            .local_error
            .iter()
            .chain(&state.catalog_error)
            .chain(
                state
                    .inventory
                    .iter()
                    .flat_map(|inventory| &inventory.errors),
            )
            .map(String::as_str)
            .collect();
        if state.change != Change::Idle {
            messages.push("Checking extensions…");
        }
        if state.checking_catalog {
            messages.push("Loading the online catalog…");
        }
        messages
    }

    pub(super) fn render_addon_search(&self) -> Input {
        Input::new(&self.extensions.addons.search)
    }

    pub(super) fn addon_filter(&self, cx: &Context<'_, Self>) -> String {
        self.extensions
            .addons
            .search
            .read(cx)
            .value()
            .to_lowercase()
    }

    pub(super) fn native_addon_matches(&self, name: &str, id: &str, filter: &str) -> bool {
        let addons = &self.extensions.addons;
        !((id == COLOR_PICKER && addons.bundled_color_picker.is_some())
            || addons.find(id).is_some()
            || addons.release(id).is_some())
            && matches_type(filter, "extension", &[name, id])
    }

    fn render_addon(
        &self,
        manifest: &AddonManifest,
        installed: Option<&InstalledAddon>,
        release: Option<&Release>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let busy = self.extensions.addons.change != Change::Idle;
        let extension =
            if manifest.kind == AddonKind::DocumentProvider || manifest.document_search.is_some() {
                self.extensions.find_extension(&manifest.id).cloned()
            } else {
                None
            };
        let is_installed = installed.is_some() || extension.is_some();
        let uses_unmanaged_package = installed.is_none() && extension.is_some();
        let id = manifest.id.clone();
        let mut actions = div().flex().flex_wrap().items_center().gap_1();
        let remote = release.filter(|release| {
            release.manifest.compatible()
                && installed
                    .is_none_or(|current| release.manifest.version > current.manifest.version)
        });
        let offered = remote.map_or(manifest, |release| &release.manifest);
        let mut details = Self::render_addon_details(manifest, offered, uses_unmanaged_package, cx);
        if let Some(release) = remote {
            let release = release.clone();
            actions = actions.child(
                Button::new(format!("addon-install-{id}"))
                    .small()
                    .label(if is_installed { "Update" } else { "Install" })
                    .disabled(busy)
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        if let Some(catalog) = &ws.extensions.addons.catalog {
                            let catalog = Arc::clone(catalog);
                            let release = release.clone();
                            ws.change_addons(window, cx, move |store| {
                                store.install(&catalog, &release)
                            });
                        }
                    })),
            );
        } else if installed.is_none()
            && id == COLOR_PICKER
            && self
                .extensions
                .addons
                .inventory
                .as_ref()
                .is_some_and(|inventory| inventory.bundled_color_available)
        {
            actions = actions.child(
                Button::new("addon-restore-color-picker")
                    .small()
                    .label("Install")
                    .disabled(busy)
                    .on_click(cx.listener(|ws, _, window, cx| {
                        ws.change_addons(window, cx, AddonStore::restore_color_picker);
                    })),
            );
        } else if !is_installed {
            let status = release
                .and_then(|release| release.manifest.incompatibility())
                .map_or("Available as a standalone ZIP.", Incompatibility::message);
            details = details.child(message(status, cx));
        }
        if let Some(addon) = installed {
            actions = actions.child(Self::render_addon_manage_menu(
                &id,
                !addon.enabled,
                busy,
                cx,
            ));
        }

        if let Some(extension) = extension {
            actions = actions.child(
                Button::new(format!("extension-open-{}", manifest.id))
                    .small()
                    .label("Open")
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.select_extension(&extension, window, cx);
                    })),
            );
        }
        let inactive = installed.and_then(|addon| addon.inactive.as_deref());
        details = details.children(inactive.map(|reason| message(reason, cx)));
        let status = if installed.is_some_and(|addon| !addon.enabled) {
            Some("Disabled")
        } else if inactive.is_some() {
            Some("Inactive")
        } else {
            is_installed.then_some("Installed")
        };
        extension_row(manifest.name.clone(), status, details, actions, cx)
    }

    fn render_addon_manage_menu(
        id: &str,
        enable: bool,
        busy: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let id = id.to_owned();
        Button::new(format!("addon-actions-{id}"))
            .xsmall()
            .ghost()
            .label("···")
            .tooltip("Manage extension")
            .disabled(busy)
            .dropdown_menu(move |menu, _, _| {
                let toggle_id = id.clone();
                let remove_id = id.clone();
                let toggle_workspace = workspace.clone();
                let remove_workspace = workspace.clone();
                menu.item(
                    PopupMenuItem::new(if enable { "Enable" } else { "Disable" }).on_click(
                        move |_, window, cx| {
                            let id = toggle_id.clone();
                            let _ = toggle_workspace.update(cx, |ws, cx| {
                                ws.change_addons(window, cx, move |store| {
                                    store.set_enabled(&id, enable)
                                });
                            });
                        },
                    ),
                )
                .item(PopupMenuItem::new("Remove").on_click(move |_, window, cx| {
                    let id = remove_id.clone();
                    let _ = remove_workspace.update(cx, |ws, cx| {
                        ws.change_addons(window, cx, move |store| store.remove(&id));
                    });
                }))
            })
    }

    fn render_addon_details(
        manifest: &AddonManifest,
        offered: &AddonManifest,
        uses_unmanaged_package: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let version = if uses_unmanaged_package {
            format!("{} · Catalog version {}", manifest.id, manifest.version)
        } else {
            format!("{} · {}", manifest.id, manifest.version)
        };
        let mut row = div()
            .flex()
            .flex_col()
            .child(message(&manifest.description, cx))
            .child(message(&version, cx));
        match offered.maximum_access() {
            EditorAccess::None => {}
            EditorAccess::ReadSelection => {
                row = row.child(message("Reads the selection when run.", cx));
            }
            EditorAccess::EditSelection => {
                row = row.child(message("Reads and edits the selection when run.", cx));
            }
        }
        if offered.kind.is_native() {
            row = row.child(message(NATIVE_EXTENSION_PERMISSIONS, cx));
        }
        row
    }
}
