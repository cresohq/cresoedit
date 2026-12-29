//! The editor as the program that runs the chat logic: each state is a global of its own, so a
//! view is only drawn again when a state it reads changes.

use std::any::Any;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::{AgentProfilesConfig, CwdRestore, SessionLaunchSpec};
use creso_chats_client::copy::Applied;
use creso_chats_client::protocol::Batch;
use creso_chats_client::words::ChatError;
use creso_core::AppConfig;
use creso_history::ChatFileChange;
use creso_kit::{App, AsyncApp, BorrowAppContext as _, Global};
use creso_remote::{PilotControl, RoutineAction, RoutineReply};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::moving_folder;

use creso_chats::agent_registry::TurnActivity;
use creso_chats::agent_registry::targets::{Target, Updates};
use creso_chats::clients::ClientId;
use creso_chats::context::{
    AsyncCx, AsyncHost, Background, Cx, Executor, Holds, Host, JobHandle, LocalFuture, ReadHost,
    Reads, SendFuture, Task,
};
use creso_chats::host::{Editor, ReadEditor, SessionMcp};

type LaunchEnvironment = fn(&App, &Path, &[(String, String)]) -> Vec<(String, String)>;
type AttachMcp = fn(&mut SessionLaunchSpec, &Path, &Path, &str, &App) -> SessionMcp;

/// The parts of the editor that crates above this one provide.
#[derive(Debug, Clone, Copy)]
pub struct AgentHost {
    pub config: fn(&App) -> Option<&AppConfig>,
    pub launch_environment: LaunchEnvironment,
    pub attach_mcp: AttachMcp,
    pub revoke_chat: fn(&Path, &str, &App),
    pub restore_cwd: fn(&Path, &Path, &str, &App) -> Option<CwdRestore>,
    pub pilot_control: fn(&Path, PilotControl, &mut App),
    pub routine_action: fn(&Path, RoutineAction, RoutineReply, &mut App),
    pub sync_remote_workspaces: fn(bool, &mut App),
    pub record_turn_activity: fn(TurnActivity, &Path, &mut App),
    pub chat_file_changes: fn(&Path, &str, &mut App) -> creso_kit::Task<Vec<ChatFileChange>>,
    pub refresh_git: fn(&Path, &mut App) -> bool,
    /// The copy of the chats changed ([`crate::chats`]).
    pub chats_applied: fn(&Applied, &mut App),
    /// Something the user did in a project was refused.
    pub refused: fn(&Path, &ChatError, &mut App),
}

impl Global for AgentHost {}

impl AgentHost {
    /// Reads the app integration when installed.
    pub fn get(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().copied()
    }
}

/// A state of the chat logic as a global of the editor.
#[derive(Debug)]
pub struct Shared<T>(pub T);

impl<T: 'static> Global for Shared<T> {}

/// The chat logic, reached from the editor.
pub trait AppChats {
    /// The context for functions that change something.
    fn chats(&mut self) -> EditorCx<'_>;
    /// The context for functions that only read.
    fn chats_ref(&self) -> EditorRef<'_>;
    /// A state of the chat logic. A view that reads it is drawn again when it changes.
    fn chat_state<T: 'static>(&self) -> Option<&T>;
    /// Changes a state of the chat logic, which must exist.
    fn update_chat_state<T: 'static, R>(&mut self, change: impl FnOnce(&mut T, &mut App) -> R)
    -> R;
}

impl AppChats for App {
    fn chats(&mut self) -> EditorCx<'_> {
        EditorCx(self)
    }

    fn chats_ref(&self) -> EditorRef<'_> {
        EditorRef(self)
    }

    fn chat_state<T: 'static>(&self) -> Option<&T> {
        self.try_global::<Shared<T>>().map(|state| &state.0)
    }

    fn update_chat_state<T: 'static, R>(
        &mut self,
        change: impl FnOnce(&mut T, &mut Self) -> R,
    ) -> R {
        self.update_global::<Shared<T>, _>(|state, cx| change(&mut state.0, cx))
    }
}

/// Runs a callback the editor left with the chat logic.
pub fn with_app(cx: &mut Cx<'_>, action: impl FnOnce(&mut App)) {
    if let Some(app) = cx
        .program()
        .and_then(|program| program.downcast_mut::<App>())
    {
        action(app);
    }
}

/// The editor as the context of chat logic that changes something.
pub struct EditorCx<'a>(&'a mut App);

/// The editor as the context of chat logic that only reads.
pub struct EditorRef<'a>(&'a App);

