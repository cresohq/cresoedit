//! The details under an extension in the Extensions list: description, version, selection
//! access, and, after **Details**, what it can do and adds ([`Disclosure`]). The disclosure is
//! only built while an extension's details are open.

use creso_extensions::addons::{AddonManifest, EditorAccess};
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{Context, Div, ParentElement, Styled, div};

use super::disclosure::Disclosure;
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::panel::{NATIVE_EXTENSION_PERMISSIONS, message};

/// The details of `manifest`; `offered` is the version Install or Update would bring, and
/// `installed` the installed version, if any.
pub(super) fn render(
    manifest: &AddonManifest,
    offered: &AddonManifest,
    installed: Option<&AddonManifest>,
    uses_unmanaged_package: bool,
    expanded: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let version = if uses_unmanaged_package {
        tr!(
            "extensions.details.catalog_version",
            id = manifest.id,
            version = manifest.version
        )
    } else if installed.is_some() && offered.version > manifest.version {
        format!(
            "{} · {} → {}",
            manifest.id, manifest.version, offered.version
        )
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
            row = row.child(message(
                tr!("extensions.details.reads_the_selection_when_run"),
                cx,
            ));
        }
        EditorAccess::EditSelection => {
            row = row.child(message(
                tr!("extensions.details.reads_and_edits_the_selection_when"),
                cx,
            ));
        }
        EditorAccess::ReadDocument => {
            row = row.child(message(
                tr!("extensions.details.reads_the_open_document_when_run"),
                cx,
            ));
        }
        EditorAccess::EditDocument => {
            row = row.child(message(
                tr!("extensions.details.reads_and_edits_the_open_document"),
                cx,
            ));
        }
    }
    if expanded {
        // An offered update marks what it adds compared with the installed version.
        row = row.child(render_disclosure(&Disclosure::of(offered, installed), cx));
    } else if offered.kind.is_native() {
        row = row.child(message(NATIVE_EXTENSION_PERMISSIONS.text(), cx));
    }
    row
}

fn render_disclosure(disclosure: &Disclosure, cx: &Context<'_, CresoWorkspace>) -> Div {
    let section = |title: &str| message(title, cx).mt_1().text_color(cx.theme().foreground);
    let mut column = div().flex().flex_col();
    if !disclosure.capabilities.is_empty() {
        column = column.child(section(tr!("extensions.details.what_it_can_do")));
        for line in &disclosure.capabilities {
            column = column.child(if line.new {
                message(&tr!("extensions.details.new", line = line.text), cx)
                    .text_color(cx.theme().warning)
            } else {
                message(&line.text, cx)
            });
        }
    }
    if !disclosure.contributions.is_empty() {
        column = column.child(section(tr!("extensions.details.what_it_adds")));
        column = column.children(
            disclosure
                .contributions
                .iter()
                .map(|line| message(line, cx)),
        );
    }
    if disclosure.native {
        column = column.child(message(creso_extensions::addons::NOT_SANDBOXED, cx).mt_1());
    }
    column
}

/// The **Details** button that shows or hides what the extension can do.
pub(super) fn render_toggle(id: &str, expanded: bool, cx: &Context<'_, CresoWorkspace>) -> Button {
    let key = id.to_owned();
    Button::new(format!("addon-details-{id}"))
        .xsmall()
        .ghost()
        .label(if expanded {
            tr!("extensions.details.hide_details")
        } else {
            tr!("extensions.details.details")
        })
        .on_click(cx.listener(move |ws, _, _, cx| {
            let expanded = &mut ws.extensions.addons.expanded;
            if !expanded.remove(&key) {
                expanded.insert(key.clone());
            }
            cx.notify();
        }))
}
