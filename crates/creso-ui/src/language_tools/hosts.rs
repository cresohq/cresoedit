//! The language tool host of one extension.

use std::sync::Arc;

use creso_core::DocumentId;
use creso_extensions::addons::NativeExtension;
use creso_extensions::language_tools::{LanguageToolContribution, LanguageTools};
use creso_extensions::session::NotifySink;

use super::worker::{self, Command, Event};
use super::{Host, WorkspaceCx};
use crate::workspace::CresoWorkspace;

/// Whether a host asks for decorations: the setting is on and one of its tools declares
/// `decorations`.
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
    let contributions = runtime.language_tools();
    let decorate = wants_decorations(contributions, ws.config.extension_decorations);
    let tools = match LanguageTools::new(
        ws.window_id.as_u64(),
        id,
        runtime.session_program(),
        contributions,
        Arc::clone(&ws.extensions.sessions),
    ) {
        Ok(tools) => tools,
        Err(error) => {
            tracing::warn!(addon = %id, %error, "invalid language tools");
            return None;
        }
    };
    tools.set_decorations(decorate);
    tools.set_hidden_decorations(ws.config.hidden_decoration_sets(id));
    let tools = Arc::new(tools);
    let (commands, queue) = async_channel::unbounded();
    // Weak: the tools own the sink, and the queue ends with the host.
    let published = commands.downgrade();
    tools.on_notify(NotifySink::new(move |notification| {
        if let Some(commands) = published.upgrade() {
            let _ = commands.try_send(Command::Published(notification));
        }
    }));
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

/// Opens the documents of the hosts whose decorations no longer match the setting again, since
/// an extension learns about decorations with each document. Other hosts are left alone.
pub(super) fn apply_decorations_setting(ws: &mut CresoWorkspace, cx: &mut WorkspaceCx<'_>) {
    let setting = ws.config.extension_decorations;
    let changed: Vec<_> = ws
        .extensions
        .language_tools
        .hosts
        .iter()
        .filter_map(|host| {
            let wanted = wants_decorations(host.runtime.language_tools(), setting);
            (host.tools.decorations_enabled() != wanted).then(|| (Arc::clone(&host.tools), wanted))
        })
        .collect();
    for (tools, wanted) in changed {
        let documents = reattach_list(ws, &tools);
        super::detach_host(ws, &tools, cx);
        tools.set_decorations(wanted);
        for doc_id in documents {
            super::attach(ws, doc_id, cx);
        }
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
