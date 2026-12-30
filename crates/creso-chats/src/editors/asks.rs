//! Questions to editors, and their answers.

use std::path::Path;

use async_channel::{Receiver, bounded};
use creso_chats_client::protocol::{EditorAnswer, ForEditor, FromLogic, Question, SetupQuestion};

use crate::clients::{ClientId, Clients};
use crate::context::{Host, Reads};

impl dyn Host + '_ {
    pub(crate) fn editor_answered(&mut self, id: ClientId, number: u64, answer: EditorAnswer) {
        let asked = &mut self.editors_mut().asked;
        if asked.get(&number).is_some_and(|(asked, _)| *asked == id)
            && let Some((_, reply)) = asked.remove(&number)
        {
            // Nobody waits any more when the agent was stopped meanwhile.
            let _ = reply.try_send(answer);
        }
    }

    /// Asks the editor of a project. The receiver closes without an answer when there is none.
    pub(crate) fn ask_editor(&mut self, question: Question) -> Receiver<EditorAnswer> {
        let project = match &question {
            Question::RestoreFolder { project, .. }
            | Question::ChangedFiles { project, .. }
            | Question::UnsavedFiles { project }
            | Question::Watched { project, .. } => project,
            Question::Tool { caller, .. }
            | Question::Setup {
                ask: SetupQuestion::Show { caller, .. },
                ..
            } => &caller.project_root,
            Question::Setup { .. } => Path::new(""),
        };
        let Some((id, _)) = self.editor_of(project) else {
            return bounded(1).1;
        };
        self.ask_this_editor(id, question)
    }

    /// Asks the editor `id`. The receiver closes without an answer when that one is gone.
    pub(crate) fn ask_this_editor(
        &mut self,
        id: ClientId,
        question: Question,
    ) -> Receiver<EditorAnswer> {
        let (reply, answer) = bounded(1);
        let editors = self.editors_mut();
        if editors.list.contains_key(&id) {
            editors.questions += 1;
            let number = editors.questions;
            editors.asked.insert(number, (id, reply));
            self.deliver(id, FromLogic::Editor(ForEditor::Ask { number, question }));
        }
        answer
    }

    /// Asks every editor that shows the project whether the user has the chat open in the active
    /// window.
    pub(crate) fn ask_who_watches(
        &mut self,
        project: &Path,
        chat_id: &str,
    ) -> Vec<Receiver<EditorAnswer>> {
        let ids: Vec<ClientId> = self.editors().map_or_default(|editors| {
            let clients = Reads::<Clients>::try_state(self);
            let shows = |id: &ClientId| clients.is_some_and(|all| all.shows(*id, project));
            editors.list.keys().copied().filter(shows).collect()
        });
        let ask = |id| {
            let question = Question::Watched {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            };
            self.ask_this_editor(id, question)
        };
        ids.into_iter().map(ask).collect()
    }

    /// The editor that can show the user something about `project`: the one that shows the
    /// project, or else any with a window.
    pub(crate) fn editor_with_window(&self, project: &Path) -> Option<ClientId> {
        let (id, state) = self.editor_of(project)?;
        if !state.windowless {
            return Some(id);
        }
        let mut newest_first = self.editors()?.list.iter().rev();
        newest_first
            .find(|(_, state)| !state.windowless)
            .map(|(id, _)| *id)
    }
}
