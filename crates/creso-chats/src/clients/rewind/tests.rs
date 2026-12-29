//! A rewind for a program that has neither the files nor the editor.

use creso_agents::hub::SessionCommand;
use creso_agents::{AgentEvent, ProviderId, RewindPreview};
use creso_chats_client::protocol::{Answer, ChatAction, RewoundPrompt};
use serde_json::json;

use super::super::tests::client::{TestClient, TestResult};
use super::super::tests::connections::Stage;
use crate::agent_registry::AgentRegistry;
use crate::words::ChatError;

/// Lets the logic work, which also reads files, and returns its answer.
fn ask(
    stage: &Stage,
    client: &mut TestClient,
    chat_id: &str,
    action: ChatAction,
    agent: impl Fn() -> bool,
) -> TestResult<Result<Answer, ChatError>> {
    let (number, answer) = stage
        .host
        .update(|cx| client.act(&stage.project, chat_id, action, cx))?;
    if let Some(answer) = answer {
        return Ok(answer);
    }
    for _ in 0..500 {
        let _ = agent();
        for applied in stage.exchange(&mut [client])? {
            for (answered, answer) in applied.replies {
                if answered == number {
                    return Ok(answer);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Err("no answer".into())
}

#[test]
fn a_rewind_restores_the_files_the_user_confirmed_and_goes_on() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    let made = stage.project.join("made.txt");
    std::fs::write(&made, "new")?;
    let checkpoint = serde_json::from_value(json!({
        "thread_id": "remote", "turn_id": "turn", "untracked_tools": false,
        "changes": [{ "path": made, "kind": "Create", "diff": "new" }],
    }))?;
    let message = stage.host.update(|cx| {
        AgentRegistry::with_session_mut(&stage.project, id, cx, |chat| {
            chat.provider = ProviderId::Codex;
            let first = std::sync::Arc::make_mut(chat.messages.first_mut()?);
            first.checkpoint = Some(checkpoint);
            Some(first.id)
        })
    });
    let message = message.flatten().ok_or("no message")?;
    let _ = stage.agents.commands(id);
    let mut client = stage.connect()?;
    let agent = || {
        for command in stage.agents.commands(id) {
            if let SessionCommand::Rewind { plan, result } = command {
                return result.try_send(Ok(plan)).is_ok();
            }
        }
        false
    };

    let looks = ChatAction::PreviewRewind { message };
    let Ok(Answer::RewindPreview(preview)) = ask(&stage, &mut client, &chat_id, looks, agent)?
    else {
        return Err("no preview".into());
    };
    assert_eq!((preview.files, preview.conflicts.len()), (1, 0));
    let rewind = |preview: RewindPreview| ChatAction::Rewind {
        message,
        preview,
        prompt: Some(RewoundPrompt {
            text: "once more".into(),
            attachments: Vec::new(),
            send: true,
            keep: true,
        }),
    };

    // Somebody edits the file before the user confirms.
    std::fs::write(&made, "edited")?;
    let refused = ask(
        &stage,
        &mut client,
        &chat_id,
        rewind(preview.clone()),
        agent,
    )?;
    let Ok(Answer::RewindPreview(now)) = refused else {
        return Err(format!("nothing may happen unasked: {refused:?}").into());
    };
    assert_eq!((now.files, now.conflicts.len()), (0, 1));
    let locked = |stage: &Stage| {
        stage.host.update(|cx| {
            let registry = cx.global::<AgentRegistry>();
            let project = registry.workspaces.get(&stage.project);
            project.and_then(|project| Some(project.session(id)?.rewinding))
        })
    };
    assert_eq!(locked(&stage), Some(false));
    assert_eq!(std::fs::read_to_string(&made)?, "edited");

    std::fs::write(&made, "new")?;
    let done = ask(&stage, &mut client, &chat_id, rewind(preview), agent)?;
    let Ok(Answer::Rewound { result, sent }) = done else {
        return Err(format!("{done:?}").into());
    };
    assert_eq!((result.restored.len(), sent), (1, true));
    assert!(!made.exists());
    assert_eq!(locked(&stage), Some(false));
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    let texts: Vec<_> = chat.messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts, ["once more"]);
    Ok(())
}
