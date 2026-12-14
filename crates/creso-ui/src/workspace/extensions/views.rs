//! Status items and sidebar trees that session extensions fill with data (`ui.views`).
//!
//! Free when unused: without an enabled extension that declares views, nothing here runs. A
//! status view is visible while its conditions hold; a tree view while its sidebar panel is
//! open. Processes start only for visible views and stop when the last one is hidden.

pub(crate) mod model;
pub(crate) mod status_menu;
#[cfg(test)]
mod tests;
pub(crate) mod tree;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use creso_core::DocumentId;
use creso_extensions::addons::AddonRuntime;
use creso_extensions::session::{RefreshSink, SessionRegistry};
use creso_extensions::ui::{self, ViewModel};
use creso_extensions::views::{
    ActiveFile, LiveViews, ProjectContext, RefreshDecision, RefreshGate, ViewKind, WindowContext,
};
use gpui_kit::{Context, Subscription, Task};

use self::model::{ViewKey, ViewState, ViewStatusItem};
use crate::workspace::{CresoWorkspace, SidebarTab};

/// One extension's views and display name.
struct Entry {
    name: String,
    live: Arc<LiveViews>,
}

/// A sidebar switcher button for a tree view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeButton {
    pub(crate) key: ViewKey,
    pub(crate) title: String,
}

pub(crate) struct ExtensionViews {
    registry: Arc<SessionRegistry>,
    entries: Vec<Entry>,
    models: HashMap<ViewKey, ViewState>,
    status: Arc<[ViewStatusItem]>,
    trees: Arc<[TreeButton]>,
    /// The tree view whose panel the sidebar shows when its tab is `Extension`.
    pub(crate) active_tree: Option<ViewKey>,
    /// Tree items whose expansion the user flipped.
    toggled: HashMap<ViewKey, HashSet<String>>,
    gate: RefreshGate,
    /// Bumped on every inventory change; older results are dropped.
    generation: u64,
    /// Receives refresh requests while any extension declares views.
    refresh_loop: Option<Task<()>>,
    /// Follows workspace notifications while any extension declares views.
    observer: Option<Subscription>,
    /// What the last sync saw, compared without allocating on every notification.
    seen: Option<Seen>,
    /// Newest render request per view; older results that arrive later are dropped.
    latest: HashMap<ViewKey, u64>,
    next_request: u64,
}

/// The inputs of a sync, compared on every workspace notification.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    tree_open: bool,
    root: Option<std::path::PathBuf>,
    document: Option<DocumentId>,
    path: Option<std::path::PathBuf>,
    language: Option<&'static str>,
}

impl Default for ExtensionViews {
    fn default() -> Self {
        Self {
            registry: Arc::default(),
            entries: Vec::new(),
            models: HashMap::new(),
            status: Arc::default(),
            trees: Arc::default(),
            active_tree: None,
            toggled: HashMap::new(),
            gate: RefreshGate::new(std::time::Duration::from_millis(ui::MIN_REFRESH_MS)),
            generation: 0,
            refresh_loop: None,
            observer: None,
            seen: None,
            latest: HashMap::new(),
            next_request: 0,
        }
    }
}

impl ExtensionViews {
    /// The sessions of this window's views.
    pub(super) fn registry(&self) -> Arc<SessionRegistry> {
        Arc::clone(&self.registry)
    }

    pub(crate) fn status_items(&self) -> Arc<[ViewStatusItem]> {
        Arc::clone(&self.status)
    }

    pub(crate) fn tree_buttons(&self) -> Arc<[TreeButton]> {
        Arc::clone(&self.trees)
    }

    fn live(&self, extension: &str) -> Option<&Arc<LiveViews>> {
        self.entries
            .iter()
            .find(|entry| entry.live.extension_id() == extension)
            .map(|entry| &entry.live)
    }

