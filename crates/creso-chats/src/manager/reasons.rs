//! Why the manager goes on: what works, and what waits.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use creso_chats_client::asks::TellAsks;
use creso_chats_client::project::AgentWork;
use creso_core::keep_awake::KeepAwakeMode;
use creso_manager::{Manager, StayGuard, Work, WorkGuard, computer_start};
use tracing::warn;

use super::asks::Asks;
use super::awake::Awake;
use super::thread::run_here;
use crate::agent_registry::{AgentRegistry, Waiting, WorkKind};
use crate::clients::{self, Clients};
use crate::editors::Editors;
use crate::history;
use crate::phone::Phone;
use crate::program::Program;

/// Pause between two looks at what works.
const PAUSE: Duration = Duration::from_millis(500);

/// Tells the manager which chats work, so that a newer version waits before it takes over, and
/// whether there is another reason to stay.
pub(super) struct Working {
    manager: Manager,
    pub(super) program: RefCell<Option<Program>>,
    pub(super) file: WaitingFile,
    /// What waits is not known yet: the file still says it.
    pub(super) keeps_waiting: Cell<bool>,
    /// It looks right now, which asks the logic and must not count as a change.
    looks: Cell<bool>,
    /// The next look has to wait a moment.
    pauses: Cell<bool>,
    /// Something happened during the pause.
    again: Cell<bool>,
    guards: RefCell<BTreeMap<(PathBuf, String), (WorkKind, WorkGuard)>>,
    stays: RefCell<Option<StayGuard>>,
    awake: Awake,
    asks: Asks,
    computer_start: OnceCell<Option<String>>,
}

impl Working {
    pub(super) fn new(manager: Manager, file: WaitingFile, asks: TellAsks) -> Rc<Self> {
        Rc::new(Self {
            manager,
            program: RefCell::new(None),
            file,
            keeps_waiting: Cell::new(true),
            looks: Cell::new(false),
            pauses: Cell::new(false),
            again: Cell::new(false),
            guards: RefCell::default(),
            stays: RefCell::default(),
            awake: Awake::default(),
            asks: Asks::new(asks),
            computer_start: OnceCell::new(),
        })
    }

    /// Looks after a change: at once, and then not more often than needed.
    pub(super) fn look_soon(self: &Rc<Self>) {
        if self.looks.get() {
            return;
        }
        self.again.set(true);
        if self.pauses.replace(true) {
            return;
        }
        let working = Rc::clone(self);
        run_here(async move {
            while working.again.replace(false) {
                working.look();
                tokio::time::sleep(PAUSE).await;
            }
            working.pauses.set(false);
        });
    }

    pub(super) fn look(self: &Rc<Self>) {
        let Some(program) = self.program.borrow().clone() else {
            return;
        };
        self.looks.set(true);
        self.look_at(&program);
        self.looks.set(false);
    }

