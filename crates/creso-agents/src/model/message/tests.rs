use super::*;

#[test]
fn clearing_other_prompts_preserves_the_selected_prompt_and_its_id() {
    let mut queue = PromptQueue::default();
    let first = queue.enqueue("First".into(), Vec::new());
    let second = queue.enqueue("Second".into(), Vec::new());
    queue.enqueue("Third".into(), Vec::new());

    queue.clear_except(second);
    assert_eq!(queue.len(), 1);
    assert_eq!(queue.iter().next().map(|item| item.id), Some(second));

    queue.clear_except(first);
    assert!(queue.is_empty());
}

#[test]
fn prompt_queue_preserves_fifo_order_and_supports_targeted_removal() {
    let mut queue = PromptQueue::default();
    assert!(queue.is_empty());

    let id1 = queue.enqueue(String::from("First"), Vec::new());
    let id2 = queue.enqueue(String::from("Second"), Vec::new());
    let id3 = queue.enqueue(String::from("Third"), Vec::new());
    assert_eq!(queue.len(), 3);

    let removed = queue.remove(id2);
    assert_eq!(removed.map(|item| item.text), Some(String::from("Second")));
    assert_eq!(queue.len(), 2);

    let first = queue.pop_next();
    assert_eq!(first.as_ref().map(|item| item.id), Some(id1));
    assert_eq!(first.map(|item| item.text), Some(String::from("First")));

    let third = queue.pop_next();
    assert_eq!(third.as_ref().map(|item| item.id), Some(id3));
    assert!(queue.is_empty());
    assert!(queue.pop_next().is_none());
}

#[test]
fn editing_queued_text_preserves_order_and_attachments() {
    let attachment = ContextAttachment {
        label: String::from("main.rs"),
        path: PathBuf::from("src/main.rs"),
        line_range: None,
        snippet: None,
        image: None,
        prompt_skill: false,
        inline_range: None,
    };
    let mut queue = PromptQueue::default();
    let first = queue.enqueue(String::from("First"), Vec::new());
    let second = queue.enqueue(String::from("Second"), vec![attachment.clone()]);

    assert!(!queue.edit_text(first, "  "));
    assert!(queue.edit_text(second, "  Updated\nmessage  "));
    let edited_text = queue
        .iter()
        .find(|item| item.id == second)
        .map(|item| item.text.as_str());
    assert_eq!(edited_text, Some("Updated\nmessage"));
    assert!(queue.edit_text(second, ""));
    assert_eq!(queue.pop_next().map(|item| item.id), Some(first));
    assert_eq!(
        queue.pop_next(),
        Some(QueuedPrompt {
            id: second,
            text: String::new(),
            attachments: vec![attachment],
        })
    );
}

#[test]
fn editing_queued_prompt_updates_inline_attachments_and_deserializes_legacy_json()
-> Result<(), serde_json::Error> {
    let legacy: ContextAttachment = serde_json::from_str(
        r#"{"label":"main.rs","path":"src/main.rs","line_range":null,"snippet":null}"#,
    )?;
    assert_eq!(legacy.inline_range, None);

    let mut queue = PromptQueue::default();
    let id = queue.enqueue(String::from("Before @paste"), vec![legacy.clone()]);
    assert!(!queue.edit(id, "   ", Vec::new()));

    let mut updated = legacy;
    updated.inline_range = Some((6, 12));
    assert!(queue.edit(id, "  See @paste  ", vec![updated.clone()]));
    assert_eq!(
        queue.pop_next(),
        Some(QueuedPrompt {
            id,
            text: String::from("See @paste"),
            attachments: vec![updated],
        })
    );
    Ok(())
}

#[test]
fn editing_plain_text_rebases_inline_tokens_and_keeps_replaced_ones_attached()
-> Result<(), serde_json::Error> {
    let attachment: ContextAttachment = serde_json::from_str(
        r#"{"label":"main.rs","path":"src/main.rs","line_range":null,"snippet":null,"inline_range":[3,11]}"#,
    )?;
    let mut queue = PromptQueue::default();
    let id = queue.enqueue(String::from("Go @main.rs now"), vec![attachment.clone()]);

    assert!(queue.edit_text(id, "Ändere @main.rs now"));
    let shifted = queue.iter().next().and_then(|item| {
        let (start, end) = item.attachments.first()?.inline_range?;
        item.text.get(start..end)
    });
    assert_eq!(shifted, Some("@main.rs"));

    assert!(queue.edit_text(id, "Ändere die Datei now"));
    assert_eq!(
        queue.pop_next(),
        Some(QueuedPrompt {
            id,
            text: String::from("Ändere die Datei now"),
            attachments: vec![ContextAttachment {
                inline_range: None,
                ..attachment
            }],
        })
    );
    Ok(())
}

#[test]
fn restored_queue_keeps_order_and_never_reuses_ids() {
    let mut original = PromptQueue::default();
    let first = original.enqueue("First".into(), Vec::new());
    let second = original.enqueue("Second".into(), Vec::new());
    original.remove(first);
    let third = original.enqueue("Third".into(), Vec::new());

    let mut restored = PromptQueue::from_prompts(original.iter().cloned().collect());
    assert_eq!(restored, original);
    let next = restored.enqueue("Fourth".into(), Vec::new());
    assert!(next > second && next > third);
    let texts: Vec<_> = restored.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(texts, ["Second", "Third", "Fourth"]);
}

#[test]
fn requeued_prompt_goes_first_and_keeps_its_id() {
    let mut queue = PromptQueue::default();
    let first = queue.enqueue("First".into(), Vec::new());
    let second = queue.enqueue("Second".into(), Vec::new());
    let steered = queue.remove(second);
    assert_eq!(steered.as_ref().map(|item| item.id), Some(second));

    if let Some(steered) = steered {
        queue.requeue_front(steered);
    }
    let order: Vec<u64> = queue.iter().map(|item| item.id).collect();
    assert_eq!(order, [second, first]);
    assert!(queue.enqueue("Third".into(), Vec::new()) > second);
}

#[test]
fn enqueue_front_places_new_prompt_ahead_of_existing_items() {
    let mut queue = PromptQueue::default();
    let first = queue.enqueue("Follow up".into(), Vec::new());
    let front = queue.enqueue_front("continue".into(), Vec::new());
    assert!(front > first);
    let texts: Vec<&str> = queue.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(texts, ["continue", "Follow up"]);
}

#[test]
fn reply_author_round_trips_and_falls_back_for_older_chats() -> Result<(), serde_json::Error> {
    let legacy = r#"{"id":1,"role":"Assistant","text":"Hi","thinking":"","tool_calls":[],"context_chips":[],"is_streaming":false}"#;
    let message: ChatMessage = serde_json::from_str(legacy)?;
    assert_eq!(message.provider, None);
    assert_eq!(
        message.author_provider(ProviderId::Claude),
        ProviderId::Claude
    );

    let stamped = ChatMessage {
        provider: Some(ProviderId::Codex),
        ..message
    };
    let restored: ChatMessage = serde_json::from_str(&serde_json::to_string(&stamped)?)?;
    assert_eq!(
        restored.author_provider(ProviderId::Claude),
        ProviderId::Codex
    );

    let newer = legacy.replace(
        "\"is_streaming\"",
        "\"provider\":\"future\",\"is_streaming\"",
    );
    let message: ChatMessage = serde_json::from_str(&newer)?;
    assert_eq!(message.author_provider(ProviderId::Pi), ProviderId::Pi);
    Ok(())
}