    fn stop_all(&mut self) {
        for entry in self.entries.drain(..) {
            entry.live.stop();
            self.registry.stop_extension(entry.live.extension_id());
        }
        self.models.clear();
        // A disabled or removed extension leaves nothing behind; the next sync fills these
        // again from the extensions that are still enabled.
        self.status = Arc::default();
        self.trees = Arc::default();
        self.latest.clear();
        self.gate.reset();
        self.refresh_loop = None;
        self.observer = None;
        self.seen = None;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Status views that apply in `context`, with their titles, hidden ones included.
    fn status_specs(&self, context: &WindowContext) -> Vec<(ViewKey, String)> {
        self.entries
            .iter()
            .flat_map(|entry| {
                entry
                    .live
                    .views()
                    .iter()
                    .filter(|spec| spec.kind == ViewKind::Status && spec.applies(context))
                    .map(|spec| {
                        let key = ViewKey {
                            extension: entry.live.extension_id().to_owned(),
                            view: spec.id.clone(),
                        };
                        (key, spec.title.clone())
                    })
            })
            .collect()
    }

    /// Rebuilds the status items and tree buttons; returns whether they changed.
    fn rebuild(&mut self, context: &WindowContext, hidden: &Hidden) -> bool {
        let mut status = Vec::new();
        let mut trees = Vec::new();
        for entry in &self.entries {
            for spec in entry.live.views() {
                if !spec.applies(context) {
                    continue;
                }
                let key = ViewKey {
                    extension: entry.live.extension_id().to_owned(),
                    view: spec.id.clone(),
                };
                match spec.kind {
                    ViewKind::Status if hidden.contains(&key) => {}
                    ViewKind::Status => status.extend(model::status_item(
                        &key,
                        &entry.name,
                        &spec.title,
                        self.models.get(&key),
                    )),
                    ViewKind::Tree => trees.push(TreeButton {
                        key,
                        title: spec.title.clone(),
                    }),
                }
            }
        }
        let changed = *self.status != *status || *self.trees != *trees;
        if changed {
            self.status = status.into();
            self.trees = trees.into();
        }
        changed
    }
}

impl super::ExtensionSidebar {
    /// Forgets the open document provider when a tree view takes the panel.
    pub(in crate::workspace) fn clear_active_provider(&mut self) {
        self.active = None;
    }

    /// Whether the panel slot shows a document provider or a tree view.
    pub(in crate::workspace) fn has_active_panel(&self) -> bool {
        self.active_extension().is_some() || self.views.active_tree.is_some()
    }
}

/// Status items the user hid in the open project (`extension/view`).
struct Hidden(std::collections::BTreeSet<String>);

impl Hidden {
    fn of(ws: &CresoWorkspace) -> Self {
        Self(
            ws.explorer
                .root_path()
                .and_then(|root| {
                    ws.config
                        .extension_status_hidden
                        .get(root.to_string_lossy().as_ref())
                })
                .cloned()
                .unwrap_or_default(),
        )
    }

