//! The chat logic inside the editor, for tests: each state is a global of its own.

use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use creso_chats::clients::ClientId;
use creso_chats::context::{
    AsyncCx, AsyncHost, Background, Cx, Executor, Holds, Host, JobHandle, LocalFuture, ReadHost,
    Reads, SendFuture,
};
use creso_chats_client::protocol::FromLogic;
use creso_kit::{App, AsyncApp, BorrowAppContext as _, Global};

/// A state of the chat logic as a global of the editor.
#[derive(Debug)]
pub(crate) struct Shared<T>(T);

impl<T: 'static> Global for Shared<T> {}

/// The chat logic, reached from the editor.
pub(crate) trait AppChats {
    /// The context for functions that change something.
    fn chats(&mut self) -> EditorCx<'_>;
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

/// The editor as the context of chat logic that changes something.
pub(crate) struct EditorCx<'a>(&'a mut App);

impl std::fmt::Debug for EditorCx<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("EditorCx").finish_non_exhaustive()
    }
}

impl<T: 'static> Reads<T> for EditorCx<'_> {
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

impl ReadHost for EditorCx<'_> {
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

    fn deliver(&mut self, client: ClientId, message: FromLogic) {
        crate::link::deliver(client, message, self.0);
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
