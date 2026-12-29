//! Changes of CresoEdit's setup that the agent of a chat proposes: whether they wait for the user,
//! and a result the agent did not hear yet.

use std::sync::Arc;

use async_channel::{Receiver, Sender, bounded};
use creso_remote::SetupProposalDto;

use crate::clients::ClientId;

/// The agent reads these, so they stay English.
const ENDED: &str = "The proposal was closed before the user answered it. Nothing was applied. \
    Propose the changes again if the user still wants them.";
const INTERRUPTED: &str = "CresoEdit ended while it applied the changes the user had confirmed. \
    Some may be applied: check with `get_settings`.";

/// The proposals of a chat.
#[derive(Debug, Default)]
pub(crate) struct ChatSetup {
    open: Option<OpenSetup>,
    /// The proposal that was answered last.
    answered: Option<String>,
    /// What the agent hears with its next message.
    result: Option<String>,
    /// The steered message that is on its way with a result, and that result.
    steered: Option<(u64, String)>,
}

/// A proposal without a result.
#[derive(Debug)]
struct OpenSetup {
    /// Tells this call of the agent from others.
    call: u64,
    stage: Stage,
    /// The agent does not wait for the answer of its call any more.
    late: bool,
    /// Says that a window may be there again, or that the user rejected the proposal without one.
    look: Sender<()>,
    /// Closes when the chat is stopped or closed.
    goes_on: Option<Sender<()>>,
}

#[derive(Debug)]
enum Stage {
    /// An editor checks it.
    Checking,
    /// The user has to answer, in this editor or on a phone. `None` while no window is open.
    Waiting(Arc<SetupProposalDto>, Option<ClientId>),
    /// A phone rejected it while no window was open.
    Rejected,
    Applying,
}

/// What the task behind a proposal listens to.
pub(crate) struct Signals {
    /// Look again.
    pub(crate) look: Receiver<()>,
    /// Closes when the chat is stopped or closed.
    pub(crate) goes_on: Receiver<()>,
}

impl ChatSetup {
    /// The proposals of a chat that was saved with this result.
    pub(crate) fn restored(result: Option<String>) -> Self {
        Self {
            result,
            ..Self::default()
        }
    }

    /// Starts the proposal of `call`. `None` while another one is open.
    pub(crate) fn begin(&mut self, call: u64) -> Option<Signals> {
        if self.open.is_some() {
            return None;
        }
        let (look, looks) = bounded(1);
        let (goes_on, stops) = bounded(1);
        self.open = Some(OpenSetup {
            call,
            stage: Stage::Checking,
            late: false,
            look,
            goes_on: Some(goes_on),
        });
        Some(Signals {
            look: looks,
            goes_on: stops,
        })
    }

    fn of(&mut self, call: u64) -> Option<&mut OpenSetup> {
        self.open.as_mut().filter(|open| open.call == call)
    }

    /// The user sees `proposal` in the editor `editor`. Returns whether it still has to be
    /// answered.
    pub(crate) fn shown(
        &mut self,
        call: u64,
        proposal: Arc<SetupProposalDto>,
        editor: ClientId,
    ) -> bool {
        let open = self.of(call);
        let Some(open) = open.filter(|open| !matches!(open.stage, Stage::Rejected)) else {
            return false;
        };
        open.stage = Stage::Waiting(proposal, Some(editor));
        true
    }

    /// The window with the proposal closed.
    pub(crate) fn window_closed(&mut self, call: u64) {
        if let Some(OpenSetup {
            stage: Stage::Waiting(_, editor),
            ..
        }) = self.of(call)
        {
            *editor = None;
        }
    }

    /// The user answered the proposal `id`. Returns whether [`Self::saved`] changed.
    pub(crate) fn decided(&mut self, call: u64, id: &str) -> bool {
        let Some(open) = self.of(call) else {
            return false;
        };
        open.stage = Stage::Applying;
        let late = open.late;
        self.answered = Some(id.to_owned());
        late
    }

    /// The call of the agent ends before the proposal does.
    pub(crate) fn is_late(&mut self, call: u64) {
        if let Some(open) = self.of(call) {
            open.late = true;
        }
    }

    /// The turn is over, and with it every call of the agent.
    pub(crate) const fn turn_ended(&mut self) {
        if let Some(open) = &mut self.open {
            open.late = true;
        }
    }

