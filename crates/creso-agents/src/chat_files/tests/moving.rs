//! Renamed project folders. These exist on the disk, unlike in the other tests.

use creso_core::FolderMove;

use super::*;
use crate::WorkspaceChatStore;

pub(super) struct Work {
    root: PathBuf,
    pub(super) old: PathBuf,
    pub(super) new: PathBuf,
}

impl Work {
    pub(super) fn new(root: &Path) -> TestResult<Self> {
        let root = root.canonicalize()?;
        fs::create_dir_all(root.join("app"))?;
        Ok(Self {
            old: root.join("agent-chats"),
            new: root.join("chats"),
            root,
        })
    }

    pub(super) fn app(&self) -> PathBuf {
        self.root.join("app")
    }

    pub(super) fn shop(&self) -> PathBuf {
        self.root.join("shop")
    }

    pub(super) fn renamed(&self) -> FolderMove {
        FolderMove::new(self.app(), self.shop())
    }

    fn older_editor_saves(&self, project: &Path, ids: &[&str]) -> TestResult {
        let mut store = WorkspaceChatStore::load_from(&self.old, project);
        for id in ids {
            store.upsert(in_folder(id, project));
        }
        store.save_to(&self.old, project)?;
        Ok(())
    }

    /// Two chats of the old folder, one of them deleted here, and one that is only here.
    pub(super) fn fill(&self) -> TestResult<ChatFiles> {
        self.older_editor_saves(&self.app(), &["old", "gone"])?;
        let mut files = ChatFiles::open(&self.new)?;
        files.take_over(&self.old, &self.app())?;
        files.save(&self.app(), &in_folder("new", &self.app()))?;
        assert!(files.delete(&self.app(), "gone")?);
        Ok(files)
    }

    fn rename(&self, files: &mut ChatFiles, renamed: &FolderMove) -> TestResult {
        files.begin_move(&self.old, std::slice::from_ref(renamed), &[])?;
        fs::rename(renamed.from(), renamed.to())?;
        files.finish_move()?;
        Ok(())
    }
}

fn in_folder(id: &str, project: &Path) -> StoredChat {
    let mut chat = chat(id, &["hello"]);
    chat.cwd = project.join("src");
    chat
}

pub(super) fn chats_of(files: &mut ChatFiles, project: &Path) -> TestResult<Vec<String>> {
    let list = files.list(project)?;
    let mut ids: Vec<_> = list.chats.into_iter().map(|chat| chat.id).collect();
    ids.sort_unstable();
    Ok(ids)
}

#[test]
fn chats_follow_the_folder_and_do_not_come_back() -> TestResult {
    let root = tempfile::tempdir()?;
    let work = Work::new(root.path())?;
    let mut files = work.fill()?;
    let title = files.next_chat_title(&work.app())?;
    assert_eq!(title, "#1");
    let before = contents(&work.old)?;
    work.rename(&mut files, &work.renamed())?;
    assert_eq!(contents(&work.old)?, before, "the old folder changed");

    assert_eq!(chats_of(&mut files, &work.shop())?, ["new", "old"]);
    for id in ["new", "old"] {
        let saved = files.load(&work.shop(), id)?.chat;
        assert_eq!(saved.cwd, work.shop().join("src"), "{id}");
        assert_eq!(texts(&saved), ["hello"], "{id}");
    }
    assert_eq!(files.next_chat_title(&work.shop())?, "#2");
    files.save(&work.shop(), &in_folder("new", &work.shop()))?;

    // An older editor goes on under the new name, and in a new project under the old one, where
    // it still finds the chats of before.
    work.older_editor_saves(&work.shop(), &["later"])?;
    fs::create_dir(work.app())?;
    work.older_editor_saves(&work.app(), &["other"])?;
    drop(files);
    let mut files = ChatFiles::open(&work.new)?;
    files.take_over(&work.old, &work.shop())?;
    files.take_over(&work.old, &work.app())?;
    assert_eq!(chats_of(&mut files, &work.shop())?, ["later", "new", "old"]);
    assert_eq!(chats_of(&mut files, &work.app())?, ["other"]);
    assert_eq!(files.take_problems(), []);
    Ok(())
}

