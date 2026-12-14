//! Starting and restarting the language tool host of one extension.

use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::addons::NativeExtension;
use creso_extensions::language_tools::{LanguageToolContribution, LanguageTools};

use super::worker::{self, Event};
use super::{Host, WorkspaceCx};
use crate::workspace::CresoWorkspace;

/// Whether a host should negotiate decorations: the setting is on and one of its tools
/// declares `decorations`. Hosts without such a tool never restart for the setting.
pub(super) fn wants_decorations(tools: &[LanguageToolContribution], setting: bool) -> bool {
    setting && tools.iter().any(|tool| tool.decorations)
}

/// Creates the host of one extension. Starts no process: that waits for a matching file.
pub(super) fn start(
    ws: &CresoWorkspace,
    id: &str,
    name: &str,
    runtime: Arc<NativeExtension>,
    events: &async_channel::Sender<Event>,
    cx: &WorkspaceCx<'_>,
) -> Option<Host> {
    let state = &ws.extensions.language_tools;
    let contributions = runtime.language_tools();
    let decorate = wants_decorations(contributions, ws.config.extension_decorations);
    let tools = match LanguageTools::new(
        ws.window_id.as_u64(),
        id,
        runtime.session_program(),
        contributions,
        Arc::clone(&state.registry),
    ) {
        Ok(tools) => tools.with_decorations(decorate),
        Err(error) => {
            tracing::warn!(addon = %id, %error, "invalid language tools");
            return None;
        }
    };
    tools.set_hidden_decorations(ws.config.hidden_decoration_sets(id));
    let tools = Arc::new(tools);
    let (commands, queue) = async_channel::unbounded();
    let worker = worker::spawn(
        Arc::clone(&tools),
        queue,
        events.clone(),
        cx.background_executor(),
    );
    Some(Host {
        name: name.into(),
        tools,
        runtime,
        commands,
        _worker: worker,
    })
}

/// Restarts the hosts whose decorations no longer match the setting, since decorations are
/// agreed on in the handshake. Other hosts keep running untouched.
pub(super) fn restart_changed_decorations(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let setting = ws.config.extension_decorations;
    let stale: Vec<usize> = ws
        .extensions
        .language_tools
        .hosts
        .iter()
        .enumerate()
        .filter(|(_, host)| {
            host.tools.decorations_enabled()
                != wants_decorations(host.runtime.language_tools(), setting)
        })
        .map(|(index, _)| index)
        .collect();
    for index in stale {
        restart(ws, index, cx);
    }
}

/// Replaces the host at `index` with a fresh one and attaches its documents again.
fn restart(ws: &mut CresoWorkspace, index: usize, cx: &mut WorkspaceCx<'_>) {
    let state = &ws.extensions.language_tools;
    let (Some(old), Some(events)) = (state.hosts.get(index), state.events.clone()) else {
        return;
    };
    let (id, name, runtime) = (
        old.tools.extension_id().to_owned(),
        Arc::clone(&old.name),
        Arc::clone(&old.runtime),
    );
    let old_tools = Arc::clone(&old.tools);
    let documents = reattach_list(ws, &old_tools);
    super::detach_host(ws, &old_tools, cx);
    old_tools.stop();
    ws.extensions.language_tools.registry.stop_extension(&id);
    let Some(host) = start(ws, &id, &name, runtime, &events, cx) else {
        ws.extensions.language_tools.hosts.remove(index);
        return;
    };
    if let Some(slot) = ws.extensions.language_tools.hosts.get_mut(index) {
        *slot = host;
    }
    for doc_id in documents {
        super::attach(ws, doc_id, cx);
    }
}

/// Open documents that `host` follows with any of its tools (problem or color tools), to
/// attach again after it was detached.
pub(super) fn reattach_list(ws: &CresoWorkspace, host: &Arc<LanguageTools>) -> Vec<DocumentId> {
    ws.editors
        .iter()
        .filter(|(_, slot)| {
            [&slot.language, &slot.color_tools]
                .into_iter()
                .flatten()
                .any(|tools| Arc::ptr_eq(&tools.host, host))
        })
        .map(|(doc_id, _)| *doc_id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(decorations: bool) -> LanguageToolContribution {
        LanguageToolContribution {
            id: "t".into(),
            files: vec!["*".into()],
            text: creso_extension_api::language::TextScope::default(),
            completion: false,
            trigger_characters: Vec::new(),
            formatting: false,
            colors: false,
            definition: false,
            references: false,
            rename: false,
            decorations,
        }
    }

    #[test]
    fn only_hosts_with_a_decorating_tool_want_decorations() {
        assert!(wants_decorations(&[tool(false), tool(true)], true));
        assert!(!wants_decorations(&[tool(true)], false));
        assert!(!wants_decorations(&[tool(false)], true));
        assert!(!wants_decorations(&[], true));
    }
}