    fn contains(&self, key: &ViewKey) -> bool {
        !self.0.is_empty() && self.0.contains(&status_menu::item_key(key))
    }
}

fn tree_open(ws: &CresoWorkspace) -> bool {
    ws.config.sidebar_visible
        && ws.sidebar_tab == SidebarTab::Extension
        && ws.extensions.views.active_tree.is_some()
}

/// Whether nothing a sync depends on changed since the last one. Allocates nothing.
fn unchanged(ws: &CresoWorkspace) -> bool {
    let Some(seen) = &ws.extensions.views.seen else {
        return false;
    };
    seen.tree_open == tree_open(ws)
        && seen.root.as_deref() == ws.explorer.root_path()
        && seen.document == ws.active_focused_doc_id()
        && seen.path.as_deref() == ws.active_focused_document().and_then(|doc| doc.path())
        && seen.language
            == ws
                .active_focused_document()
                .map(|doc| doc.language().syntax_key())
}

fn on_workspace_notify(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    if !unchanged(ws) {
        sync_extension_views(ws, cx);
    }
}

pub(in crate::workspace) fn window_context(ws: &CresoWorkspace) -> WindowContext {
    WindowContext {
        project: ws.explorer.root_path().map(|root| ProjectContext {
            root: root.to_string_lossy().into_owned(),
            remote: creso_ssh::is_remote(root),
        }),
        active_file: ws.active_focused_document().and_then(|doc| {
            Some(ActiveFile {
                path: doc.path()?.to_string_lossy().into_owned(),
                language: doc.language().syntax_key().to_owned(),
            })
        }),
        ..WindowContext::default()
    }
}

/// Replaces the live views after the add-on inventory changed. Starts no process.
pub(in crate::workspace) fn rebuild_extension_views(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let declared: Vec<_> = ws
        .extensions
        .addons
        .installed()
        .iter()
        .filter(|addon| addon.enabled)
        .filter_map(|addon| match &addon.runtime {
            Some(AddonRuntime::Extension(runtime)) if !runtime.views().is_empty() => Some((
                addon.manifest.id.clone(),
                addon.manifest.name.clone(),
                Arc::clone(runtime),
            )),
            _ => None,
        })
        .collect();
    if declared.is_empty() && ws.extensions.views.entries.is_empty() {
        return;
    }
    let views = &mut ws.extensions.views;
    views.stop_all();
    let window_id = ws.window_id.as_u64();
    for (id, name, runtime) in declared {
        match LiveViews::new(
            window_id,
            &id,
            runtime.session_program(),
            runtime.views(),
            runtime.topics(),
            Arc::clone(&views.registry),
        ) {
            Ok(live) => views.entries.push(Entry {
                name,
                live: Arc::new(live),
            }),
            Err(error) => tracing::warn!(addon = %id, %error, "invalid views"),
        }
    }
    if !views.entries.is_empty() {
        let (sender, receiver) = async_channel::bounded::<ViewKey>(64);
        // At most one queued request per view, so a flood never wakes the UI per line.
        let queued: Arc<std::sync::Mutex<HashSet<ViewKey>>> = Arc::default();
        for entry in &views.entries {
            let sender = sender.clone();
            let queued = Arc::clone(&queued);
            let extension = entry.live.extension_id().to_owned();
            entry.live.on_refresh(RefreshSink::new(move |view| {
                let key = ViewKey {
                    extension: extension.clone(),
                    view: view.to_owned(),
                };
                let mut queued = queued
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if queued.insert(key.clone()) && sender.try_send(key.clone()).is_err() {
                    queued.remove(&key);
                }
            }));
        }
        views.observer = Some(cx.observe_self(on_workspace_notify));
        views.refresh_loop = Some(cx.spawn(async move |this, cx| {
            while let Ok(key) = receiver.recv().await {
                queued
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&key);
                let handled = this.update(cx, |ws, cx| {
                    extension_view_refresh_requested(ws, key, cx);
                });
                if handled.is_err() {
                    break;
                }
            }
        }));
    }
    sync_extension_views(ws, cx);
    cx.notify();
}

/// Feeds the current context to every extension with views, shows and hides views, and
/// renders what became visible or received events. A no-op without such extensions.
pub(in crate::workspace) fn sync_extension_views(
    ws: &mut CresoWorkspace,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.extensions.views.entries.is_empty() {
        // Without views nothing applies; only a panel left open needs closing.
        if ws.extensions.views.active_tree.is_some() {
            drop_unavailable_tree(ws, &WindowContext::default(), cx);
        }
        return;
    }
    let context = window_context(ws);
    drop_unavailable_tree(ws, &context, cx);
    let tree_open = tree_open(ws);
    let hidden = Hidden::of(ws);
    let seen = Seen {
        tree_open,
        root: ws.explorer.root_path().map(std::path::Path::to_path_buf),
        document: ws.active_focused_doc_id(),
        path: ws
            .active_focused_document()
            .and_then(|doc| doc.path())
            .map(std::path::Path::to_path_buf),
        language: ws
            .active_focused_document()
            .map(|doc| doc.language().syntax_key()),
    };
    let views = &mut ws.extensions.views;
    views.seen = Some(seen);
    let mut jobs = Vec::new();
    for entry in &views.entries {
        let live = &entry.live;
        live.update_context(&context);
        let mut render = Vec::new();
        for spec in live.views() {
            let key = ViewKey {
                extension: live.extension_id().to_owned(),
                view: spec.id.clone(),
            };
            let visible = spec.applies(&context)
                && match spec.kind {
                    ViewKind::Status => !hidden.contains(&key),
                    ViewKind::Tree => tree_open && views.active_tree.as_ref() == Some(&key),
                };
            if live.set_visible(&spec.id, visible) && visible {
                render.push(spec.id.clone());
            }
        }
        if live.has_pending() {
            // Events may change what every visible view shows.
            render = live
                .views()
                .iter()
                .filter(|spec| live.is_visible(&spec.id))
                .map(|spec| spec.id.clone())
                .collect();
        }
        if !render.is_empty() {
            jobs.push((Arc::clone(live), render));
        }
    }
    if views.rebuild(&context, &hidden) {
        cx.notify();
    }
    for (live, render) in jobs {
        render_extension_views(ws, live, render, cx);
    }
}

