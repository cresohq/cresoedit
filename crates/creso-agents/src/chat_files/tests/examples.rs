//! Stored files of every format that was ever used. They must stay readable.

use super::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/chat_files/tests/fixtures")
        .join(name)
}

/// Folder, active and archived chats, number of problems, and the next title.
type Case = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
    usize,
    &'static str,
);

/// `1.0.0` and `4.6.0` were written by these versions. In the damaged ones the active file ends in
/// the second chat, a message of the first chat has no valid role, and the index is cut off.
#[test]
fn every_format_of_the_old_folder_is_taken_over() -> TestResult {
    const FIRST: &str = "codex-1700000000-1";
    const SECOND: &str = "codex-1700000001-2";
    const CURRENT: &[&str] = &[
        "claude-1788000000-1",
        "codex-1788000001-2",
        "cursor-1788000002-3",
    ];
    const ARCHIVED: &str = "claude-1788000003-4";
    let cases: [Case; 6] = [
        ("1.0.0", &[FIRST], &[SECOND], 0, "#4"),
        ("split", &[FIRST], &[SECOND], 0, "#4"),
        ("4.6.0", CURRENT, &[ARCHIVED], 0, "#6"),
        ("damaged-active", &[FIRST], &[], 1, "#2"),
        ("damaged-chat", &[], &[SECOND], 1, "#4"),
        ("damaged-index", CURRENT, &[ARCHIVED], 1, "#6"),
    ];
    for (name, active, archive, problem_count, title) in cases {
        let old = fixture("old").join(name);
        let before = contents(&old)?;
        let dir = tempfile::tempdir()?;
        let mut files = ChatFiles::open(dir.path())?;
        files.take_over_all(&old)?;
        assert_eq!(contents(&old)?, before, "{name}: the old folder changed");
        let list = files.list(project())?.chats;
        for (archived, expected) in [(false, active), (true, archive)] {
            let part = list.iter().filter(|chat| chat.archived == archived);
            let mut found: Vec<_> = part.map(|chat| chat.id.as_str()).collect();
            found.sort_unstable();
            assert_eq!(found, expected, "{name}: archived {archived}");
        }
        for chat in &list {
            let loaded = files.load(project(), &chat.id)?.chat;
            assert_eq!(loaded.messages.len(), chat.message_count, "{name}");
        }
        let problems = files.take_problems();
        assert_eq!(problems.len(), problem_count, "{name}: {problems:?}");
        assert!(problems.iter().all(|p| p.kind == ProblemKind::OldDamaged));
        assert_eq!(files.next_chat_title(project())?, title, "{name}");
    }
    Ok(())
}

#[test]
fn an_image_of_the_first_version_is_still_there() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.take_over(&fixture("old/1.0.0"), project())?;
    let chat = files.load(project(), "codex-1700000000-1")?.chat;
    let chip = chat.messages.first().and_then(|m| m.context_chips.first());
    let image = chip.and_then(|chip| chip.image.as_ref());
    assert!(image.is_some_and(|image| !image.bytes().is_empty()));
    Ok(())
}

/// A folder of format 1. Never write it again: chats of users look like this.
#[test]
fn the_first_format_stays_readable() -> TestResult {
    let dir = tempfile::tempdir()?;
    copy_dir(&fixture("format-1"), dir.path())?;
    let mut files = ChatFiles::open(dir.path())?;
    let list = files.list(project())?;
    let listed: Vec<_> = list
        .chats
        .iter()
        .map(|chat| (chat.id.as_str(), chat.archived, chat.message_count))
        .collect();
    assert_eq!(
        listed,
        [
            ("claude-1788000003-4", true, 2),
            ("claude-1788000000-1", false, 3),
            ("codex-1788000001-2", false, 2),
            ("cursor-1788000002-3", false, 2),
            ("codex-1788000001-2~2", false, 3),
            ("new", false, 2),
        ]
    );
    let unknown = list.unknown_provider.first().map(|chat| &*chat.provider);
    assert_eq!(unknown, Some("future-cli"));
    let waiting = files.load(project(), "claude-1788000000-1")?;
    assert!(waiting.queue_paused);
    assert_eq!(waiting.chat.queue.prompts.len(), 1);
    assert_eq!(waiting.chat.queue.scheduled.len(), 1);
    let copy = files.load(project(), "codex-1788000001-2~2")?;
    assert_eq!(copy.copy_of.as_deref(), Some("codex-1788000001-2"));
    let new = files.load(project(), "new")?;
    assert_eq!(new.being_sent, [2]);
    assert_eq!(texts(&new.chat), ["Hello", "On its way"]);
    // The deleted chat is remembered, and the counter goes on.
    assert!(!files.delete(project(), "deleted")?);
    assert_eq!(files.next_chat_title(project())?, "#7");
    assert_eq!(files.take_problems(), []);
    Ok(())
}
