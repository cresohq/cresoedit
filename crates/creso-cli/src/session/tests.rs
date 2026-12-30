use creso_agents::{AgentRunState, ApprovalMode, ProviderId};
use creso_chats_client::connection::LineEnd;
use creso_chats_client::protocol::{Answer, ChatAction, Outcome};
use creso_chats_client::words::ChatError;

use super::{Next, Plain};
use crate::chat_settings::ChatSettings;
use crate::client::testing::{
    Rig, Shows, TestResult, allowed, assistant, decided, permission, plan, user,
};
use crate::client::{Client, Goal};

impl Shows for Plain<'_> {
    fn client(&mut self) -> &mut Client {
        &mut self.client
    }
}

/// A chat as plain text, and what it printed until now.
struct Shown<'a> {
    rig: Rig<Plain<'a>>,
}

/// Lets `test` use a chat that is ready.
fn with_chat(provider: ProviderId, test: impl FnOnce(&mut Shown<'_>) -> TestResult) -> TestResult {
    with(Rig::ready(provider), test)
}

fn with(rig: Rig, test: impl FnOnce(&mut Shown<'_>) -> TestResult) -> TestResult {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let rig = rig.shown_by(|client| Plain::new(client, &mut out, &mut err));
    test(&mut Shown { rig })
}

impl Shown<'_> {
    fn next(&mut self) -> Next {
        self.rig.view.follow()
    }

    fn types(&mut self, line: &str) -> Next {
        let next = self.rig.view.take_line(line);
        if next == Next::GoOn {
            self.next()
        } else {
            next
        }
    }

    /// The manager did everything it was asked for.
    fn does_all(&mut self) {
        for (number, _) in self.rig.commands() {
            self.rig.answer(number, Outcome::Done(Answer::Nothing));
        }
    }
}

#[test]
fn answers_go_to_the_prompt_on_screen_when_plans_and_permissions_mix() -> TestResult {
    with_chat(ProviderId::Claude, |shown| {
        shown
            .rig
            .change(|info| info.pending_plan = Some(plan("plan", "Plan")));
        shown.next();
        shown.rig.asks(vec![permission("p1", "Delete")]);
        shown.next();
        for (line, answers) in [
            ("huh?", vec![]),
            ("y", vec![decided("plan", true)]),
            ("maybe", vec![]),
            ("n", vec![allowed("p1", "reject_once")]),
        ] {
            shown.types(line);
            assert_eq!(shown.rig.actions(), answers, "{line}");
        }
        shown.types("and now?");
        assert_eq!(shown.rig.sent(), ["and now?"]);
        Ok(())
    })
}

#[test]
fn leaving_does_not_stop_the_agent() -> TestResult {
    with_chat(ProviderId::Claude, |shown| {
        shown.types("Go");
        shown.rig.works();
        shown.rig.asks(vec![permission("p1", "Delete")]);
        shown.rig.actions();
        assert_eq!(shown.types("/quit"), Next::Leave);
        assert_eq!(shown.rig.actions(), []);
        Ok(())
    })
}

#[test]
fn piped_input_ends_with_the_answer() -> TestResult {
    with_chat(ProviderId::Claude, |shown| {
        shown.types("Go");
        shown.rig.view.is_over = true;
        assert_eq!(shown.next(), Next::GoOn, "the message is on its way");
        shown.does_all();
        shown.rig.works();
        shown.rig.says(vec![user(1, "Go"), assistant(2, "Done")]);
        assert_eq!(shown.next(), Next::GoOn, "the agent works");
        shown.rig.rests();
        assert_eq!(shown.next(), Next::Done);
        Ok(())
    })
}

#[test]
fn a_request_after_the_input_ended_is_denied() -> TestResult {
    with_chat(ProviderId::Claude, |shown| {
        shown.types("Go");
        shown.does_all();
        shown.rig.works();
        shown.rig.view.is_over = true;
        shown.rig.asks(vec![permission("p1", "Delete")]);
        assert_eq!(shown.next(), Next::GoOn);
        assert_eq!(shown.rig.actions(), [allowed("p1", "reject_once")]);
        Ok(())
    })
}

#[test]
fn piped_input_fails_when_a_message_is_refused_or_taken_back_after_a_save_error() -> TestResult {
    for refused in [true, false] {
        with_chat(ProviderId::Claude, |shown| {
            shown.types("Go");
            let (number, _) = shown.rig.numbered_actions().pop().ok_or("no send")?;
            if refused {
                shown
                    .rig
                    .answer(number, Outcome::Refused(ChatError::ChatGone));
            } else {
                shown.rig.answer(number, Outcome::Done(Answer::Nothing));
                shown.rig.change(|info| {
                    info.run_state = AgentRunState::Error;
                    info.last_error = Some(ChatError::Message("save failed".into()));
                    info.prompt_queue.enqueue("Go".into(), Vec::new());
                });
            }
            shown.rig.view.is_over = true;
            assert!(matches!(shown.next(), Next::Fail(_)), "refused={refused}");
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn what_went_wrong_ends_with_a_failure() -> TestResult {
    let failure = |next: Next| match next {
        Next::Fail(reason) => reason,
        next => format!("{next:?}"),
    };
    with_chat(ProviderId::Claude, |shown| {
        shown.rig.change(|info| {
            info.last_error = Some(ChatError::Message(String::from("binary crashed")));
            info.run_state = AgentRunState::Error;
            info.hub_connected = false;
        });
        assert_eq!(failure(shown.next()), "binary crashed");
        Ok(())
    })?;
    with_chat(ProviderId::Claude, |shown| {
        shown.types("Go");
        shown.does_all();
        shown.rig.view.is_over = true;
        shown.rig.works();
        shown.rig.says(vec![user(1, "Go")]);
        shown.rig.ends(LineEnd::Lost);
        assert_eq!(shown.next(), Next::GoOn, "it connects again");
        shown.rig.rests_later();
        shown.rig.connect();
        shown.rig.loads(true);
        shown.rig.says(vec![user(1, "Go")]);
        assert!(failure(shown.next()).contains("while the agent was working"));
        Ok(())
    })?;
    let settings = ChatSettings::new(ProviderId::Claude, None, None, None);
    with(Rig::new(Goal::New, settings), |shown| {
        let version = String::from("9.0.0");
        shown.rig.ends(LineEnd::UpdateThisProgram(version));
        assert!(failure(shown.next()).contains("cresocli update"));
        Ok(())
    })
}

#[test]
fn mode_and_effort_change_the_session_and_answer_nothing() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    {
        let rig = Rig::ready(ProviderId::Codex);
        let rig = rig.shown_by(|client| Plain::new(client, &mut out, &mut err));
        let mut shown = Shown { rig };
        shown.rig.asks(vec![permission("p1", "Delete")]);
        shown.next();
        for line in ["/mode full-auto", "/mode", "/mode plan", "/effort high"] {
            shown.types(line);
        }
        let mode = ApprovalMode::AutoApprove;
        assert_eq!(shown.rig.actions(), [ChatAction::OwnApproval { mode }]);
        assert!(shown.rig.view.client.prompts.front().is_some());
    }
    let out = String::from_utf8_lossy(&out);
    for part in [
        "WARNING: Full Auto",
        "full-auto (available: ask, auto, full-auto)",
        "Codex has no plan mode",
        "Codex has no effort levels",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    assert_eq!(err, [] as [u8; 0]);
}

#[test]
fn a_chat_that_goes_on_prints_only_what_is_new() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    {
        let settings = ChatSettings::new(ProviderId::Claude, None, None, None);
        let mut rig = Rig::new(Goal::Open(String::from("chat")), settings);
        rig.connect();
        rig.loads(true);
        rig.says(vec![user(1, "Earlier"), assistant(2, "Old answer")]);
        let mut rig = rig.shown_by(|client| Plain::new(client, &mut out, &mut err));
        rig.view.follow();
        rig.says(vec![
            user(1, "Earlier"),
            assistant(2, "Old answer"),
            user(3, "From the phone"),
        ]);
        rig.view.follow();
    }
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("[chat] A chat"), "{out}");
    assert!(!out.contains("Old answer"), "{out}");
    assert!(out.contains("[message] From the phone"), "{out}");
}

/// What the chat gets from reading `stdin` to its end.
fn read_stdin(
    stdin: impl std::io::BufRead + Send + 'static,
) -> Result<Vec<String>, std::io::Error> {
    let (tx, rx) = std::sync::mpsc::channel();
    super::spawn_stdin_reader(stdin, tx)?;
    Ok(rx
        .iter()
        .map(|message| match message {
            super::LoopMessage::Input(line) => line.trim().to_owned(),
            super::LoopMessage::Unreadable(reason) => format!("unreadable: {reason}"),
            super::LoopMessage::Eof => String::from("end"),
            super::LoopMessage::Link(_) | super::LoopMessage::Signal => String::from("other"),
        })
        .collect())
}

#[test]
fn a_line_that_is_not_utf8_is_reported_and_reading_goes_on() -> Result<(), std::io::Error> {
    let seen = read_stdin(std::io::Cursor::new(
        // Windows PowerShell starts what it pipes with a byte order mark.
        b"\xef\xbb\xbfone\n\xff\xfe\ntwo\n".to_vec(),
    ))?;
    let unreadable = "unreadable: the line is not UTF-8 text and was not sent";
    assert_eq!(seen, ["one", unreadable, "two", "end"]);
    Ok(())
}

#[test]
fn input_that_breaks_off_is_reported_and_ends_the_chat() -> Result<(), std::io::Error> {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("terminal is gone"))
        }
    }
    let seen = read_stdin(std::io::BufReader::new(std::io::Read::chain(
        std::io::Cursor::new("one\n"),
        Broken,
    )))?;
    assert_eq!(seen, ["one", "unreadable: terminal is gone", "end"]);
    Ok(())
}