#[test]
fn a_folder_can_get_its_old_name_again() -> TestResult {
    let root = tempfile::tempdir()?;
    let work = Work::new(root.path())?;
    let mut files = work.fill()?;
    work.rename(&mut files, &work.renamed())?;
    work.rename(&mut files, &FolderMove::new(work.shop(), work.app()))?;
    assert_eq!(chats_of(&mut files, &work.app())?, ["new", "old"]);
    assert_eq!(chats_of(&mut files, &work.shop())?, [] as [&str; 0]);
    files.save(&work.app(), &in_folder("new", &work.app()))?;
    Ok(())
}

#[test]
fn chats_of_an_earlier_project_with_the_new_name_stay() -> TestResult {
    let root = tempfile::tempdir()?;
    let work = Work::new(root.path())?;
    let mut files = work.fill()?;
    files.save(&work.shop(), &chat("new", &["another"]))?;
    work.rename(&mut files, &work.renamed())?;
    assert_eq!(
        chats_of(&mut files, &work.shop())?,
        ["new", "new~moved2", "old"]
    );
    let there = files.load(&work.shop(), "new")?.chat;
    assert_eq!(texts(&there), ["another"]);
    let moved = files.load(&work.shop(), "new~moved2")?.chat;
    assert_eq!(
        (moved.id.as_str(), texts(&moved)),
        ("new~moved2", vec!["hello"])
    );
    Ok(())
}

#[test]
fn a_move_that_did_not_happen_changes_nothing() -> TestResult {
    let root = tempfile::tempdir()?;
    let work = Work::new(root.path())?;
    let mut files = work.fill()?;
    files.begin_move(&work.old, &[work.renamed()], &[])?;
    drop(files);
    let mut files = ChatFiles::open(&work.new)?;
    assert_eq!(chats_of(&mut files, &work.app())?, ["new", "old"]);
    // The note is gone, so renaming later without CresoEdit moves nothing.
    fs::rename(work.app(), work.shop())?;
    drop(files);
    let mut files = ChatFiles::open(&work.new)?;
    assert_eq!(chats_of(&mut files, &work.shop())?, [] as [&str; 0]);
    Ok(())
}

#[test]
fn only_folders_that_were_renamed_change_in_the_chats() -> TestResult {
    let root = tempfile::tempdir()?;
    let work = Work::new(root.path())?;
    let (pilot, next) = (root.path().join("pilot-a"), root.path().join("pilot-b"));
    fs::create_dir(&pilot)?;
    for (happens, expected) in [(false, &pilot), (true, &next)] {
        let mut files = ChatFiles::open(&work.new)?;
        let mut run = chat("run", &["hello"]);
        run.cwd.clone_from(&pilot);
        files.save(&work.app(), &run)?;
        files.begin_move(
            &work.old,
            &[work.renamed()],
            &[FolderMove::new(&pilot, &next)],
        )?;
        fs::rename(work.app(), work.shop())?;
        if happens {
            fs::rename(&pilot, &next)?;
        }
        files.finish_move()?;
        assert_eq!(&files.load(&work.shop(), "run")?.chat.cwd, expected);
        files.delete(&work.shop(), "run")?;
        fs::rename(work.shop(), work.app())?;
    }
    Ok(())
}

/// Where upper and lower case are the same, both names find the folder before and after.
#[test]
#[cfg(any(windows, target_os = "macos"))]
fn a_name_that_differs_only_in_its_case_counts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let work = Work::new(dir.path())?;
    let mut files = work.fill()?;
    let renamed = FolderMove::new(work.app(), work.root.join("APP"));
    files.begin_move(&work.old, std::slice::from_ref(&renamed), &[])?;
    files.finish_move()?;
    assert_eq!(chats_of(&mut files, renamed.from())?, ["new", "old"]);

    work.rename(&mut files, &renamed)?;
    assert_eq!(chats_of(&mut files, renamed.to())?, ["new", "old"]);
    let cwd = files.load(renamed.to(), "new")?.chat.cwd;
    assert_eq!(cwd, renamed.to().join("src"));
    Ok(())
}