/// Closes the open tree panel when its view no longer exists, is no tree, or does not
/// apply here, and falls back to the extension manager.
fn drop_unavailable_tree(
    ws: &mut CresoWorkspace,
    context: &WindowContext,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let views = &ws.extensions.views;
    let Some(key) = &views.active_tree else {
        return;
    };
    let available = views.live(&key.extension).is_some_and(|live| {
        live.views()
            .iter()
            .any(|spec| spec.id == key.view && spec.kind == ViewKind::Tree && spec.applies(context))
    });
    if available {
        return;
    }
    ws.extensions.views.active_tree = None;
    if ws.sidebar_tab == SidebarTab::Extension && !ws.extensions.has_active_panel() {
        ws.sidebar_tab = SidebarTab::Extensions;
    }
    cx.notify();
}

/// Queues a save event for extensions that subscribed, then renders their views.
pub(in crate::workspace) fn extension_views_saved(
    ws: &mut CresoWorkspace,
    path: &std::path::Path,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.extensions.views.entries.is_empty() {
        return;
    }
    let path = path.to_string_lossy();
    for entry in &ws.extensions.views.entries {
        entry.live.saved(&path);
    }
    sync_extension_views(ws, cx);
}

fn extension_view_refresh_requested(
    ws: &mut CresoWorkspace,
    key: ViewKey,
    cx: &Context<'_, CresoWorkspace>,
) {
    let views = &mut ws.extensions.views;
    let Some(live) = views.live(&key.extension).cloned() else {
        return;
    };
    // Hidden views do not render, so an idle extension cannot keep the editor busy.
    if !live.is_visible(&key.view) {
        return;
    }
    match views.gate.request(&key.view_scope(), Instant::now()) {
        RefreshDecision::Now => render_extension_views(ws, live, vec![key.view], cx),
        RefreshDecision::Merged => {}
        RefreshDecision::After(delay) => {
            let generation = views.generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |ws, cx| {
                    let views = &mut ws.extensions.views;
                    if views.generation != generation || !live.is_visible(&key.view) {
                        views.gate.reset();
                        return;
                    }
                    render_extension_views(ws, Arc::clone(&live), vec![key.view], cx);
                });
            })
            .detach();
        }
    }
}

