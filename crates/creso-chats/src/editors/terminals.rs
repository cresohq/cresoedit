//! Programs in a terminal show chats like an editor, but do nothing an editor does. What they
//! tell counts only while no editor is open.

use std::path::Path;

use creso_agents::creso_mcp::ToolAccess;
use creso_chats_client::protocol::{ChatSettings, EditorChange, EditorState};
use creso_core::child_env::{UNSET, is_same_name};

use super::{Editors, ReadEditors, environment};
use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients};
use crate::context::{Host, Reads};
use crate::phone::Phone;
use crate::tools::Tools;

impl Editors {
    /// Goes on with what a terminal told as if the last editor had. It knows nothing of what
    /// belongs to an editor alone: that stays as the last one left it.
    fn follow_terminal(&mut self, told: &EditorState) {
        if self.any() {
            return;
        }
        // Asked for while any terminal shows them: they use the limit of the account.
        let prompt_suggestions = self
            .terminals
            .values()
            .any(|terminal| terminal.settings.prompt_suggestions);
        if told.profiles.is_some() {
            self.profiles.clone_from(&told.profiles);
        }
        let is_first = self.last.is_none();
        let last = self.last.get_or_insert_default();
        let (remote, before) = (last.settings.remote.clone(), last.settings.tools);
        // An agent asks an editor for everything but the tools to delegate with.
        let tools = ToolAccess {
            delegate: told.settings.tools.delegate,
            ..if is_first {
                ToolAccess::default()
            } else {
                before
            }
        };
        last.settings = ChatSettings {
            remote,
            tools,
            prompt_suggestions,
            ..told.settings.clone()
        };
        last.profiles.clone_from(&self.profiles);
        if last.environment.0.is_empty() {
            last.environment.clone_from(&told.environment);
        }
    }
}

/// What the logic knows from the terminals.
pub(crate) trait ReadTerminals: ReadEditors {
    /// What an agent the terminal `id` starts for `project` gets, so that it runs in the
    /// environment of that terminal and in no other. `None` when `id` is no terminal.
    fn terminal_environment(&self, id: ClientId, project: &Path) -> Option<Vec<(String, String)>> {
        let told = self.editors()?.terminals.get(&id)?;
        if creso_ssh::is_remote(project) || told.environment.0.is_empty() {
            return Some(Vec::new());
        }
        let wanted = &told.environment.0;
        let value = |name: &str| {
            let same = wanted.iter().find(|(other, _)| is_same_name(other, name));
            same.map_or(UNSET, |(_, value)| value).to_owned()
        };
        // What an editor and the environment of the project would add is taken back.
        let added = self.launch_environment(project, &[]).into_iter();
        let mut variables: Vec<_> = added
            .map(|(name, _)| {
                let value = value(&name);
                (name, value)
            })
            .collect();
        environment::put(&mut variables, &environment::difference(wanted));
        Some(variables)
    }
}

impl<H: ReadEditors + Reads<Editors> + Reads<Clients> + Reads<Tools> + ?Sized> ReadTerminals for H {}

impl dyn Host + '_ {
    /// A program in a terminal tells what changed about it.
    pub(crate) fn terminal_changed(&mut self, id: ClientId, changes: Vec<EditorChange>) {
        let editors = self.editors_mut();
        let told = editors.terminals.entry(id).or_default();
        for change in changes {
            told.apply(change);
        }
        let told = told.clone();
        if editors.any() {
            return;
        }
        let suggested = |cx: &Self| cx.settings().is_some_and(|s| s.prompt_suggestions);
        let suggested_before = suggested(self);
        self.editors_mut().follow_terminal(&told);
        if let Some(settings) = self.settings() {
            creso_agents::cpu_priority::set_lowered(settings.lower_priority);
        }
        let suggests = suggested(self);
        if suggested_before != suggests {
            AgentRegistry::follow_prompt_suggestions_setting(suggests, self);
        }
        Tools::follow_editors(self);
        AgentRegistry::mark_changed_servers(self);
        Phone::follow_editors(self);
    }

    /// The terminal is gone. What it told stays, like what an editor told.
    pub(super) fn terminal_left(&mut self, id: ClientId) {
        if self.try_global::<Editors>().is_some() {
            self.editors_mut().terminals.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests;
