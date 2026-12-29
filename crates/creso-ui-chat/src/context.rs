//! How the chat reaches the workspace it belongs to from callbacks, tasks, and other views.
//!
//! The chat's logic runs inside an update of the workspace, on [`Chat`]. [`ChatContext`] offers
//! there what `Context` offers an entity, and [`ChatHandle`] is what a `WeakEntity` is to one:
//! neither names the workspace's type.

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{ChatAction, Command};
use creso_kit::{
    AnyView, AnyWindowHandle, App, AppContext, AsyncApp, AsyncWindowContext, Context, Entity,
    EntityId, EventEmitter, Global, GpuiBorrow, Reservation, Result, Subscription, Task,
    WeakEntity, Window, WindowHandle,
};
use creso_ui_agents::chats::{self, Answered};
use thiserror::Error;

use super::host::{Chat, ChatHost};

/// The workspace of a [`ChatHandle`] is gone, or it is in no window any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the workspace of the chat is gone")]
pub struct ChatGone;

/// Something the app can be updated through: the app itself, a context, or a task's context.
pub trait UpdateApp: AppContext {
    /// Runs `update` on the app.
    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R;
}

impl UpdateApp for App {
    fn update_app<R>(&mut self, update: impl FnOnce(&mut Self) -> R) -> R {
        update(self)
    }
}

impl<T: 'static> UpdateApp for Context<'_, T> {
    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        update(self)
    }
}

impl UpdateApp for AsyncApp {
    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        self.update(update)
    }
}

impl UpdateApp for AsyncWindowContext {
    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        AsyncApp::update(self, update)
    }
}

/// The workspace behind a [`ChatHandle`], whatever its type is.
trait Workspace: Send + Sync {
    fn id(&self) -> EntityId;

    /// Calls `update` once, unless the workspace is gone.
    fn update(
        &self,
        handle: &ChatHandle,
        cx: &mut App,
        update: &mut dyn FnMut(&mut Chat, &mut ChatContext<'_>),
    );

    /// Calls `read` once, unless the workspace is gone.
    fn read(&self, cx: &App, read: &mut dyn FnMut(&Chat));
}

impl<W: ChatHost> Workspace for WeakEntity<W> {
    fn id(&self) -> EntityId {
        self.entity_id()
    }

    fn update(
        &self,
        handle: &ChatHandle,
        cx: &mut App,
        update: &mut dyn FnMut(&mut Chat, &mut ChatContext<'_>),
    ) {
        if let Some(workspace) = self.upgrade() {
            workspace.update(cx, |workspace, cx| {
                update(workspace, &mut ChatContext::new(cx, handle.clone()));
            });
        }
    }

    fn read(&self, cx: &App, read: &mut dyn FnMut(&Chat)) {
        if let Some(workspace) = self.upgrade() {
            read(workspace.read(cx));
        }
    }
}

/// A weak handle to the workspace as the chat sees it.
#[derive(Clone)]
pub struct ChatHandle(Arc<dyn Workspace>);

impl fmt::Debug for ChatHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatHandle")
            .field("workspace", &self.entity_id())
            .finish()
    }
}

impl ChatHandle {
    /// The handle of `workspace`. It allocates, so a workspace keeps the one it made.
    pub fn new<W: ChatHost>(workspace: WeakEntity<W>) -> Self {
        Self(Arc::new(workspace))
    }

    /// The entity of the workspace.
    pub fn entity_id(&self) -> EntityId {
        self.0.id()
    }

    /// Updates the workspace, as `WeakEntity::update` does.
    ///
    /// # Errors
    ///
    /// Fails when the workspace is gone.
    pub fn update<C: UpdateApp, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut Chat, &mut ChatContext<'_>) -> R,
    ) -> Result<R, ChatGone> {
        cx.update_app(|cx| {
            let mut update = Some(update);
            let mut result = None;
            self.0.update(self, cx, &mut |chat, cx| {
                result = update.take().map(|update| update(chat, cx));
            });
            result.ok_or(ChatGone)
        })
    }

    /// Updates the workspace in its window, as `WeakEntity::update_in` does.
    ///
    /// # Errors
    ///
    /// Fails when the workspace is gone or in no window.
    pub fn update_in<C: AppContext, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut Chat, &mut Window, &mut ChatContext<'_>) -> R,
    ) -> Result<R, ChatGone> {
        cx.with_window(self.entity_id(), |window, cx| {
            self.update(cx, |chat, cx| update(chat, window, cx))
        })
        .ok_or(ChatGone)?
    }

    /// Reads the workspace.
    ///
    /// # Errors
    ///
    /// Fails when the workspace is gone.
    pub fn read<R>(&self, cx: &App, read: impl FnOnce(&Chat) -> R) -> Result<R, ChatGone> {
        let mut read = Some(read);
        let mut result = None;
        self.0.read(cx, &mut |chat| {
            result = read.take().map(|read| read(chat));
        });
        result.ok_or(ChatGone)
    }

    /// A listener that updates the workspace, as `Context::listener` does for an entity. It does
    /// nothing once the workspace is gone.
    pub fn listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut Chat, &E, &mut Window, &mut ChatContext<'_>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let chat = self.clone();
        move |event, window, cx| {
            let _ = chat.update(cx, |chat, cx| listener(chat, event, window, cx));
        }
    }
}