    fn look_at(self: &Rc<Self>, program: &Program) {
        let (works, waiting, reachable) = program.update(|cx| {
            AgentRegistry::release_held(cx);
            history::look(cx);
            cx.release_hosts();
            let registry = cx.try_global::<AgentRegistry>();
            let works = registry.map_or_default(|registry| registry.working_chats(cx.time()));
            let mut waiting = registry.map_or_default(AgentRegistry::waiting);
            let settings = cx.settings();
            let reachable = settings
                .is_some_and(|settings| settings.remote.enabled && settings.remote.stay_reachable);
            if reachable {
                let phones = cx.editors().map_or_default(Editors::told_for_phones);
                let start = || self.computer_start.get_or_init(computer_start).clone();
                waiting.note_phones(phones, start);
            }
            let mode = settings.map_or(KeepAwakeMode::Off, |settings| settings.keep_awake);
            let work = registry.map_or(AgentWork::None, |registry| registry.work(cx.time()));
            let serving = cx.try_global::<Phone>().is_some_and(Phone::is_serving);
            self.awake.follow(mode, work, serving);
            let working = Rc::clone(self);
            self.awake
                .look_at_end(work, cx.time(), move || working.look_soon());
            let mut questions = registry.map_or_default(AgentRegistry::open_questions);
            if let Some(clients) = cx.try_global::<Clients>() {
                questions.retain(|asks| !clients.in_terminal(&asks.project, &asks.chat_id));
            }
            let wanted = settings.is_none_or(|settings| settings.notify_questions);
            let alone = !clients::is_any_shown(cx);
            let working = Rc::clone(self);
            self.asks
                .look(questions, alone, wanted, move || working.look_soon());
            (works, waiting, reachable)
        });
        // What ended is given up last: there must be no moment without a reason in between.
        let stays = cfg!(unix) && (reachable || !waiting.is_empty());
        let mut stay = self.stays.borrow_mut();
        if stays && stay.is_none() {
            // Without one the manager is just ending.
            *stay = self.manager.stay().ok();
        }
        let mut guards = self.guards.borrow_mut();
        let mut before = std::mem::take(&mut *guards);
        for (chat, (kind, title)) in works {
            let guard = match before.remove(&chat) {
                Some((same, guard)) if same == kind => Some(guard),
                _ => {
                    let work = Work::new(kind.name(), &title);
                    self.manager.begin_work(work).ok()
                }
            };
            if let Some(guard) = guard {
                guards.insert(chat, (kind, guard));
            }
        }
        drop(before);
        if !stays {
            *stay = None;
        }
        if !self.keeps_waiting.get() {
            self.file.write_soon(waiting);
        }
    }

    /// Looks once more before everything is saved and ends.
    /// When no manager `follows`, only a crash may bring the Companion back: after a restart of
    /// the computer, a chat in a terminal must not open its port.
    pub(super) fn end(self: &Rc<Self>, follows: bool) {
        self.look();
        if !follows {
            self.file.forget_phones();
        }
        self.file.finish();
    }
}

/// Keeps what waits, for the next manager.
pub(super) struct WaitingFile {
    path: PathBuf,
    known: RefCell<Option<Waiting>>,
    /// Written by one thread at a time; only the latest counts.
    next: Arc<Mutex<Option<Waiting>>>,
}

impl WaitingFile {
    pub(super) fn in_folder(folder: &Path) -> Self {
        Self {
            path: folder.join("waiting.json"),
            known: RefCell::default(),
            next: Arc::default(),
        }
    }

    /// What waited when the last manager ended. Blocks for a small file.
    pub(super) fn read(&self) -> Waiting {
        let bytes = match read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Waiting::default(),
            Err(err) => {
                warn!(%err, "Could not read which chats wait");
                return Waiting::default();
            }
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            warn!(%err, "The note of the chats that wait is damaged");
            Waiting::default()
        })
    }

    fn write_soon(&self, waiting: Waiting) {
        let mut known = self.known.borrow_mut();
        if known.as_ref() == Some(&waiting) {
            return;
        }
        *known = Some(waiting.clone());
        *self.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(waiting);
        let (next, path) = (Arc::clone(&self.next), self.path.clone());
        tokio::task::spawn_blocking(move || write_next(&next, &path));
    }

    fn forget_phones(&self) {
        let known = self.known.borrow().clone();
        let mut waiting = known.unwrap_or_else(|| self.read());
        if waiting.forget_phones() {
            *self.next.lock().unwrap_or_else(PoisonError::into_inner) = Some(waiting);
        }
    }

    fn finish(&self) {
        write_next(&self.next, &self.path);
    }
}

#[expect(clippy::disallowed_methods, reason = "a small file, once at the start")]
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

fn write_next(next: &Mutex<Option<Waiting>>, path: &Path) {
    // Held while writing, so that an older state never comes last.
    let mut next = next.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(waiting) = next.take() else {
        return;
    };
    let written = serde_json::to_vec(&waiting)
        .map_err(std::io::Error::other)
        .and_then(|bytes| creso_core::atomic_write(path, &bytes).map_err(std::io::Error::other));
    if let Err(err) = written {
        warn!(%err, "Could not note which chats wait");
    }
}
