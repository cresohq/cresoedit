//! What the chat logic runs in: its state, the time, background work, and its clients.
//!
//! The owner of a program implements [`Host`]; the logic only sees `&mut Cx` (or `&ReadCx` where
//! it changes nothing). The methods carry the names of the interface toolkit's contexts, but
//! nothing here depends on it.

mod task;

use std::rc::Rc;
use std::time::{Instant, SystemTime};

pub use creso_chats_client::clock::Clock;
use creso_chats_client::protocol::FromLogic;
pub use task::{Background, Executor, JobHandle, LocalFuture, SendFuture, Task};

use crate::account_usage::AccountUsageStore;
use crate::agent_panel::account_menu::StoredApiKeyStatus;
use crate::agent_registry::delegation::{Delegations, Knowledge};
use crate::agent_registry::unattended::TurnWatchers;
use crate::agent_registry::usage_limit::EarlyResetWatch;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::clients::{ClientId, Clients};
use crate::editors::{Editors, ReadEditors};
use crate::history::History;
use crate::model_catalog::{CatalogWaiters, ModelCatalog};
use crate::phone::Phone;
use crate::reset_credits::ResetCreditStore;
use crate::tools::Tools;

/// The context of code that may change something.
pub type Cx<'a> = dyn Host + 'a;

/// The context of code that only reads.
pub type ReadCx<'a> = dyn ReadHost + 'a;

/// Read access to the one state of type `T`.
pub trait Reads<T> {
    /// Whether the state exists. Cheaper than reading it: a view that asks is not drawn again
    /// when the state changes.
    fn has_state(&self) -> bool;
    fn try_state(&self) -> Option<&T>;
    /// The state, which must exist.
    fn state(&self) -> &T;
}

