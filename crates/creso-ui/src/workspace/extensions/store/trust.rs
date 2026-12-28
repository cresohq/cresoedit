//! Installing packages after the user trusts them: **Install Trusted Native ZIP…**,
//! **Install from URL…** (a GitHub release), and **Check for Updates** on an extension installed
//! from a release. Every path reads the package in the background, shows the same trust dialog,
//! and stores the package only when the user accepts it.

use std::sync::Arc;

use creso_extensions::addons::{
    AddonError, AddonManifest, AddonStore, PendingInstall, Release, ReleaseSource,
};
use creso_kit::{Context, Window};

use super::disclosure::Disclosure;
use crate::workspace::CresoWorkspace;

/// What the trust dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrustAction {
    Install,
    Update,
}

/// Where the package comes from.
#[derive(Debug, Clone, Copy)]
pub(super) enum Origin<'a> {
    /// A ZIP file the user chose.
    Zip,
    /// The GitHub releases of a repository.
    Release(&'a ReleaseSource),
    /// The signed CresoEdit catalog.
    Catalog,
}

/// Title, detail, and confirm button of the trust dialog. `installed` is the version it
/// replaces: capabilities it did not have are marked new.
pub(super) fn trust_prompt(
    manifest: &AddonManifest,
    installed: Option<&AddonManifest>,
    origin: Origin<'_>,
    action: TrustAction,
) -> (String, String, &'static str) {
    let (title, button) = match action {
        TrustAction::Install => (
            tr!(
                "extensions.trust.install",
                manifest = manifest.name,
                version = manifest.version
            ),
            tr!("common.install"),
        ),
        TrustAction::Update => (
            tr!(
                "extensions.trust.update_to",
                manifest = manifest.name,
                version = manifest.version
            ),
            tr!("common.update"),
        ),
    };
    let origin = match origin {
        Origin::Zip => tr!("extensions.trust.from_a_zip_file_on_this").to_owned(),
        Origin::Release(source) => tr!(
            "extensions.trust.from_the_github_releases_of",
            source = source.label()
        ),
        Origin::Catalog => tr!("extensions.trust.from_the_cresoedit_extension_catalog").to_owned(),
    };
    let summary = if manifest.kind.is_native() {
        tr!(
            "extensions.trust.runs_as_a_program_with_your",
            origin,
            manifest = manifest.name,
            id = manifest.id
        )
    } else {
        tr!("extensions.trust.package", origin, id = manifest.id)
    };
    let disclosure = Disclosure::of(manifest, installed).text();
    let detail = if disclosure.is_empty() {
        summary
    } else {
        format!("{summary}\n\n{disclosure}")
    };
    (title, detail, button)
}

/// The installed manifest of `id`, which an install would replace.
pub(super) fn installed_manifest(ws: &CresoWorkspace, id: &str) -> Option<AddonManifest> {
    ws.extensions
        .addons
        .find(id)
        .map(|addon| addon.manifest.clone())
        .or_else(|| ws.extensions.addons.incompatible(id).cloned())
}

/// Installs or updates `release` from the catalog. A native package asks first, and an update
/// asks again only when it adds a capability.
pub(super) fn install_from_catalog(
    ws: &mut CresoWorkspace,
    release: Release,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let Some(catalog) = ws.extensions.addons.catalog.as_ref().map(Arc::clone) else {
        return;
    };
    let installed = installed_manifest(ws, &release.manifest.id);
    let ask = release.manifest.kind.is_native()
        && installed
            .as_ref()
            .is_none_or(|installed| release.manifest.trust_change(installed).is_some());
    if !ask {
        ws.change_addons(window, cx, move |store| store.install(&catalog, &release));
        return;
    }
    let action = if installed.is_some() {
        TrustAction::Update
    } else {
        TrustAction::Install
    };
    let prompt = trust_prompt(
        &release.manifest,
        installed.as_ref(),
        Origin::Catalog,
        action,
    );
    confirm(prompt, window, cx, move |store| {
        store.install(&catalog, &release)
    });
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
    state.preparing = Some(status.to_owned());
    state.local_error = None;
    state.notice = None;
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { prepare(&AddonStore::for_user()?) })
            .await;
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.extensions.addons.preparing = None;
            match result {
                Ok(Some(pending)) => ask_trust(ws, pending, action, window, cx),
                Ok(None) => {
                    ws.extensions.addons.notice =
                        Some(tr!("extensions.trust.the_extension_is_up_to_date").into());
                }
                Err(error) => ws.extensions.addons.local_error = Some(error.to_string()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Shows the trust dialog for `pending` and installs it when accepted.
fn ask_trust(
    ws: &CresoWorkspace,
    pending: PendingInstall,
    action: TrustAction,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let installed = installed_manifest(ws, &pending.manifest().id);
    // A ZIP or link for an installed extension replaces it.
    let action = if installed.is_some() {
        TrustAction::Update
    } else {
        action
    };
    let origin = pending.source().map_or(Origin::Zip, Origin::Release);
    let prompt = trust_prompt(pending.manifest(), installed.as_ref(), origin, action);
    confirm(prompt, window, cx, move |store| {
        store.install_pending(pending)
    });
}

/// Asks with `prompt` (title, detail, button) and runs `install` when the user accepts.
fn confirm(
    (title, detail, button): (String, String, &'static str),
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
    install: impl FnOnce(&AddonStore) -> Result<(), AddonError> + Send + 'static,
) {
    let answer = crate::modals::ConfirmDialog::new("extension-trust", title)
        .detail(detail)
        .secondary(tr!("common.cancel"))
        .primary(button)
        .open(window, cx);
    cx.spawn_in(window, async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            ws.change_addons(window, cx, install);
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
        ws.extensions.addons.local_error =
            Some(tr!("extensions.trust.paste_a_github_release_link").into());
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
        tr!("extensions.trust.downloading_the_extension"),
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
        tr!("extensions.trust.checking_for_updates"),
        TrustAction::Update,
        move |store| store.prepare_update(&id),
    );
}

#[cfg(test)]
mod tests {
    use creso_extensions::addons::{AddonManifest, ReleaseSource};

    use super::{Origin, TrustAction, trust_prompt};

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
        let (title, detail, button) = trust_prompt(
            &native,
            None,
            Origin::Release(&source),
            TrustAction::Install,
        );
        assert_eq!(title, "Install “Hello” 1.2.0?");
        assert_eq!(button, "Install");
        assert!(detail.starts_with("From the GitHub releases of some-one/creso-hello."));
        assert!(detail.contains("your user permissions"));
        let (title, detail, button) = trust_prompt(&native, None, Origin::Zip, TrustAction::Update);
        assert_eq!(title, "Update “Hello” to 1.2.0?");
        assert_eq!(button, "Update");
        assert!(detail.starts_with("From a ZIP file on this computer."));
        assert!(detail.contains("Does not declare what else it can do."));
        assert!(detail.contains("not sandboxed"));
        let (_, detail, _) = trust_prompt(
            &manifest("editor")?,
            None,
            Origin::Catalog,
            TrustAction::Install,
        );
        assert!(!detail.contains("permissions"));
        Ok(())
    }
}
