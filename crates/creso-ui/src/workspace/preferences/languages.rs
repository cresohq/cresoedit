//! React to changes in the set of installed languages across all open windows.
use std::time::Duration;

use creso_core::language_addons::{AddonSpec, Pack};
use creso_kit::{Context, Window};

use crate::language_addons::LanguageAddons;
use crate::workspace::CresoWorkspace;

pub(in crate::workspace) fn sync_language_addons(
    ws: &mut CresoWorkspace,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    crate::workspace::extensions::check_extension_updates(ws, window, cx);
    let installed = cx.global::<LanguageAddons>().installed();
    let icons = cx.global::<LanguageAddons>().icons();
    if !ws.icon_packs.has_language_icons(&icons) {
        ws.icon_packs = std::sync::Arc::new(ws.icon_packs.with_language_icons(icons));
    }
    cx.notify();
    if ws.installed_languages == installed {
        return;
    }
    let previous = std::mem::replace(&mut ws.installed_languages, installed);
    ws.modal
        .language_prompts
        .hide_removed(&previous, &ws.installed_languages);
    let changed = |id: &str| previous.get(id) != ws.installed_languages.get(id);
    // Check both versions so removing a tags query also clears old definitions.
    let mut packs = previous
        .iter()
        .chain(&ws.installed_languages)
        .filter(|(id, _)| changed(id))
        .filter_map(|(_, language)| language.pack);
    let dynamic = packs.clone().next().is_some();
    let reindex = packs.any(Pack::affects_symbols);
    let ids: Vec<_> = ws
        .tabs
        .documents()
        .iter()
        .filter(|doc| {
            dynamic || AddonSpec::for_language(doc.language()).is_some_and(|spec| changed(spec.id))
        })
        .map(creso_core::Document::id)
        .collect();

    for id in ids {
        let Some(doc) = ws.tabs.document_mut(id) else {
            continue;
        };
        let detected = dynamic && doc.refresh_pack_language();
        let language = doc.language();
        if !detected
            && !AddonSpec::for_language(language)
                .is_some_and(|spec| previous.get(spec.id) != ws.installed_languages.get(spec.id))
        {
            continue;
        }
        let Some(slot) = ws.editors.get(&id) else {
            continue;
        };
        let Some(doc) = ws.tabs.document(id) else {
            continue;
        };
        let syntax = ws.editor_syntax_key_for_doc(doc);
        let wrap = ws.effective_soft_wrap_for_doc(id);
        slot.state.update(cx, |editor, cx| {
            editor.set_highlighter(syntax, cx);
            if detected && slot.soft_wrap.replace(wrap) != wrap {
                editor.set_soft_wrap(wrap, window, cx);
            }
        });
        if dynamic {
            ws.sync_bracket_colors(id, cx);
            let text = (reindex && ws.config.symbol_navigation)
                .then(|| slot.state.read(cx).text().clone());
            crate::language_tools::path_changed(ws, id, cx);
            if let Some(text) = text {
                ws.schedule_editor_analysis(id, text, Duration::ZERO, window, cx);
            }
        }
    }
    if dynamic {
        ws.explorer.snippets.borrow_mut().invalidate();
    }
    if reindex {
        ws.queue_symbol_index(cx);
    }
}
