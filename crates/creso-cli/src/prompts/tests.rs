use super::{PendingPrompt, PromptQueue, Synced};
use crate::client::testing::{permission, plan};

fn asks(id: &str, title: &str) -> PendingPrompt {
    PendingPrompt::Permission(permission(id, title))
}

fn plans(id: &str, name: &str) -> PendingPrompt {
    PendingPrompt::Plan(plan(id, name))
}

fn front(queue: &PromptQueue) -> String {
    queue.render_front().unwrap_or_default()
}

#[test]
fn queued_plan_repeats_the_question_of_the_open_permission() {
    let mut queue = PromptQueue::default();
    queue.sync(vec![asks("p1", "Delete files")]);
    assert!(front(&queue).contains("Delete files"));

    let synced = queue.sync(vec![
        asks("p1", "Delete files"),
        plans("plan-1", "Refactor"),
    ]);
    let queued = Synced {
        queued: true,
        ..Synced::default()
    };
    assert_eq!(synced, queued);
    let notice = queue.render_queued();
    assert!(notice.contains("[request queued] (1 waiting"));
    assert!(!notice.contains("Accept plan?"));
    assert!(notice.ends_with("Choose option number or 'n' to deny (default: deny): "));
}

#[test]
fn the_open_request_stays_in_front_when_others_come() {
    let mut queue = PromptQueue::default();
    queue.sync(vec![plans("same-id", "First plan")]);
    // The chat always lists permissions first.
    let synced = queue.sync(vec![
        asks("same-id", "Command"),
        plans("same-id", "First plan"),
    ]);
    assert!(!synced.front && synced.queued);
    assert!(front(&queue).contains("First plan"));
    let synced = queue.sync(vec![asks("same-id", "Command")]);
    assert!(synced.front && synced.closed);
    assert!(front(&queue).contains("Command"));
}

#[test]
fn repeated_request_updates_in_place() {
    let mut queue = PromptQueue::default();
    queue.sync(vec![asks("p1", "First"), asks("p2", "Second")]);
    let again = vec![asks("p1", "First updated"), asks("p2", "Second updated")];
    assert_eq!(queue.sync(again), Synced::default());
    assert!(front(&queue).contains("First updated (1 more queued)"));
}

#[test]
fn an_answered_request_is_gone_before_the_chat_says_so() {
    let mut queue = PromptQueue::default();
    let both = || vec![asks("p1", "First"), asks("p2", "Second")];
    queue.sync(both());
    queue.note_answer("p1");
    let synced = queue.sync(both());
    assert!(synced.front && !synced.closed, "{synced:?}");
    assert!(front(&queue).contains("Second"));
    assert_eq!(
        queue.sync(both()),
        Synced::default(),
        "it does not come back"
    );
    // The agent may use the same id again later.
    queue.sync(Vec::new());
    assert!(queue.sync(vec![asks("p1", "Third")]).front);
}
