//! The details of one extension in Settings → Extensions, in place of the list: its version and
//! switch, the settings it declares, what it can do and adds ([`Disclosure`]), and the rarer
//! actions (log, updates of a GitHub release, reload, remove).

use creso_extensions::addons::{EditorAccess, InstalledAddon};
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use creso_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

use super::disclosure::Disclosure;
use super::pages::{self, ExtensionPages, Row, close_details, heading, row_controls};
use super::{Change, community, developer, remove, trust, updates};
use crate::workspace::CresoWorkspace;
use crate::workspace::extensions::panel::message;

/// The open details, or `None` while the list is shown.
pub(crate) fn render(
    ws: &CresoWorkspace,
    pages: &ExtensionPages,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Div> {
    let id = pages.details()?;
    // An extension that is gone, for example a removed package from a ZIP, leads back to the list.
    let row = pages::all_rows(ws).find(id)?;
    let theme = cx.theme();
    let back = div().flex().child(
        div()
            .debug_selector(|| "extension-details-back".into())
            .child(
                Button::new("extension-details-back")
                    .small()
                    .ghost()
                    .icon(Icon::new(IconName::ChevronLeft))
                    .label(tr!("extensions.pages.all_extensions"))
                    .on_click(cx.listener(|ws, _, _, cx| close_details(ws, cx))),
            ),
    );
    let title = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            Icon::new(pages::icon(row.manifest))
                .flex_shrink_0()
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(row.manifest.name.clone()),
                )
                .child(message(&version_line(&row), cx)),
        )
        .children(open_button(ws, &row, cx))
        .child(row_controls(ws, &row, cx));
    let about = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.foreground)
                .child(row.manifest.description.clone()),
        )
        .children(
            row.release
                .and_then(|release| community::render_community(release, cx)),
        )
        .children(row.manifest.incompatibility().map(|why| {
            message(&updates::reason(why, row.offer().is_some()), cx).text_color(theme.warning)
        }))
        .children(
            row.installed
                .and_then(|addon| addon.development.as_ref())
                .map(|folder| message(&folder.display().to_string(), cx)),
        );
    // What goes wrong here is otherwise only said above the list.
    let messages = CresoWorkspace::addon_status_messages(&ws.extensions.addons)
        .into_iter()
        .map(|text| message(text, cx));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(back)
            .child(title)
            .children(messages)
            .child(about)
            .children(pages.editor.clone().map(|editor| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(heading(tr!("extensions.pages.settings"), cx))
                    .child(editor)
            }))
            .child(render_disclosure(&row, cx))
            .children(row.installed.map(|addon| render_actions(ws, addon, cx))),
    )
}

fn version_line(row: &Row<'_>) -> String {
    let manifest = row.manifest;
    match (row.current(), row.offer()) {
        (Some(current), Some(release)) => format!(
            "{} → {} · {}",
            current.version, release.manifest.version, manifest.id
        ),
        _ => format!("{} · {}", manifest.version, manifest.id),
    }
}

/// Opens the sidebar panel of an extension that has one.
fn open_button(
    ws: &CresoWorkspace,
    row: &Row<'_>,
    cx: &Context<'_, CresoWorkspace>,
) -> Option<Button> {
    let extension = ws.extensions.find_extension(&row.manifest.id)?.clone();
    Some(
        Button::new("extension-details-open")
            .small()
            .label(tr!("extensions.pages.open_in_sidebar"))
            .on_click(cx.listener(move |ws, _, window, cx| {
                ws.open_extension_in_sidebar(&extension, window, cx);
            })),
    )
}

fn access_line(access: EditorAccess) -> Option<&'static str> {
    match access {
        EditorAccess::None => None,
        EditorAccess::ReadSelection => Some(tr!("extensions.details.reads_the_selection_when_run")),
        EditorAccess::EditSelection => {
            Some(tr!("extensions.details.reads_and_edits_the_selection_when"))
        }
        EditorAccess::ReadDocument => {
            Some(tr!("extensions.details.reads_the_open_document_when_run"))
        }
        EditorAccess::EditDocument => {
            Some(tr!("extensions.details.reads_and_edits_the_open_document"))
        }
    }
}

