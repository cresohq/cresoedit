use std::ops::Range;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_core::language_addons::{ADDONS, AddonSpec};
use creso_extensions::Extension;
use creso_extensions::addons::{
    AddonCommand, AddonError, AddonKind, AddonManifest, AddonRuntime, AddonStore, COLOR_PICKER,
    EditorAccess, InstalledAddon, Inventory, Release, StoreCatalog,
};
use creso_extensions::color_api::ColorProvider;
use creso_extensions::editor_api::{CommandEffect, CommandRequest};
use creso_extensions::image_api::{ImageTool, RasterFormat};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::{
    AppContext, Context, Div, Entity, EntityId, IntoElement, ParentElement, PathPromptOptions,
    SharedString, Styled, Subscription, Window, div,
};

use crate::language_addons::{AddonState, LanguageAddons};

use super::super::CresoWorkspace;
use super::panel::{NATIVE_EXTENSION_PERMISSIONS, extension_row, message};

const MAX_SELECTION_BYTES: usize = 32 * 1024;

struct CommandSelection {
    doc_id: DocumentId,
    editor_id: EntityId,
    revision: u64,
    range: Range<usize>,
    text: String,
    language: &'static str,
}

pub(super) struct Addons {
    inventory: Option<Inventory>,
    bundled_color_picker: Option<AddonManifest>,
    generation: u64,
    catalog: Option<Arc<StoreCatalog>>,
    checked_catalog: bool,
    checking_catalog: bool,
    changing: bool,
    local_error: Option<String>,
    catalog_error: Option<String>,
    search: Entity<InputState>,
    _search_sub: Subscription,
}

