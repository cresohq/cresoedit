use std::collections::BTreeSet;

use creso_chats_client::protocol::EditorState;
use creso_kit::TestAppContext;
use creso_remote::{RemoteCommand, RoutineAction, RoutineAnswer, RoutineReply};

use super::*;

/// The routine action that waits for an answer.
#[derive(Default)]
struct Asked(Option<RoutineReply>);

impl Global for Asked {}

fn start(cx: &TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Asked::default());
        cx.set_global(AgentHost {
            config: |_| None,
            state: |_| EditorState::default(),
            call_tool: |_, _, _, _| creso_kit::Task::ready(Err(String::new())),
            setup: |_, _, _| {
                creso_kit::Task::ready(creso_chats_client::protocol::SetupAnswer::NoWindow)
            },
            close_setup: |_| {},
            restore_cwd: |_, _, _, _| None,
            record_turn_activity: |_, _, _| {},
            chat_file_changes: |_, _, _| Task::ready(Vec::new()),
            unsaved_files: |_| BTreeSet::new(),
            is_chat_watched: |_, _, _| false,
            for_phone: |command, cx| {
                if let RemoteCommand::Routine { reply, .. } = command {
                    cx.set_global(Asked(Some(reply)));
                }
            },
            chats_applied: |_, _| {},
            refused: |_, _, _| {},
        });
        crate::test_support::start(cx);
        let ask = EditorCall::Routine {
            workspace_id: "app".into(),
            action: RoutineAction::NewForm,
        };
        call(1, ask, cx);
    });
}

fn waiting(cx: &TestAppContext) -> usize {
    cx.run_until_parked();
    cx.update(|cx| cx.global::<Calls>().0.len())
}

#[creso_kit::test]
fn a_call_ends_with_its_answer(cx: &TestAppContext) {
    start(cx);
    assert_eq!(waiting(cx), 1);
    cx.update(|cx| {
        let reply = cx.global_mut::<Asked>().0.take();
        let answer = Ok(RoutineAnswer::Saved { id: "r".into() });
        assert!(reply.map(|reply| reply.respond(answer)).is_some());
    });
    assert_eq!(waiting(cx), 0);
}

#[creso_kit::test]
fn a_call_ends_with_its_phone_or_the_manager(cx: &TestAppContext) {
    for by_phone in [true, false] {
        start(cx);
        assert_eq!(waiting(cx), 1);
        cx.update(|cx| {
            if by_phone {
                says(1, PhoneSays::End, cx);
            } else {
                lost(cx);
            }
        });
        assert_eq!(waiting(cx), 0, "by the phone: {by_phone}");
    }
}