/// The app while the workspace is updated, with what `Context` offers an entity.
pub struct ChatContext<'a> {
    app: &'a mut App,
    chat: ChatHandle,
}

impl<'a> ChatContext<'a> {
    /// The context for running the chat's logic on the workspace `chat` names, which is being
    /// updated.
    pub const fn new(app: &'a mut App, chat: ChatHandle) -> Self {
        Self { app, chat }
    }

    /// Tells the views that read the workspace that it changed.
    pub fn notify(&mut self) {
        self.app.notify(self.chat.entity_id());
    }

    /// The handle of the workspace.
    pub fn handle(&self) -> ChatHandle {
        self.chat.clone()
    }

    /// Asks the chat logic for something and calls `then` on the workspace with the answer.
    pub fn ask(
        &mut self,
        command: Command,
        then: impl FnOnce(&mut Chat, Answered, &mut ChatContext<'_>) + 'static,
    ) {
        let chat = self.handle();
        chats::ask(command, self.app, move |answer, cx| {
            let _ = chat.update(cx, |chat, cx| then(chat, answer, cx));
        });
    }

    /// Like [`Self::ask`], for an answer that needs `window`.
    pub fn ask_in(
        &mut self,
        window: &Window,
        command: Command,
        then: impl FnOnce(&mut Chat, Answered, &mut Window, &mut ChatContext<'_>) + 'static,
    ) {
        let chat = self.handle();
        let window = window.window_handle();
        chats::ask(command, self.app, move |answer, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = chat.update(cx, |chat, cx| then(chat, answer, window, cx));
            });
        });
    }

    /// Does something with a chat and calls `then` on the workspace with the answer.
    pub fn act(
        &mut self,
        key: ChatKey,
        action: ChatAction,
        then: impl FnOnce(&mut Chat, Answered, &mut ChatContext<'_>) + 'static,
    ) {
        let chat = self.handle();
        chats::act_then(key, action, self.app, move |answer, cx| {
            let _ = chat.update(cx, |chat, cx| then(chat, answer, cx));
        });
    }

    /// Like [`Self::act`], for an answer that needs `window`.
    pub fn act_in(
        &mut self,
        window: &Window,
        key: ChatKey,
        action: ChatAction,
        then: impl FnOnce(&mut Chat, Answered, &mut Window, &mut ChatContext<'_>) + 'static,
    ) {
        let chat = self.handle();
        let window = window.window_handle();
        chats::act_then(key, action, self.app, move |answer, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = chat.update(cx, |chat, cx| then(chat, answer, window, cx));
            });
        });
    }

    /// Does something with a chat. If that is refused, the window says why.
    pub fn act_or_say(&mut self, key: ChatKey, action: ChatAction) {
        self.act(key, action, |chat, answer, cx| {
            if let Err(error) = answer {
                chat.report_error(error.text());
                cx.notify();
            }
        });
    }

    /// Runs a task that gets the handle of the workspace. Hold or detach it.
    #[track_caller]
    pub fn spawn<F, R>(&self, task: F) -> Task<R>
    where
        F: AsyncFnOnce(ChatHandle, &mut AsyncApp) -> R + 'static,
        R: 'static,
    {
        let chat = self.handle();
        self.app.spawn(async move |cx| task(chat, cx).await)
    }

    /// Like [`Self::spawn`], with the context of `window`.
    #[track_caller]
    pub fn spawn_in<F, R>(&self, window: &Window, task: F) -> Task<R>
    where
        F: AsyncFnOnce(ChatHandle, &mut AsyncWindowContext) -> R + 'static,
        R: 'static,
    {
        let chat = self.handle();
        window.spawn(self.app, async move |cx| task(chat, cx).await)
    }

    /// Calls `on_event` on the workspace for the events of `emitter`.
    pub fn subscribe_in<T, E>(
        &mut self,
        emitter: &Entity<T>,
        window: &Window,
        mut on_event: impl FnMut(&mut Chat, &Entity<T>, &E, &mut Window, &mut ChatContext<'_>) + 'static,
    ) -> Subscription
    where
        T: EventEmitter<E>,
        E: 'static,
    {
        let chat = self.handle();
        let window = window.window_handle();
        self.app.subscribe(emitter, move |emitter, event, cx| {
            let _ = window.update(cx, |_, window, cx| {
                chat.update(cx, |chat, cx| on_event(chat, &emitter, event, window, cx))
            });
        })
    }
}

