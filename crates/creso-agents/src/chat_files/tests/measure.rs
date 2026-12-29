//! Compares this store with today's, with 500 chats of 300 messages:
//!
//! ```text
//! cargo test --release -p creso-agents --lib chat_files::tests::measure -- --ignored --nocapture
//! ```

use std::io::Write as _;
use std::time::Instant;

use super::*;
use crate::WorkspaceChatStore;

const CHATS: usize = 500;
const MESSAGES: u64 = 300;

fn large(index: usize) -> StoredChat {
    let mut large = chat(&format!("claude-1700000000-{index}"), &[]);
    let text = "A sentence of an answer, with some code in it. ".repeat(10);
    large.messages = (1..=MESSAGES)
        .map(|id| {
            message(
                id,
                ChatMessageRole::Assistant,
                &format!("{index} {id} {text}"),
            )
        })
        .collect();
    large
}

/// The median of several runs.
fn report(name: &str, mut run: impl FnMut() -> TestResult) -> TestResult {
    let mut times = Vec::new();
    for _ in 0..7 {
        let started = Instant::now();
        run()?;
        times.push(started.elapsed());
    }
    times.sort_unstable();
    let median = times.get(times.len() / 2).copied().unwrap_or_default();
    writeln!(std::io::stderr(), "{name}: {median:.2?}")?;
    Ok(())
}

#[test]
#[ignore = "a measurement, for the release profile"]
fn five_hundred_chats() -> TestResult {
    // On the disk of the build, as the folder for temporary files may be in memory.
    let root = tempfile::tempdir_in(std::env::current_exe()?.parent().ok_or("no parent")?)?;
    let (old, new) = (root.path().join("old"), root.path().join("new"));
    let mut store = WorkspaceChatStore::default();
    for index in 0..CHATS {
        store.upsert(large(index));
    }
    store.save_to(&old, project())?;
    age(&old)?;

    let mut files = ChatFiles::open(&new)?;
    let started = Instant::now();
    files.take_over(&old, project())?;
    writeln!(std::io::stderr(), "takeover: {:.2?}", started.elapsed())?;
    report("takeover without changes", || {
        files.take_over(&old, project())?;
        Ok(())
    })?;

    report("list, today's store", || {
        assert_eq!(
            WorkspaceChatStore::load_from(&old, project()).chats.len(),
            CHATS
        );
        Ok(())
    })?;
    report("list, this store", || {
        assert_eq!(files.list(project())?.chats.len(), CHATS);
        Ok(())
    })?;
    let one = large(7);
    report("save one chat, today's store", || {
        store.upsert(one.clone());
        store.take_persist_snapshot().save_to(&old, project())?;
        Ok(())
    })?;
    report("save one chat, this store", || {
        files.save(project(), &one)?;
        Ok(())
    })?;
    report("load one chat, this store", || {
        files.load(project(), &one.id)?;
        Ok(())
    })
}
