//! Questions to the editors, which answer with [`EditorAnswer`].

use std::path::Path;

use async_channel::{Receiver, Sender, bounded};
use creso_chats_client::protocol::{EditorAnswer, ForEditor, FromLogic, Question};

use crate::clients::{ClientId, Clients};
use crate::context::{Host, Reads};

impl dyn Host + '_ {
    /// Asks the editor of a project. The receiver closes without an answer when there is none.
    pub(crate) fn ask_editor(&mut self, question: Question) -> Receiver<EditorAnswer> {
        let (reply, answer) = bounded(1);
        let project = match &question {
            Question::RestoreFolder { project, .. }
            | Question::ChangedFiles { project, .. }
            | Question::UnsavedFiles { project }
            | Question::Watched { project, .. } => project,
            Question::Tool { caller, .. } => &caller.project_root,
        };
        if let Some((id, _)) = self.editor_of(project) {
            self.ask(id, question, reply);
        }
        answer
    }

    fn ask(&mut self, id: ClientId, question: Question, reply: Sender<EditorAnswer>) {
        let editors = self.editors_mut();
        editors.questions += 1;
        let number = editors.questions;
        editors.asked.insert(number, (id, reply));
        self.deliver(id, FromLogic::Editor(ForEditor::Ask { number, question }));
    }

    /// Asks every editor that shows the project whether the user has the chat open in the active
    /// window. The receiver closes once all of them answered or are gone.
    pub(crate) fn ask_who_watches(
        &mut self,
        project: &Path,
        chat_id: &str,
    ) -> Receiver<EditorAnswer> {
        let ids: Vec<ClientId> = self.editors().map_or_default(|editors| {
            let clients = Reads::<Clients>::try_state(self);
            let shows = |id: &ClientId| clients.is_some_and(|all| all.shows(*id, project));
            editors.list.keys().copied().filter(shows).collect()
        });
        let (reply, answers) = bounded(ids.len().max(1));
        for id in ids {
            let question = Question::Watched {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            };
            self.ask(id, question, reply.clone());
        }
        answers
    }
}