impl AppContext for ChatContext<'_> {
    fn new<T: 'static>(
        &mut self,
        build_entity: impl FnOnce(&mut Context<'_, T>) -> T,
    ) -> Entity<T> {
        self.app.new(build_entity)
    }

    fn reserve_entity<T: 'static>(&mut self) -> Reservation<T> {
        self.app.reserve_entity()
    }

    fn insert_entity<T: 'static>(
        &mut self,
        reservation: Reservation<T>,
        build_entity: impl FnOnce(&mut Context<'_, T>) -> T,
    ) -> Entity<T> {
        self.app.insert_entity(reservation, build_entity)
    }

    fn update_entity<T: 'static, R>(
        &mut self,
        handle: &Entity<T>,
        update: impl FnOnce(&mut T, &mut Context<'_, T>) -> R,
    ) -> R {
        self.app.update_entity(handle, update)
    }

    fn as_mut<'a, T: 'static>(&'a mut self, handle: &Entity<T>) -> GpuiBorrow<'a, T> {
        self.app.as_mut(handle)
    }

    fn read_entity<T: 'static, R>(
        &self,
        handle: &Entity<T>,
        read: impl FnOnce(&T, &App) -> R,
    ) -> R {
        self.app.read_entity(handle, read)
    }

    fn update_window<T, F>(&mut self, window: AnyWindowHandle, update: F) -> Result<T>
    where
        F: FnOnce(AnyView, &mut Window, &mut App) -> T,
    {
        self.app.update_window(window, update)
    }

    fn with_window<R>(
        &mut self,
        entity_id: EntityId,
        update: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> Option<R> {
        self.app.with_window(entity_id, update)
    }

    fn read_window<T: 'static, R>(
        &self,
        window: &WindowHandle<T>,
        read: impl FnOnce(Entity<T>, &App) -> R,
    ) -> Result<R> {
        self.app.read_window(window, read)
    }

    fn background_spawn<R: Send + 'static>(
        &self,
        future: impl Future<Output = R> + Send + 'static,
    ) -> Task<R> {
        self.app.background_spawn(future)
    }

    fn read_global<G: Global, R>(&self, read: impl FnOnce(&G, &App) -> R) -> R {
        self.app.read_global(read)
    }
}

impl UpdateApp for ChatContext<'_> {
    fn update_app<R>(&mut self, update: impl FnOnce(&mut App) -> R) -> R {
        update(self.app)
    }
}

impl fmt::Debug for ChatContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatContext")
            .field("chat", &self.chat)
            .finish_non_exhaustive()
    }
}

impl Deref for ChatContext<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}

impl DerefMut for ChatContext<'_> {
    fn deref_mut(&mut self) -> &mut App {
        self.app
    }
}

/// The app while the workspace is only read, for drawing parts of the chat inside another view.
pub struct ChatRenderContext<'a> {
    app: &'a App,
    chat: &'a ChatHandle,
}

impl<'a> ChatRenderContext<'a> {
    /// The context for drawing what the workspace `chat` names shows of the chat.
    pub const fn new(app: &'a App, chat: &'a ChatHandle) -> Self {
        Self { app, chat }
    }

    /// The handle of the workspace.
    pub fn handle(&self) -> ChatHandle {
        self.chat.clone()
    }

    /// See [`ChatHandle::listener`].
    pub fn listener<E: ?Sized>(
        &self,
        listener: impl Fn(&mut Chat, &E, &mut Window, &mut ChatContext<'_>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        self.chat.listener(listener)
    }
}

impl fmt::Debug for ChatRenderContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatRenderContext")
            .field("chat", self.chat)
            .finish_non_exhaustive()
    }
}

impl Deref for ChatRenderContext<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}
