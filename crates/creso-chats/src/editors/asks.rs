//! Questions to editors, and their answers.

use std::path::Path;

use async_channel::{Receiver, bounded};
use creso_chats_client::protocol::{EditorAnswer, ForEditor, FromLogic, Question, SetupQuestion};

use crate::clients::ClientId;
use crate::context::Host;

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
            | Question::UnsavedFiles { project } => project,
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