    /// The proposal has the result `text`. Unless the agent hears it now, it does with its next
    /// message. Returns whether it has to.
    pub(crate) fn finish(&mut self, call: u64, text: &str, hears_now: bool) -> bool {
        let Some(open) = self.open.take_if(|open| open.call == call) else {
            return false;
        };
        let later = open.late || !hears_now;
        if later {
            self.result = Some(joined(self.result.take(), text));
        }
        later
    }

    /// The chat was stopped: a proposal nobody answered is taken back.
    pub(crate) fn stop(&mut self) {
        if let Some(open) = &mut self.open
            && !matches!(open.stage, Stage::Applying)
        {
            open.goes_on = None;
        }
    }

    /// A window may be there for a proposal that has none.
    pub(crate) fn look(&self) {
        if let Some(open) = &self.open
            && matches!(open.stage, Stage::Waiting(_, None))
        {
            // One that is waiting already does the same.
            let _ = open.look.try_send(());
        }
    }

    /// Whether a proposal has no result yet.
    pub(crate) const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The proposal that waits for the user.
    pub(crate) fn waiting(&self) -> Option<&Arc<SetupProposalDto>> {
        self.waits_in().map(|(proposal, _)| proposal)
    }

    /// The proposal that waits for the user, and the editor that shows it.
    pub(crate) fn waits_in(&self) -> Option<(&Arc<SetupProposalDto>, Option<ClientId>)> {
        let open = self.open.as_ref().filter(|open| open.goes_on.is_some())?;
        match &open.stage {
            Stage::Waiting(proposal, editor) => Some((proposal, *editor)),
            _ => None,
        }
    }

    pub(crate) fn answered(&self) -> Option<&str> {
        self.answered.as_deref()
    }

    /// Rejects a proposal that no window shows.
    pub(crate) fn reject(&mut self) {
        if let Some(open) = &mut self.open
            && let Stage::Waiting(proposal, None) = &open.stage
        {
            self.answered = Some(proposal.request_id.clone());
            open.stage = Stage::Rejected;
            // One that is waiting already does the same.
            let _ = open.look.try_send(());
        }
    }

    /// Whether [`Self::reject`] answered the proposal of `call`.
    pub(crate) fn is_rejected(&mut self, call: u64) -> bool {
        self.of(call)
            .is_some_and(|open| matches!(open.stage, Stage::Rejected))
    }

    /// What the agent hears later if this program ended now. Saved with the chat.
    pub(crate) fn saved(&self) -> Option<String> {
        match &self.open {
            Some(open) if open.late => {
                let ended = match open.stage {
                    Stage::Applying => INTERRUPTED,
                    _ => ENDED,
                };
                Some(joined(self.result.clone(), ended))
            }
            _ => self.result.clone(),
        }
    }

    /// `prompt` for the agent with the result it did not hear yet, and that result. A command of
    /// the CLI has to stay in front, so it goes out alone.
    pub(crate) fn wire(&self, prompt: String) -> (String, Option<String>) {
        match &self.result {
            Some(result) if !prompt.trim_start().starts_with('/') => {
                let wire = format!(
                    "(Note from CresoEdit: what became of the setup changes you proposed earlier \
                    with `propose_changes`.)\n{result}\n\n{prompt}"
                );
                (wire, Some(result.clone()))
            }
            _ => (prompt, None),
        }
    }

    /// `prompt` for the running turn, with the result like [`Self::wire`].
    /// [`Self::steer_finished`] tells whether the agent got the message `id`.
    pub(crate) fn wire_steer(&mut self, id: u64, prompt: String) -> String {
        if self.steered.is_some() {
            return prompt;
        }
        let (wire, heard) = self.wire(prompt);
        self.steered = heard.map(|heard| (id, heard));
        wire
    }

    /// The steered message `id` reached the agent, or did not.
    pub(crate) fn steer_finished(&mut self, id: u64, arrived: bool) {
        if let Some((_, heard)) = self.steered.take_if(|(steered, _)| *steered == id)
            && arrived
        {
            self.told(&heard);
        }
    }

    /// The agent got `heard` with a message. What came meanwhile stays.
    pub(crate) fn told(&mut self, heard: &str) {
        let left = self.result.take();
        self.result = left.and_then(|result| {
            let Some(rest) = result.strip_prefix(heard) else {
                return Some(result);
            };
            Some(rest.trim_start().to_owned()).filter(|rest| !rest.is_empty())
        });
    }
}

fn joined(before: Option<String>, text: &str) -> String {
    before.map_or_else(|| text.to_owned(), |before| format!("{before}\n\n{text}"))
}
