//! Chat patches and the flow control of one session.

use std::collections::BTreeMap;
use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, ProviderId, UsageSnapshot};
use proptest::prelude::*;
use serde_json::{Value, json};

use super::{LiveChat, MAX_UNCONFIRMED, SentChat, patch};
use crate::protocol::{
    ChatDetailDto, ChatSummaryDto, RemoteRunState, ServerEvent, WorkspaceSnapshot,
};
use crate::state::RemoteBridge;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The same rules as `applyPatch` in `web/chat_live.js`.
pub(crate) fn apply(value: &Value, patch: &Value) -> Option<Value> {
    if let Some(value) = patch.get("v") {
        return Some(value.clone());
    }
    if let Some(added) = patch.get("a") {
        return Some(json!(format!("{}{}", value.as_str()?, added.as_str()?)));
    }
    if let Some(changed) = patch.get("o") {
        let mut next = value.as_object()?.clone();
        for key in patch
            .get("x")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            next.remove(key.as_str()?);
        }
        for (key, entry) in changed.as_object()? {
            let patched = apply(next.get(key).unwrap_or(&Value::Null), entry)?;
            next.insert(key.clone(), patched);
        }
        return Some(Value::Object(next));
    }
    let len = usize::try_from(patch.get("n")?.as_u64()?).ok()?;
    let mut next = value.as_array()?.clone();
    next.truncate(len);
    for entry in patch.get("l")?.as_array()? {
        let index = usize::try_from(entry.get(0)?.as_u64()?).ok()?;
        let patched = apply(next.get(index).unwrap_or(&Value::Null), entry.get(1)?)?;
        match next.get_mut(index) {
            Some(slot) => *slot = patched,
            None => next.push(patched),
        }
    }
    (next.len() == len).then_some(Value::Array(next))
}

fn message(id: u64, text: &str) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id,
        role: ChatMessageRole::Assistant,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: true,
        created_at_secs: None,
        provider: None,
    })
}

pub(crate) fn chat(texts: &[&str]) -> ChatDetailDto {
    ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("c"),
            workspace_id: String::from("w"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::from("Default"),
            title: String::from("#1"),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Working,
            has_pending_permission: false,
            has_pending_plan: false,
            archived: false,
            message_count: texts.len(),
            updated_at_secs: 10,
            last_error: None,
            background_task_count: 0,
            background_wakeup: None,
            usage_limit_continue_at_secs: None,
        },
        messages: (0..)
            .zip(texts)
            .map(|(id, text)| message(id, text))
            .collect(),
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
        queued_prompts: Vec::new(),
        queue_items: Vec::new(),
        scheduled_items: Vec::new(),
        connecting_prompt_id: None,
        offers_steering: false,
        can_steer: false,
        background_tasks: Vec::new(),
        supports_images: None,
        approval_mode: None,
        switch: None,
        usage: UsageSnapshot::default(),
        usage_limits: Vec::new(),
    }
}

/// Makes `detail` the only chat of workspace `w`.
pub(crate) fn sync(bridge: &RemoteBridge, detail: ChatDetailDto) {
    let workspace = WorkspaceSnapshot {
        active_chats: vec![detail],
        ..WorkspaceSnapshot::default()
    };
    bridge.sync_workspaces(BTreeMap::from([(String::from("w"), workspace)]));
}

fn bridge() -> Result<(tempfile::TempDir, RemoteBridge), std::io::Error> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    Ok((dir, bridge))
}

fn live(sent: Option<SentChat>) -> LiveChat {
    LiveChat::new(7, String::from("w"), String::from("c"), sent)
}

fn delta(event: Option<ServerEvent>) -> Result<(u64, Value), &'static str> {
    match event {
        Some(ServerEvent::ChatDelta {
            watch: 7,
            seq,
            patch,
        }) => Ok((seq, patch)),
        _ => Err("expected a chat delta"),
    }
}

#[test]
fn streamed_text_sends_only_the_new_part() -> TestResult {
    let (_dir, bridge) = bridge()?;
    let long = "x".repeat(50_000);
    let before = chat(&[&long, "Hel"]);
    let after = chat(&[&long, "Hello"]);
    let mut live = live(Some(SentChat::new(before.clone())?));

    sync(&bridge, after.clone());
    let (seq, patch) = delta(live.next_update(&bridge))?;
    assert_eq!(seq, 1);
    assert!(patch.to_string().len() < 100, "{patch}");
    assert_eq!(
        apply(&serde_json::to_value(before)?, &patch),
        Some(serde_json::to_value(after)?)
    );
    assert!(live.next_update(&bridge).is_none(), "nothing changed since");
    Ok(())
}

#[test]
fn without_a_loaded_state_the_first_update_is_the_whole_chat() -> TestResult {
    let (_dir, bridge) = bridge()?;
    let detail = chat(&["hi"]);
    sync(&bridge, detail.clone());
    let (_, patch) = delta(live(None).next_update(&bridge))?;
    assert_eq!(
        apply(&Value::Null, &patch),
        Some(serde_json::to_value(detail)?)
    );
    Ok(())
}

#[test]
fn fields_that_appear_and_disappear_are_patched() -> TestResult {
    let (_dir, bridge) = bridge()?;
    let mut with_images = chat(&["a", "b"]);
    with_images.supports_images = Some(true);
    let without = chat(&["a"]);
    for (from, to) in [(&with_images, &without), (&without, &with_images)] {
        sync(&bridge, to.clone());
        let mut live = live(Some(SentChat::new(from.clone())?));
        let (_, patch) = delta(live.next_update(&bridge))?;
        assert_eq!(
            apply(&serde_json::to_value(from)?, &patch),
            Some(serde_json::to_value(to)?)
        );
    }
    Ok(())
}

#[test]
fn a_slow_client_pauses_updates_until_it_confirms() -> TestResult {
    let (_dir, bridge) = bridge()?;
    let mut live = live(Some(SentChat::new(chat(&[""]))?));
    let mut text = String::new();
    while live.can_send() {
        text.push('a');
        sync(&bridge, chat(&[&text]));
        delta(live.next_update(&bridge))?;
    }
    assert_eq!(live.seq, MAX_UNCONFIRMED);

    live.confirm(6, 1);
    assert!(!live.can_send(), "belongs to another watch");
    live.confirm(7, 1);
    assert!(live.can_send());
    live.confirm(7, 99);
    assert_eq!(live.confirmed, live.seq, "never ahead of what was sent");
    Ok(())
}

#[test]
fn a_loaded_state_fits_only_its_chat_and_only_once() -> TestResult {
    let (_dir, bridge) = bridge()?;
    let base = SentChat::new(chat(&["hi"]))?;
    let id = bridge
        .remember_live_base("w", "c", base)
        .ok_or("no base ID")?;
    assert!(bridge.take_live_base("w", "other", &id).is_none());
    assert!(bridge.take_live_base("w", "c", &id).is_some());
    assert!(bridge.take_live_base("w", "c", &id).is_none());
    Ok(())
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<u32>().prop_map(Value::from),
        "[aä👋]{0,4}".prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map("[a-c]", inner, 0..4)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn a_patch_always_leads_to_the_new_value(old in json_value(), new in json_value()) {
        if let Some(patch) = patch::diff(&old, &new) {
            prop_assert_eq!(apply(&old, &patch), Some(new));
        } else {
            prop_assert_eq!(old, new);
        }
    }
}