/// Write access to the one state of type `T`. Every write counts as a change for its readers.
pub trait Holds<T>: Reads<T> {
    /// The state, which must exist.
    fn state_mut(&mut self) -> &mut T;
    fn put_state(&mut self, state: T);
    /// Runs `change` exactly once. The state does not exist for the context `change` gets.
    fn update_state(&mut self, change: &mut dyn FnMut(&mut T, &mut Cx<'_>));
}

/// Everything the logic reads.
pub trait ReadHost:
    ReadEditors
    + Reads<AccountUsageStore>
    + Reads<AgentRegistry>
    + Reads<CatalogWaiters>
    + Reads<Clients>
    + Reads<Delegations>
    + Reads<EarlyResetWatch>
    + Reads<Editors>
    + Reads<History>
    + Reads<Knowledge>
    + Reads<ModelCatalog>
    + Reads<Phone>
    + Reads<Tools>
    + Reads<ResetCreditStore>
    + Reads<SharedCliState>
    + Reads<StoredApiKeyStatus>
    + Reads<TurnWatchers>
{
    /// The clock for durations.
    fn now(&self) -> Instant;
    /// The wall clock.
    fn time(&self) -> SystemTime;
    fn clock(&self) -> Clock {
        Clock {
            now: self.now(),
            time: self.time(),
        }
    }
    /// Runs work off the thread that owns the state.
    fn background_executor(&self) -> Executor;
    /// Runs `future` on the thread that owns the state.
    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle>;
    fn to_async(&self) -> AsyncCx;
}

/// Everything the logic changes. The program that runs the chats implements it.
pub trait Host:
    ReadHost
    + Holds<AccountUsageStore>
    + Holds<AgentRegistry>
    + Holds<CatalogWaiters>
    + Holds<Clients>
    + Holds<Delegations>
    + Holds<EarlyResetWatch>
    + Holds<Editors>
    + Holds<History>
    + Holds<Knowledge>
    + Holds<ModelCatalog>
    + Holds<Phone>
    + Holds<Tools>
    + Holds<ResetCreditStore>
    + Holds<SharedCliState>
    + Holds<StoredApiKeyStatus>
    + Holds<TurnWatchers>
{
    /// Runs `action` once everything that runs now has finished.
    fn defer_boxed(&mut self, action: Box<dyn FnOnce(&mut Cx<'_>)>);
    /// Tells a client something. It must not run code of the client inside this call that
    /// calls the logic again.
    fn deliver(&mut self, client: ClientId, message: FromLogic);
}

/// The reading half, for both context types.
macro_rules! reading {
    ($context:ty) => {
        impl $context {
            /// Whether the state of type `T` exists.
            pub fn has_global<T>(&self) -> bool
            where
                Self: Reads<T>,
            {
                <Self as Reads<T>>::has_state(self)
            }

            /// The state of type `T`, if it exists.
            pub fn try_global<T>(&self) -> Option<&T>
            where
                Self: Reads<T>,
            {
                <Self as Reads<T>>::try_state(self)
            }

            /// The state of type `T`, which must exist.
            pub fn global<T>(&self) -> &T
            where
                Self: Reads<T>,
            {
                <Self as Reads<T>>::state(self)
            }

            /// Starts `work` on the thread that owns the state. It ends when the task is dropped.
            pub fn spawn<R: 'static>(
                &self,
                work: impl AsyncFnOnce(&mut AsyncCx) -> R + 'static,
            ) -> Task<R> {
                let mut cx = self.to_async();
                Task::start(async move { work(&mut cx).await }, |future| {
                    self.spawn_local(Box::pin(future))
                })
            }
        }
    };
}

reading!(dyn ReadHost + '_);
reading!(dyn Host + '_);

impl dyn Host + '_ {
    /// Changes the state of type `T`, which must exist.
    pub fn update_global<T: 'static, R>(
        &mut self,
        change: impl FnOnce(&mut T, &mut Cx<'_>) -> R,
    ) -> R
    where
        Self: Holds<T>,
    {
        let mut change = Once::new(change);
        <Self as Holds<T>>::update_state(self, &mut |state, cx| {
            change.run(|change| change(state, cx));
        });
        crate::clients::state_changed::<T>(self);
        change.result()
    }

    /// The state of type `T` to change it, which must exist.
    pub fn global_mut<T: 'static>(&mut self) -> &mut T
    where
        Self: Holds<T>,
    {
        crate::clients::state_changed::<T>(self);
        <Self as Holds<T>>::state_mut(self)
    }

    /// The state of type `T` to change it, created when it does not exist.
    pub fn default_global<T: Default + 'static>(&mut self) -> &mut T
    where
        Self: Holds<T>,
    {
        if !<Self as Reads<T>>::has_state(self) {
            <Self as Holds<T>>::put_state(self, T::default());
        }
        crate::clients::state_changed::<T>(self);
        <Self as Holds<T>>::state_mut(self)
    }

    pub fn set_global<T: 'static>(&mut self, state: T)
    where
        Self: Holds<T>,
    {
        <Self as Holds<T>>::put_state(self, state);
        crate::clients::state_changed::<T>(self);
    }

    /// Runs `action` once everything that runs now has finished.
    pub fn defer(&mut self, action: impl FnOnce(&mut Cx<'_>) + 'static) {
        self.defer_boxed(Box::new(action));
    }
}

/// Reaches the state again from a [`Task`].
pub trait AsyncHost {
    /// Runs `action` exactly once.
    fn update(&self, action: &mut dyn FnMut(&mut Cx<'_>));
}

/// The context of a task on the thread that owns the state. The state may change while the task
/// waits.
#[derive(Clone)]
pub struct AsyncCx {
    host: Rc<dyn AsyncHost>,
    executor: Executor,
}

impl std::fmt::Debug for AsyncCx {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AsyncCx").finish_non_exhaustive()
    }
}

impl AsyncCx {
    pub fn new(host: Rc<dyn AsyncHost>, executor: Executor) -> Self {
        Self { host, executor }
    }

    pub fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        let mut action = Once::new(action);
        self.host.update(&mut |cx| action.run(|action| action(cx)));
        action.result()
    }

    #[must_use]
    pub const fn background_executor(&self) -> &Executor {
        &self.executor
    }
}

/// Carries a closure and its result through a host call that knows neither type.
enum Once<F, R> {
    Waiting(F),
    Running,
    Done(R),
}

impl<F, R> Once<F, R> {
    const fn new(action: F) -> Self {
        Self::Waiting(action)
    }

    fn run(&mut self, call: impl FnOnce(F) -> R) {
        if let Self::Waiting(action) = std::mem::replace(self, Self::Running) {
            *self = Self::Done(call(action));
        }
    }

    #[expect(
        clippy::panic,
        reason = "a host that breaks its contract has lost the state, like a missing global"
    )]
    fn result(self) -> R {
        match self {
            Self::Done(result) => result,
            Self::Waiting(_) | Self::Running => panic!("the host did not run the action"),
        }
    }
}