/// What it can do and adds. An offered update marks what it adds to the installed version.
fn render_disclosure(row: &Row<'_>, cx: &Context<'_, CresoWorkspace>) -> Div {
    let offered = row
        .offer()
        .map_or(row.manifest, |release| &release.manifest);
    let disclosure = Disclosure::of(offered, row.current());
    let access = access_line(offered.maximum_access());
    let section = |title| div().flex().flex_col().gap_0p5().child(heading(title, cx));
    let mut column = div().flex().flex_col().gap_3();
    if !disclosure.capabilities.is_empty() || access.is_some() {
        let lines = disclosure.capabilities.iter().map(|line| {
            if line.new {
                message(&tr!("extensions.details.new", line = line.text), cx)
                    .text_color(cx.theme().warning)
            } else {
                message(&line.text, cx)
            }
        });
        column = column.child(
            section(tr!("extensions.details.what_it_can_do"))
                .children(lines)
                .children(access.map(|line| message(line, cx))),
        );
    }
    if !disclosure.contributions.is_empty() {
        column = column.child(
            section(tr!("extensions.details.what_it_adds")).children(
                disclosure
                    .contributions
                    .iter()
                    .map(|line| message(line, cx)),
            ),
        );
    }
    column.when_native(disclosure.native, cx)
}

trait NativeNote {
    fn when_native(self, native: bool, cx: &Context<'_, CresoWorkspace>) -> Self;
}

impl NativeNote for Div {
    fn when_native(self, native: bool, cx: &Context<'_, CresoWorkspace>) -> Self {
        if native {
            self.child(message(creso_extensions::addons::NOT_SANDBOXED, cx))
        } else {
            self
        }
    }
}

type Run = fn(&mut CresoWorkspace, &InstalledAddon, &mut Window, &mut Context<'_, CresoWorkspace>);

fn render_actions(
    ws: &CresoWorkspace,
    addon: &InstalledAddon,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement + use<> {
    let busy = ws.extensions.addons.change != Change::Idle;
    let action = |id: &'static str, label: &'static str, run: Run| {
        let addon_id = addon.manifest.id.clone();
        Button::new(id)
            .small()
            .label(label)
            .disabled(busy)
            .on_click(cx.listener(move |ws, _, window, cx| {
                if let Some(addon) = ws.extensions.addons.find(&addon_id).cloned() {
                    run(ws, &addon, window, cx);
                }
            }))
    };
    let mut row = div().flex().flex_wrap().gap_1();
    if addon.development.is_some() {
        row = row.child(
            action(
                "extension-details-reload",
                tr!("extensions.developer.reload"),
                |ws, _, window, cx| developer::reload(ws, window, cx),
            )
            .tooltip(tr!(
                "extensions.developer.read_the_manifest_again_and_restart"
            )),
        );
    }
    // Native code runs as a process and so has a log.
    if addon.manifest.kind.is_native() {
        row = row.child(action(
            "extension-details-log",
            tr!("extensions.manage.show_log"),
            |ws, addon, window, cx| {
                // The log opens as a tab behind Settings.
                ws.dismiss_modal(window, cx);
                developer::show_log(ws, &addon.manifest.id, &addon.manifest.name, window, cx);
            },
        ));
    }
    // Updates of a GitHub release are looked up there, not in the catalog.
    if addon.source.is_some() {
        row = row.child(action(
            "extension-details-check",
            tr!("extensions.manage.check_for_updates"),
            |ws, addon, window, cx| {
                trust::check_release_update(ws, addon.manifest.id.clone(), window, cx);
            },
        ));
    }
    row.child(action(
        "extension-details-remove",
        tr!("common.remove"),
        |ws, addon, window, cx| match &addon.development {
            Some(folder) => developer::remove_folder(ws, folder.clone(), window, cx),
            None => remove::remove(ws, addon.manifest.id.clone(), window, cx),
        },
    ))
}
