//! The Remote Companion, which the chat manager serves: what the settings show of it, and what
//! this editor does for the phones.

use std::collections::BTreeMap;

use creso_chats_client::protocol::{Command, PhoneCommand, PhoneStatus, ToLogic};
use creso_kit::{App, Global, Task};
use creso_remote::{EditorCall, EditorSays, PhoneLine, PhoneSays, Says};

use crate::away;
use crate::chats::{self, Answered};
use crate::editor::AgentHost;
use crate::link;

/// What the manager last said. Apart from everything else, because few views show it.
#[derive(Debug, Default)]
pub struct Phones(PhoneStatus);

impl Global for Phones {}

static NONE: PhoneStatus = PhoneStatus::none();

impl Phones {
    #[must_use]
    pub fn status(cx: &App) -> &PhoneStatus {
        cx.try_global::<Self>().map_or(&NONE, |phones| &phones.0)
    }

    pub(crate) fn take(status: &PhoneStatus, cx: &mut App) {
        let before = Self::status(cx);
        if before != status {
            let computers_changed = before.computers != status.computers;
            cx.set_global(Self(status.clone()));
            if computers_changed {
                away::list_changed(cx);
            }
        }
    }
}

/// Lets the manager do something for the settings. `then` gets the answer.
pub fn command(
    command: PhoneCommand,
    cx: &mut App,
    then: impl FnOnce(Answered, &mut App) + 'static,
) {
    chats::ask(Command::Phone(command), cx, then);
}

/// The phones that wait for something this editor does, by the number of the call.
#[derive(Default)]
struct Calls(BTreeMap<u64, Call>);

impl Global for Calls {}

struct Call {
    line: PhoneLine,
    /// Passes on what the editor says.
    _speaks: Task<()>,
}

/// Does what a phone asks for.
pub(crate) fn call(number: u64, call: EditorCall, cx: &mut App) {
    let Some(host) = AgentHost::get(cx) else {
        return;
    };
    let (command, line) = call.open();
    let says = line.says();
    if !matches!(says, Says::Nothing) {
        let speaks = cx.spawn(async move |cx| {
            loop {
                let says = says.next().await;
                let ends = says == EditorSays::End;
                cx.update(|cx| {
                    link::send_soon(vec![ToLogic::Phone { number, says }], cx);
                    if ends {
                        cx.default_global::<Calls>().0.remove(&number);
                    }
                });
                if ends {
                    break;
                }
            }
        });
        let call = Call {
            line,
            _speaks: speaks,
        };
        cx.default_global::<Calls>().0.insert(number, call);
    }
    (host.for_phone)(command, cx);
}

/// The phone of a call says something.
pub(crate) fn says(number: u64, says: PhoneSays, cx: &mut App) {
    let calls = &mut cx.default_global::<Calls>().0;
    if calls.get(&number).is_some_and(|call| !call.line.take(says)) {
        calls.remove(&number);
    }
}

/// The manager is gone, and with it every phone.
pub(crate) fn lost(cx: &mut App) {
    if cx.has_global::<Calls>() {
        cx.set_global(Calls::default());
    }
    Phones::take(&NONE, cx);
}

#[cfg(test)]
mod tests;