impl Addons {
    pub(super) fn new(window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search extensions…"));
        let search_sub = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            inventory: None,
            bundled_color_picker: AddonStore::bundled_color_picker().ok(),
            generation: 0,
            catalog: None,
            checked_catalog: false,
            checking_catalog: false,
            changing: false,
            local_error: None,
            catalog_error: None,
            search,
            _search_sub: search_sub,
        }
    }

    fn installed(&self) -> &[InstalledAddon] {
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
        self.change_addons(window, cx, |_| Ok(()));
    }

    fn change_addons(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
        operation: impl FnOnce(&AddonStore) -> Result<(), AddonError> + Send + 'static,
    ) {
        let state = &mut self.extensions.addons;
        if state.changing {
            return;
        }
        state.changing = true;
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
                state.changing = false;
                match result {
                    Ok(inventory) => {
                        state.inventory = Some(inventory);
                        state.generation = state.generation.wrapping_add(1);
                        for viewer in ws.image_viewers.values_mut() {
                            viewer.edit = None;
                        }
                    }
                    Err(error) => state.local_error = Some(error.to_string()),
                }
                if color_picker_was_enabled || ws.color_picker_enabled() {
                    ws.refresh_all_color_previews(window, cx);
                }
                if ws.sidebar_tab == super::SidebarTab::Extension
                    && ws.extensions.active_extension().is_none()
                {
                    ws.open_extensions_manager(window, cx);
                }
                if !ws.color_picker_enabled()
                    && matches!(
                        ws.active_modal,
                        Some(crate::modals::ActiveModal::ColorPicker { .. })
                    )
                {
                    ws.dismiss_modal(window, cx);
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
        match addon.runtime.as_ref()? {
            AddonRuntime::ColorPicker(provider) => Some(provider),
            AddonRuntime::Editor(_)
            | AddonRuntime::DocumentProvider(_)
            | AddonRuntime::ImageTool(_) => None,
        }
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
        self.dismiss_modal(window, cx);
        let addons = &self.extensions.addons;
        let Some(addon) = addons.find(addon_id).filter(|addon| {
            addon.enabled
                && addon
                    .manifest
                    .commands
                    .iter()
                    .any(|entry| entry.id == command)
        }) else {
            return;
        };
        if addon.manifest.kind == AddonKind::ColorPicker {
            if let Some(doc_id) = self.active_focused_doc_id() {
                self.open_color_picker_at_cursor(doc_id, window, cx);
            }
            return;
        }
        let Some(AddonRuntime::Editor(plugin)) = addon.runtime.clone() else {
            return;
        };
        let access = addon.manifest.editor_access;
        let selection = match self.capture_addon_selection(access, cx) {
            Ok(selection) => selection,
            Err(message) => {
                self.set_info(message);
                cx.notify();
                return;
            }
        };
        let generation = addons.generation;
        cx.spawn_in(window, async move |this, cx| {
            let (result, selection) = cx
                .background_executor()
                .spawn(async move {
                    let result = plugin.run(&CommandRequest {
                        command: &command,
                        language: selection.as_ref().map(|context| context.language),
                        selection: selection.as_ref().map(|context| context.text.as_str()),
                    });
                    (result, selection)
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.extensions.addons.generation == generation {
                    match result {
                        Ok(effect) => ws.apply_addon_effect(effect, access, selection, window, cx),
                        Err(error) => ws.set_error(crate::user_error::user_message(
                            crate::user_error::ErrorDomain::Extension,
                            &error,
                        )),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn capture_addon_selection(
        &self,
        access: EditorAccess,
        cx: &Context<'_, Self>,
    ) -> Result<Option<CommandSelection>, &'static str> {
        if access == EditorAccess::None {
            return Ok(None);
        }
        let doc_id = self
            .active_focused_doc_id()
            .ok_or("Open an editor to run this add-on command")?;
        let (slot, document) = self
            .editors
            .get(&doc_id)
            .zip(self.tabs.document(doc_id))
            .ok_or("Open an editor to run this add-on command")?;
        let editor = slot.state.read(cx);
        let range = editor.selected_range();
        if range.len() > MAX_SELECTION_BYTES {
            return Err("Select less text to run this add-on command");
        }
        Ok(Some(CommandSelection {
            doc_id,
            editor_id: slot.state.entity_id(),
            revision: slot.revision,
            range,
            text: editor.selected_text().to_string(),
            language: document.language().syntax_key(),
        }))
    }

    fn apply_addon_effect(
        &mut self,
        effect: CommandEffect,
        access: EditorAccess,
        selection: Option<CommandSelection>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match effect {
            CommandEffect::None => {}
            CommandEffect::Message { text } => self.set_info(text),
            CommandEffect::ReplaceSelection { text } => {
                let Some(selection) = selection.filter(|_| access == EditorAccess::EditSelection)
                else {
                    self.set_error("This add-on does not have permission to edit the selection");
                    return;
                };
                let Some(slot) = self.editors.get(&selection.doc_id).filter(|slot| {
                    slot.revision == selection.revision
                        && slot.state.entity_id() == selection.editor_id
                }) else {
                    self.set_info("The document changed while the add-on was running");
                    return;
                };
                slot.state.update(cx, |editor, cx| {
                    editor.set_selected_range(selection.range, cx);
                    editor.replace(SharedString::from(text), window, cx);
                });
            }
        }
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

    pub(super) fn render_language_extensions(
        &self,
        filter: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let catalog = self.extensions.addons.catalog.as_ref();
        let mut matches = ADDONS
            .iter()
            .filter(|spec| {
                let manifest = catalog
                    .and_then(|catalog| catalog.language_release(spec.id))
                    .map(|release| &release.manifest);
                matches_type(
                    filter,
                    "language",
                    &[
                        spec.name,
                        spec.id,
                        spec.file_types,
                        manifest.map_or("Syntax highlighting", |manifest| &manifest.description),
                    ],
                )
            })
            .peekable();
        matches.peek()?;
        let mut list = div().flex().flex_col().gap_2();
        if filter == "type:language" {
            list = list.child(
                Button::new("extensions-install-all-languages")
                    .small()
                    .label("Install all languages")
                    .disabled(!cx.global::<LanguageAddons>().can_install_all())
                    .on_click(|_, _, cx| LanguageAddons::install_all(cx)),
            );
        }
        Some(list.children(matches.map(|spec| self.render_language_extension(spec, cx))))
    }

    fn render_language_extension(&self, spec: &'static AddonSpec, cx: &Context<'_, Self>) -> Div {
        let status = cx.global::<LanguageAddons>().status(spec.id);
        let mut row = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(spec.name),
            )
            .child(message(&format!("Language · {}", spec.file_types), cx));
        let mut actions = div().flex().flex_wrap().gap_1();
        if status.can_install() {
            actions = actions.child(
                Button::new(format!("extension-install-language-{}", spec.id))
                    .small()
                    .label(if matches!(status, AddonState::Failed(_)) {
                        "Retry"
                    } else {
                        "Install"
                    })
                    .on_click(move |_, _, cx| LanguageAddons::install(spec, cx)),
            );
        }
        match status {
            AddonState::Installed {
                version,
                operation_error,
            } => {
                row = row.child(message(&format!("Installed · {version}"), cx));
                if let Some(error) = operation_error {
                    row = row.child(message(error, cx));
                }
                if let Some((catalog, release)) = self.language_update(spec, version) {
                    actions = actions.child(
                        Button::new(format!("extension-update-language-{}", spec.id))
                            .small()
                            .label("Update")
                            .on_click(move |_, _, cx| {
                                LanguageAddons::update(
                                    spec,
                                    Arc::clone(&catalog),
                                    release.clone(),
                                    cx,
                                );
                            }),
                    );
                }
                actions = actions.child(
                    Button::new(format!("extension-remove-language-{}", spec.id))
                        .small()
                        .label("Remove")
                        .on_click(move |_, _, cx| LanguageAddons::remove(spec, cx)),
                );
            }
            AddonState::Loading => row = row.child(message("Checking…", cx)),
            AddonState::Installing => row = row.child(message("Installing…", cx)),
            AddonState::Updating(_) => row = row.child(message("Updating…", cx)),
            AddonState::Removing(_) => row = row.child(message("Removing…", cx)),
            AddonState::Failed(error) => row = row.child(message(error, cx)),
            AddonState::Available => {}
        }
        row.child(actions)
    }

    fn language_update(
        &self,
        spec: &AddonSpec,
        version: &str,
    ) -> Option<(Arc<StoreCatalog>, Release)> {
        let catalog = self.extensions.addons.catalog.as_ref()?;
        let release = catalog.language_release(spec.id)?;
        (release.manifest.version > version.parse().ok()?)
            .then(|| (Arc::clone(catalog), release.clone()))
    }

    pub(crate) fn open_language_extensions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.dismiss_modal(window, cx);
        self.config.sidebar_visible = true;
        self.open_extensions_manager(window, cx);
        self.extensions
            .addons
            .search
            .update(cx, |input, cx| input.set_value("type:language", window, cx));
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
        if state.changing {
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
        let busy = self.extensions.addons.changing;
        let extension = if manifest.kind == AddonKind::DocumentProvider {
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
            let status = if release.is_some() {
                "Requires a different platform or add-on API."
            } else {
                "Available as a standalone ZIP."
            };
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
        let status = if installed.is_some_and(|addon| !addon.enabled) {
            Some("Disabled")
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
        match offered.editor_access {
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

fn matches_query(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        fields
            .iter()
            .any(|field| field.to_lowercase().contains(word))
    })
}

fn matches_type(query: &str, kind: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        word.strip_prefix("type:")
            .map_or_else(|| matches_query(word, fields), |filter| filter == kind)
    })
}

#[cfg(test)]
mod tests {
    use super::matches_type;

    #[test]
    fn filters_extension_types_and_matches_file_endings() {
        assert!(matches_type(
            "type:language .py",
            "language",
            &["Python", ".py, .pyi"]
        ));
        assert!(!matches_type(
            "type:extension python",
            "language",
            &["Python"]
        ));
        assert!(matches_type(
            "type:extension color",
            "extension",
            &["Color Picker"]
        ));
        assert!(!matches_type(
            "type:language wrong",
            "language",
            &["Python"]
        ));
    }
}
