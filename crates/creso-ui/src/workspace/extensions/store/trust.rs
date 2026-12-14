//! Installing packages after the user trusts them: **Install Trusted Native ZIP…**,
//! **Install from URL…** (a GitHub release), and **Check for Updates** on an extension installed
//! from a release. Every path reads the package in the background, shows the same trust dialog,
//! and stores the package only when the user accepts it.

use creso_extensions::addons::{
    AddonError, AddonManifest, AddonStore, PendingInstall, ReleaseSource,
};
use gpui_kit::{Context, PromptLevel, Window};

use crate::workspace::CresoWorkspace;

/// What the trust dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrustAction {
    Install,
    Update,
}

/// Title, detail, and confirm button of the trust dialog.
pub(super) fn trust_prompt(
    manifest: &AddonManifest,
    source: Option<&ReleaseSource>,
    action: TrustAction,
) -> (String, String, &'static str) {
    let (title, button) = match action {
        TrustAction::Install => (
            format!("Install “{}” {}?", manifest.name, manifest.version),
            "Install",
        ),
        TrustAction::Update => (
            format!("Update “{}” to {}?", manifest.name, manifest.version),
            "Update",
        ),
    };
    let origin = source.map_or_else(
        || "From a ZIP file on this computer.".to_owned(),
        |source| format!("From the GitHub releases of {}.", source.label()),
    );
    let detail = if manifest.kind.is_native() {
        format!(
            "{origin} {} ({}) runs as a program with your user permissions: it can read and change your files and use the network. Only continue if you trust its author.",
            manifest.name, manifest.id
        )
    } else {
        format!("{origin} Package {}.", manifest.id)
    };
    (title, detail, button)
}

/// Reads a package with `prepare` in the background, then asks for trust and installs it.
/// `None` from `prepare` means there is nothing to install (`up_to_date` is shown).
pub(super) fn prepare_trusted_install(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
    status: &'static str,
    action: TrustAction,
    prepare: impl FnOnce(&AddonStore) -> Result<Option<PendingInstall>, AddonError> + Send + 'static,
) {
    let state = &mut ws.extensions.addons;
    if state.preparing.is_some() {
        return;
    }
    state.preparing = Some(status);
    state.local_error = None;
    state.notice = None;
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { prepare(&AddonStore::for_user()?) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            let state = &mut ws.extensions.addons;
            state.preparing = None;
            match result {
                Ok(Some(pending)) => ask_trust(pending, action, window, cx),
                Ok(None) => state.notice = Some("The extension is up to date.".into()),
                Err(error) => state.local_error = Some(error.to_string()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Shows the trust dialog for `pending` and installs it when accepted.
fn ask_trust(
    pending: PendingInstall,
    action: TrustAction,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let (title, detail, button) = trust_prompt(pending.manifest(), pending.source(), action);
    let answer = window.prompt(
        PromptLevel::Warning,
        &title,
        Some(&detail),
        &["Cancel", button],
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        if !matches!(answer.await, Ok(1)) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.change_addons(window, cx, move |store| store.install_pending(pending));
        });
    })
    .detach();
}

/// Downloads the release the URL field names and asks for trust.
pub(super) fn install_from_url(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    if ws.extensions.addons.preparing.is_some() {
        return;
    }
    let url = ws.extensions.addons.url.read(cx).value().trim().to_owned();
    if url.is_empty() {
        ws.extensions.addons.local_error = Some("Paste a GitHub release link".into());
        cx.notify();
        return;
    }
    ws.extensions.addons.url_open = false;
    ws.extensions
        .addons
        .url
        .update(cx, |input, cx| input.set_value("", window, cx));
    prepare_trusted_install(
        ws,
        window,
        cx,
        "Downloading the extension…",
        TrustAction::Install,
        move |store| store.prepare_from_url(&url).map(Some),
    );
}

/// Looks for a newer release of `id` in the repository it was installed from.
pub(super) fn check_release_update(
    ws: &mut CresoWorkspace,
    id: String,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    prepare_trusted_install(
        ws,
        window,
        cx,
        "Checking for updates…",
        TrustAction::Update,
        move |store| store.prepare_update(&id),
    );
}

#[cfg(test)]
mod tests {
    use creso_extensions::addons::{AddonManifest, ReleaseSource};

    use super::{TrustAction, trust_prompt};

    fn manifest(kind: &str) -> serde_json::Result<AddonManifest> {
        serde_json::from_str(&format!(
            r#"{{"id":"your-name.hello","name":"Hello","description":"","version":"1.2.0","api_version":1,"kind":"{kind}"}}"#
        ))
    }

    #[test]
    fn the_trust_dialog_names_the_package_origin_and_permissions() -> serde_json::Result<()> {
        let source = ReleaseSource {
            owner: "some-one".into(),
            repository: "creso-hello".into(),
        };
        let native = manifest("extension")?;
        let (title, detail, button) = trust_prompt(&native, Some(&source), TrustAction::Install);
        assert_eq!(title, "Install “Hello” 1.2.0?");
        assert_eq!(button, "Install");
        assert!(detail.starts_with("From the GitHub releases of some-one/creso-hello."));
        assert!(detail.contains("your user permissions"));
        let (title, detail, button) = trust_prompt(&native, None, TrustAction::Update);
        assert_eq!(title, "Update “Hello” to 1.2.0?");
        assert_eq!(button, "Update");
        assert!(detail.starts_with("From a ZIP file on this computer."));
        let (_, detail, _) = trust_prompt(&manifest("editor")?, None, TrustAction::Install);
        assert!(!detail.contains("permissions"));
        Ok(())
    }
}
