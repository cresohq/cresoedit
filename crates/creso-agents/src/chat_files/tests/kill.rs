//! Ends a program with the lock at random moments, like a crash, and looks at what is left.
//!
//! The program is this test binary: [`child`] does the work when the parent asks for it.

use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use super::moving::{Work, chats_of};
use super::*;
use crate::WorkspaceChatStore;

const JOB: &str = "CRESO_CHAT_FILES_TEST_JOB";
const FOLDER: &str = "CRESO_CHAT_FILES_TEST_FOLDER";
const LOG: &str = "CRESO_CHAT_FILES_TEST_LOG";

/// Rounds of each of the two tests. On a real disk every one takes about a tenth of a second.
const ROUNDS: usize = 105;
const PATIENCE: Duration = Duration::from_secs(30);

/// A child process that writes what it has finished to a file, one line at a time.
struct Program {
    child: Child,
    log: PathBuf,
}

impl Program {
    fn start(job: &str, folder: &Path, log: &Path) -> TestResult<Self> {
        fs::write(log, b"")?;
        let child = Command::new(std::env::current_exe()?)
            .args(["--exact", "chat_files::tests::kill::child"])
            .env(JOB, job)
            .env(FOLDER, folder)
            .env(LOG, log)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            child,
            log: log.to_path_buf(),
        })
    }

    /// Waits until it has finished something, and returns that line.
    fn first_line(&mut self) -> TestResult<String> {
        let started = Instant::now();
        loop {
            if let Some(line) = self.lines()?.into_iter().next() {
                return Ok(line);
            }
            if started.elapsed() > PATIENCE || self.child.try_wait()?.is_some() {
                return Err("the other program did not get to work".into());
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    fn lines(&self) -> TestResult<Vec<String>> {
        let text = fs::read_to_string(&self.log)?;
        // The last line may not be finished.
        let whole = text.rsplit_once('\n').map_or("", |(whole, _)| whole);
        Ok(whole.lines().map(str::to_owned).collect())
    }

    fn kill(&mut self) -> TestResult {
        self.child.kill()?;
        self.child.wait()?;
        Ok(())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

/// Does what the parent process asked for; nothing in a normal test run.
#[test]
fn child() -> TestResult {
    let Some(job) = std::env::var_os(JOB) else {
        return Ok(());
    };
    let folder = PathBuf::from(std::env::var_os(FOLDER).ok_or("no folder")?);
    let log = std::env::var_os(LOG).ok_or("no log")?;
    let mut log = fs::File::options().append(true).open(log)?;
    let mut confirm = |line: String| log.write_all(format!("{line}\n").as_bytes());
    let mut files = match ChatFiles::open(&folder.join("chats")) {
        Ok(files) => files,
        Err(ChatFilesError::InUse(_)) => return Ok(confirm(String::from("in use"))?),
        Err(err) => return Err(err.into()),
    };
    if job == "take over" {
        confirm(String::from("ready"))?;
        files.take_over(&folder.join("agent-chats"), project())?;
        confirm(String::from("done"))?;
        return Ok(());
    }
    if job == "move" {
        let work = Work::new(&folder)?;
        confirm(String::from("ready"))?;
        files.begin_move(&work.old, &[work.renamed()], &[])?;
        fs::rename(work.app(), work.shop())?;
        files.finish_move()?;
        confirm(String::from("done"))?;
        return Ok(());
    }
    // Saves until it is killed. The first chat goes on where the last program stopped.
    let mut version = newest_version(&mut files)?;
    loop {
        version += 1;
        files.save(project(), &numbered(version))?;
        confirm(format!("saved {version}"))?;
    }
}

fn newest_version(files: &mut ChatFiles) -> TestResult<u64> {
    let list = files.list(project())?;
    let newest = list.chats.iter().map(|chat| chat.updated_at_secs).max();
    Ok(newest.unwrap_or_default())
}

/// The chat that is saved as number `version`: one of five, with a text that tells whether it is
/// complete.
fn numbered(version: u64) -> StoredChat {
    let text = format!("{version} ").repeat(usize::try_from(version % 700).unwrap_or(1));
    let mut chat = chat(&format!("chat-{}", version % 5), &[&text, "end"]);
    chat.updated_at_secs = version;
    chat
}

/// A random time up to `limit`.
fn random_wait(limit: Duration) -> TestResult<Duration> {
    let part = u32::from(u16::try_from(getrandom::u64()? % 1000)?);
    Ok(limit * part / 1000)
}

#[test]
fn nothing_confirmed_is_lost_when_a_program_is_killed_while_saving() -> TestResult {
    let root = tempfile::tempdir()?;
    let log = root.path().join("log");
    let mut confirmed = 0;
    for round in 0..ROUNDS {
        let mut program = Program::start("save", root.path(), &log)?;
        program.first_line()?;
        std::thread::sleep(random_wait(Duration::from_millis(8))?);
        program.kill()?;
        for line in program.lines()? {
            let version = line.strip_prefix("saved ").ok_or("unexpected line")?;
            confirmed = version.parse()?;
        }

        let mut files = ChatFiles::open(&root.path().join("chats"))?;
        let newest = newest_version(&mut files)?;
        // One more may have been written without being confirmed.
        assert!(
            newest == confirmed || newest == confirmed + 1,
            "round {round}: {confirmed} was confirmed, {newest} is there"
        );
        for version in newest.saturating_sub(4).max(1)..=newest {
            let expected = numbered(version);
            let saved = files.load(project(), &expected.id)?.chat;
            assert_eq!(saved, expected, "round {round}");
        }
        assert_eq!(files.take_problems(), [], "round {round}");
        assert_eq!(fs::read_dir(files.tmp_dir())?.count(), 0);
    }
    Ok(())
}

/// Old chats that were taken over once and then went on here, there, or in both places.
fn prepare(folder: &Path) -> TestResult {
    let old = folder.join("agent-chats");
    let name = |index: usize| format!("chat-{index}");
    let filler = "text ".repeat(300);
    let mut store = WorkspaceChatStore::default();
    for index in 0..24 {
        store.upsert(chat(&name(index), &[&filler]));
        if index % 4 == 0 {
            assert!(store.archive(&name(index)));
        }
    }
    store.save_to(&old, project())?;
    let mut files = ChatFiles::open(&folder.join("chats"))?;
    files.take_over(&old, project())?;
    for index in 0..8 {
        files.save(project(), &chat(&name(index), &[&filler, "here"]))?;
    }
    assert!(files.delete(project(), &name(20))?);
    for index in 4..36 {
        store.upsert(chat(&name(index), &[&filler, "there"]));
    }
    for index in (0..36).step_by(3) {
        assert!(store.archive(&name(index)));
    }
    store.save_to(&old, project())?;
    age(&old)
}

#[test]
fn a_takeover_that_is_killed_ends_like_one_that_is_not() -> TestResult {
    let start = tempfile::tempdir()?;
    prepare(start.path())?;
    let old_before = contents(&start.path().join("agent-chats"))?;

    let whole = tempfile::tempdir()?;
    copy_dir(start.path(), whole.path())?;
    // The dates belong to what the store remembers.
    age(&whole.path().join("agent-chats"))?;
    let mut files = ChatFiles::open(&whole.path().join("chats"))?;
    let started = Instant::now();
    let result = files.take_over(&whole.path().join("agent-chats"), project())?;
    let duration = started.elapsed();
    drop(files);
    assert!(!result.added.is_empty() && !result.updated.is_empty() && !result.copies.is_empty());
    let expected = chats_in(whole.path())?;

    let mut folder = tempfile::tempdir()?;
    let mut fresh = true;
    for round in 0..ROUNDS {
        if fresh {
            folder = tempfile::tempdir()?;
            copy_dir(start.path(), folder.path())?;
            age(&folder.path().join("agent-chats"))?;
        }
        let mut program = Program::start("take over", folder.path(), &folder.path().join("log"))?;
        program.first_line()?;
        std::thread::sleep(random_wait(duration)?);
        program.kill()?;

        let mut files = ChatFiles::open(&folder.path().join("chats"))?;
        for chat in files.list(project())?.chats {
            files.load(project(), &chat.id)?;
        }
        // Killed once, twice, or three times before it gets to the end.
        fresh = round % 3 == 2;
        if fresh {
            files.take_over(&folder.path().join("agent-chats"), project())?;
        }
        assert_eq!(files.take_problems(), [], "round {round}");
        drop(files);
        if fresh {
            assert!(chats_in(folder.path())? == expected, "round {round}");
        }
        assert!(
            contents(&folder.path().join("agent-chats"))? == old_before,
            "round {round}: the old folder changed"
        );
    }
    Ok(())
}

#[test]
fn chats_are_there_once_when_a_program_is_killed_while_a_folder_is_renamed() -> TestResult {
    let mut duration = Duration::from_millis(20);
    let mut moved = 0;
    for round in 0..ROUNDS / 3 {
        let root = tempfile::tempdir()?;
        let work = Work::new(root.path())?;
        let mut files = work.fill()?;
        let mut expected = vec![String::from("new"), String::from("old")];
        for index in 0..20 {
            let mut more = chat(&format!("more-{index:02}"), &["hello"]);
            more.cwd = work.app();
            files.save(&work.app(), &more)?;
            expected.push(more.id);
        }
        expected.sort_unstable();
        drop(files);
        let started = Instant::now();
        let mut program = Program::start("move", root.path(), &root.path().join("log"))?;
        program.first_line()?;
        std::thread::sleep(random_wait(duration)?);
        program.kill()?;
        if program.lines()?.len() == 2 {
            duration = duration.min(started.elapsed());
        }

        let mut files = ChatFiles::open(&work.new)?;
        let is_renamed = work.shop().exists();
        moved += usize::from(is_renamed);
        if !is_renamed {
            // A slow disk needs more time to get to the later steps.
            duration = duration * 5 / 4;
        }
        let (here, gone) = if is_renamed {
            (work.shop(), work.app())
        } else {
            fs::create_dir_all(work.app())?;
            (work.app(), work.shop())
        };
        assert_eq!(chats_of(&mut files, &here)?, expected, "round {round}");
        assert_eq!(
            chats_of(&mut files, &gone)?,
            [] as [&str; 0],
            "round {round}"
        );
        for id in &expected {
            let saved = files.load(&here, id)?.chat;
            assert!(saved.cwd.starts_with(&here), "round {round}: {id}");
        }
        // The old folder brings nothing back in either place.
        files.take_over(&work.old, &work.app())?;
        files.take_over(&work.old, &work.shop())?;
        assert_eq!(chats_of(&mut files, &here)?, expected, "round {round}");
        assert_eq!(files.take_problems(), [], "round {round}");
    }
    assert!(moved > 0, "it was always killed too early");
    Ok(())
}

/// All chat files. What the store remembers about the old files has their dates in it.
fn chats_in(folder: &Path) -> TestResult<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = contents(&folder.join("chats"))?;
    files.retain(|path, _| !path.ends_with(super::super::takeover::LEDGER));
    Ok(files)
}

#[test]
fn of_several_programs_at_once_only_one_writes() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut programs = Vec::new();
    for index in 0..4 {
        let log = root.path().join(format!("log-{index}"));
        programs.push(Program::start("save", root.path(), &log)?);
    }
    let mut writing = Vec::new();
    for program in &mut programs {
        writing.push(program.first_line()? != "in use");
    }
    assert_eq!(writing.iter().filter(|writes| **writes).count(), 1);
    let chats = root.path().join("chats");
    assert!(matches!(
        ChatFiles::open(&chats),
        Err(ChatFilesError::InUse(_))
    ));
    for program in &mut programs {
        program.kill()?;
    }
    // The lock ended with the program.
    ChatFiles::open(&chats)?;
    Ok(())
}