macro_rules! reading {
    ($context:ident) => {
        impl std::fmt::Debug for $context<'_> {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter
                    .debug_struct(stringify!($context))
                    .finish_non_exhaustive()
            }
        }

        impl<T: 'static> Reads<T> for $context<'_> {
            fn has_state(&self) -> bool {
                self.0.has_global::<Shared<T>>()
            }

            fn try_state(&self) -> Option<&T> {
                self.0.chat_state::<T>()
            }

            fn state(&self) -> &T {
                &self.0.global::<Shared<T>>().0
            }
        }

        impl ReadHost for $context<'_> {
            fn now(&self) -> Instant {
                self.0.background_executor().now()
            }

            fn time(&self) -> SystemTime {
                self.0.background_executor().utc_now()
            }

            fn background_executor(&self) -> Executor {
                Executor::new(KitBackground(self.0.background_executor().clone()))
            }

            fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle> {
                Box::new(KitJob(self.0.spawn(async move |_| future.await)))
            }

            fn to_async(&self) -> AsyncCx {
                let host = Rc::new(EditorAsync(self.0.to_async()));
                AsyncCx::new(host, ReadHost::background_executor(self))
            }
        }

        impl ReadEditor for $context<'_> {
            fn config(&self) -> Option<&AppConfig> {
                AgentHost::get(self.0).and_then(|host| (host.config)(self.0))
            }

            fn profiles(&self) -> Option<&AgentProfilesConfig> {
                let shared = self.0.try_global::<SharedAgentProfiles>();
                shared.map(|shared| &shared.config)
            }

            fn launch_environment(
                &self,
                project: &Path,
                own: &[(String, String)],
            ) -> Vec<(String, String)> {
                AgentHost::get(self.0).map_or_else(
                    || own.to_vec(),
                    |host| (host.launch_environment)(self.0, project, own),
                )
            }

            fn attach_mcp(
                &self,
                spec: &mut SessionLaunchSpec,
                project: &Path,
                run_cwd: &Path,
                chat_id: &str,
            ) -> SessionMcp {
                AgentHost::get(self.0).map_or_default(|host| {
                    (host.attach_mcp)(spec, project, run_cwd, chat_id, self.0)
                })
            }

            fn revoke_chat(&self, project: &Path, chat_id: &str) {
                if let Some(host) = AgentHost::get(self.0) {
                    (host.revoke_chat)(project, chat_id, self.0);
                }
            }

            fn restore_cwd(
                &self,
                project: &Path,
                run_cwd: &Path,
                chat_title: &str,
            ) -> Option<CwdRestore> {
                let host = AgentHost::get(self.0)?;
                (host.restore_cwd)(project, run_cwd, chat_title, self.0)
            }

            fn is_moving(&self, path: &Path) -> bool {
                moving_folder::is_moving(path, self.0)
            }

            fn records_history(&self) -> bool {
                self.0.has_global::<AgentHost>()
            }
        }
    };
}

reading!(EditorCx);
reading!(EditorRef);

impl<T: 'static> Holds<T> for EditorCx<'_> {
    fn state_mut(&mut self) -> &mut T {
        &mut self.0.global_mut::<Shared<T>>().0
    }

    fn put_state(&mut self, state: T) {
        self.0.set_global(Shared(state));
    }

    fn update_state(&mut self, change: &mut dyn FnMut(&mut T, &mut Cx<'_>)) {
        self.0
            .update_chat_state(|state, cx| change(state, &mut EditorCx(cx)));
    }
}

impl Host for EditorCx<'_> {
    fn defer_boxed(&mut self, action: Box<dyn FnOnce(&mut Cx<'_>)>) {
        self.0.defer(move |cx| action(&mut EditorCx(cx)));
    }
}

impl EditorCx<'_> {
    /// Calls a part of the editor that needs the crates above, when there is one.
    fn host<R: Default>(&mut self, call: impl FnOnce(AgentHost, &mut App) -> R) -> R {
        AgentHost::get(self.0).map_or_default(|host| call(host, self.0))
    }
}

impl Editor for EditorCx<'_> {
    fn save_profiles(&mut self, profiles: AgentProfilesConfig) {
        if self.0.has_global::<SharedAgentProfiles>() {
            self.0
                .update_global::<SharedAgentProfiles, _>(|shared, _| shared.persist(profiles));
        }
    }

    fn pilot_control(&mut self, project: &Path, action: PilotControl) {
        self.host(|host, cx| (host.pilot_control)(project, action, cx));
    }

    fn routine_action(&mut self, project: &Path, action: RoutineAction, reply: RoutineReply) {
        self.host(|host, cx| (host.routine_action)(project, action, reply, cx));
    }

    fn sync_remote_workspaces(&mut self, force: bool) {
        self.host(|host, cx| (host.sync_remote_workspaces)(force, cx));
    }

    fn record_turn_activity(&mut self, activity: TurnActivity, project: &Path) {
        self.host(|host, cx| (host.record_turn_activity)(activity, project, cx));
    }

    fn chat_file_changes(&mut self, project: &Path, chat_id: &str) -> Task<Vec<ChatFileChange>> {
        let Some(host) = AgentHost::get(self.0) else {
            return Task::ready(Vec::new());
        };
        let changes = (host.chat_file_changes)(project, chat_id, self.0);
        let cx: &Cx<'_> = self;
        cx.spawn(async move |_| changes.await)
    }

    fn refresh_git(&mut self, project: &Path) -> bool {
        self.host(|host, cx| (host.refresh_git)(project, cx))
    }

    fn deliver(&mut self, client: ClientId, batch: Batch) {
        crate::chats::deliver(client, batch, self.0);
    }

    fn take_target(&mut self, chat_id: &str) -> Option<(Target, Updates)> {
        crate::targets::take(chat_id, self.0)
    }

    fn program(&mut self) -> Option<&mut dyn Any> {
        Some(self.0)
    }
}

/// The editor for work that goes on later.
struct EditorAsync(AsyncApp);

impl AsyncHost for EditorAsync {
    fn update(&self, action: &mut dyn FnMut(&mut Cx<'_>)) {
        self.0.update(|cx| action(&mut EditorCx(cx)));
    }
}

/// The editor's background threads.
struct KitBackground(creso_kit::BackgroundExecutor);

impl Background for KitBackground {
    fn spawn(&self, future: SendFuture) -> Box<dyn JobHandle> {
        Box::new(KitJob(self.0.spawn(future)))
    }

    fn timer(&self, delay: Duration) -> SendFuture {
        Box::pin(self.0.timer(delay))
    }
}

struct KitJob(creso_kit::Task<()>);

impl JobHandle for KitJob {
    fn detach(self: Box<Self>) {
        self.0.detach();
    }
}
