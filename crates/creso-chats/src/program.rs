//! A program without a window that runs the chat logic on one thread.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::{Instant, SystemTime};

use creso_chats_client::protocol::FromLogic;

use crate::clients::ClientId;
use crate::context::{
    AsyncCx, AsyncHost, Cx, Executor, Holds, Host, JobHandle, LocalFuture, ReadHost, Reads,
};

/// What a program gives the logic: the clock, threads, and the way to its clients.
pub trait Surroundings {
    /// The clock for durations.
    fn now(&self) -> Instant;
    /// The wall clock.
    fn time(&self) -> SystemTime;
    /// Runs work off the thread of the logic.
    fn executor(&self) -> Executor;
    /// Runs `future` on the thread of the logic, but not inside this call.
    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle>;
    /// Tells a client something. It must not call the logic.
    fn deliver(&self, client: ClientId, message: FromLogic);
    /// The logic did something. It must not call the logic.
    fn acted(&self) {}
}

/// The running logic with its state. Clones share it.
#[derive(Clone)]
pub struct Program(Rc<World>);

impl std::fmt::Debug for Program {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Program").finish_non_exhaustive()
    }
}

impl Program {
    #[must_use]
    pub fn new(around: Rc<dyn Surroundings>) -> Self {
        Self(Rc::new_cyclic(|world| World {
            inside: RefCell::new(Inside {
                states: HashMap::new(),
                deferred: VecDeque::new(),
                around,
                world: Weak::clone(world),
            }),
        }))
    }

    /// Runs `action`, and then everything it left for later. Not from within the logic.
    pub fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.0.update(action)
    }
}

struct World {
    inside: RefCell<Inside>,
}

impl World {
    fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        let mut inside = self.inside.borrow_mut();
        let result = action(&mut *inside);
        while let Some(action) = inside.deferred.pop_front() {
            action(&mut *inside);
        }
        inside.around.acted();
        result
    }
}

type Action = Box<dyn FnOnce(&mut Cx<'_>)>;

/// The state of the program, and its context.
struct Inside {
    states: HashMap<TypeId, Box<dyn Any>>,
    deferred: VecDeque<Action>,
    around: Rc<dyn Surroundings>,
    world: Weak<World>,
}

impl<T: 'static> Reads<T> for Inside {
    fn has_state(&self) -> bool {
        self.states.contains_key(&TypeId::of::<T>())
    }

    fn try_state(&self) -> Option<&T> {
        self.states.get(&TypeId::of::<T>())?.downcast_ref()
    }

    fn state(&self) -> &T {
        let state = self.try_state();
        state.unwrap_or_else(|| missing::<T>())
    }
}

impl<T: 'static> Holds<T> for Inside {
    fn state_mut(&mut self) -> &mut T {
        let state = self.states.get_mut(&TypeId::of::<T>());
        let state = state.and_then(|state| state.downcast_mut());
        state.unwrap_or_else(|| missing::<T>())
    }

    fn put_state(&mut self, state: T) {
        self.states.insert(TypeId::of::<T>(), Box::new(state));
    }

    fn update_state(&mut self, change: &mut dyn FnMut(&mut T, &mut Cx<'_>)) {
        let state = self.states.remove(&TypeId::of::<T>());
        let mut state = state
            .and_then(|state| state.downcast::<T>().ok())
            .unwrap_or_else(|| missing::<T>());
        change(&mut state, self);
        self.states.insert(TypeId::of::<T>(), state);
    }
}

#[expect(
    clippy::panic,
    reason = "code that uses a missing state is wrong, like a missing global"
)]
fn missing<T>() -> ! {
    panic!("no state of type {}", type_name::<T>())
}

impl ReadHost for Inside {
    fn now(&self) -> Instant {
        self.around.now()
    }

    fn time(&self) -> SystemTime {
        self.around.time()
    }

    fn background_executor(&self) -> Executor {
        self.around.executor()
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle> {
        self.around.spawn_local(future)
    }

    fn to_async(&self) -> AsyncCx {
        let host = Rc::new(Later(Weak::clone(&self.world)));
        AsyncCx::new(host, self.around.executor())
    }
}

impl Host for Inside {
    fn defer_boxed(&mut self, action: Action) {
        self.deferred.push_back(action);
    }

    fn deliver(&mut self, client: ClientId, message: FromLogic) {
        self.around.deliver(client, message);
    }
}

struct Later(Weak<World>);

impl AsyncHost for Later {
    fn update(&self, action: &mut dyn FnMut(&mut Cx<'_>)) {
        if let Some(world) = self.0.upgrade() {
            world.update(action);
        }
    }
}