/// Sends waiting events and renders `render` on the background executor.
fn render_extension_views(
    ws: &mut CresoWorkspace,
    live: Arc<LiveViews>,
    render: Vec<String>,
    cx: &Context<'_, CresoWorkspace>,
) {
    let views = &mut ws.extensions.views;
    views.next_request = views.next_request.wrapping_add(1);
    let request = views.next_request;
    for view in &render {
        let key = ViewKey {
            extension: live.extension_id().to_owned(),
            view: view.clone(),
        };
        views.latest.insert(key.clone(), request);
        views.models.entry(key).or_insert(ViewState::Loading);
    }
    let generation = views.generation;
    cx.spawn(async move |this, cx| {
        let job = Arc::clone(&live);
        let results = cx
            .background_executor()
            .spawn(async move {
                let flushed = job.flush();
                render
                    .into_iter()
                    .map(|view| {
                        let result = match &flushed {
                            Err(error) => Err(error.to_string()),
                            Ok(()) => job.render(&view).map_err(|error| error.to_string()),
                        };
                        (view, result)
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        let _ = this.update(cx, |ws, cx| {
            let views = &mut ws.extensions.views;
            if views.generation != generation {
                return;
            }
            let now = Instant::now();
            for (view, result) in results {
                let key = ViewKey {
                    extension: live.extension_id().to_owned(),
                    view,
                };
                views.gate.rendered(&key.view_scope(), now);
                if views.latest.get(&key) != Some(&request) {
                    // A newer render of this view is on its way.
                    continue;
                }
                let state = match result {
                    Ok(model) => ViewState::Ready(model),
                    Err(error) => ViewState::Failed(error),
                };
                views.models.insert(key, state);
            }
            let context = window_context(ws);
            let hidden = Hidden::of(ws);
            ws.extensions.views.rebuild(&context, &hidden);
            cx.notify();
        });
    })
    .detach();
}

/// Renders a visible view again, for the panel's refresh button.
pub(crate) fn refresh_extension_view(
    ws: &mut CresoWorkspace,
    key: &ViewKey,
    cx: &Context<'_, CresoWorkspace>,
) {
    if let Some(live) = ws.extensions.views.live(&key.extension).cloned()
        && live.is_visible(&key.view)
    {
        render_extension_views(ws, live, vec![key.view.clone()], cx);
    }
}

/// Reports a click on a status item or tree row to its extension.
pub(crate) fn activate_extension_view(
    ws: &CresoWorkspace,
    key: ViewKey,
    item: Option<String>,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(live) = ws.extensions.views.live(&key.extension).cloned() else {
        return;
    };
    let generation = ws.extensions.views.generation;
    cx.spawn(async move |this, cx| {
        let job = Arc::clone(&live);
        let view = key.view.clone();
        let result = cx
            .background_executor()
            .spawn(async move { job.activate(&view, item.as_deref()) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if ws.extensions.views.generation != generation {
                return;
            }
            match result {
                Ok(activation) => {
                    if let Some(message) = activation.message {
                        ws.set_info(message);
                    }
                    if activation.refresh {
                        render_extension_views(ws, live, vec![key.view], cx);
                    }
                }
                Err(error) => ws.set_error(format!("{}: {error}", key.extension)),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Opens the sidebar panel of a tree view.
pub(crate) fn select_extension_view(
    ws: &mut CresoWorkspace,
    key: ViewKey,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.extensions.clear_active_provider();
    ws.extensions.views.active_tree = Some(key);
    ws.sidebar_tab = SidebarTab::Extension;
    sync_extension_views(ws, cx);
    cx.notify();
}

/// Flips a tree item's expansion.
pub(crate) fn toggle_extension_view_item(
    ws: &mut CresoWorkspace,
    key: &ViewKey,
    item: &str,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let toggled = ws.extensions.views.toggled.entry(key.clone()).or_default();
    if !toggled.remove(item) {
        toggled.insert(item.to_owned());
    }
    cx.notify();
}

/// The model and expansion state of the open tree view, for the sidebar panel.
pub(crate) fn active_extension_tree(
    ws: &CresoWorkspace,
) -> Option<(&ViewKey, &str, Option<&ViewState>)> {
    let views = &ws.extensions.views;
    let key = views.active_tree.as_ref()?;
    let title = views
        .trees
        .iter()
        .find(|button| button.key == *key)
        .map_or(key.view.as_str(), |button| button.title.as_str());
    Some((key, title, views.models.get(key)))
}

pub(crate) fn extension_tree_toggled<'a>(
    ws: &'a CresoWorkspace,
    key: &ViewKey,
) -> Option<&'a HashSet<String>> {
    ws.extensions.views.toggled.get(key)
}

impl ViewKey {
    /// Gate key, unique across extensions.
    fn view_scope(&self) -> String {
        format!("{}/{}", self.extension, self.view)
    }
}

/// Whether `model` is a tree, for the panel.
pub(crate) const fn tree_items(model: &ViewModel) -> Option<(&Vec<ui::TreeItem>, Option<&String>)> {
    match model {
        ViewModel::Tree { items, empty } => Some((items, empty.as_ref())),
        _ => None,
    }
}
