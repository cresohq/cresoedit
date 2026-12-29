//! Programs that end with this one, however it ends.
//!
//! The chat manager has no window: when it crashes, nobody would see an agent that goes on. It
//! registers a [`Keeper`], which ends what is still running then. Other programs end their agents
//! themselves.

use std::io;
use std::ops::{Deref, DerefMut};
use std::process::{Child, Command};
use std::sync::OnceLock;

use tracing::warn;

/// Lets go of a program when it is dropped.
pub type Tie = Box<dyn Send + Sync>;

/// Ends programs once this one is gone.
pub trait Keeper: Send + Sync + 'static {
    /// Ends `child`, which leads a process group on Unix, and its group with this program, until
    /// the result is dropped.
    ///
    /// # Errors
    /// When that is not possible. `child` is ended then.
    fn keep(&self, child: &mut Child) -> io::Result<Tie>;
}

static KEEPER: OnceLock<Box<dyn Keeper>> = OnceLock::new();

/// Every agent and CLI started from now on ends with this program.
pub fn end_programs_with(keeper: impl Keeper) {
    if KEEPER.set(Box::new(keeper)).is_err() {
        warn!("Programs already end with this one");
    }
}

/// A running program. Dropping it does not end it.
pub(crate) struct KeptChild {
    child: Child,
    _tie: Option<Tie>,
}

impl std::fmt::Debug for KeptChild {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.child.fmt(formatter)
    }
}

impl Deref for KeptChild {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for KeptChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

/// Starts `command`.
///
/// # Errors
/// When it cannot be started, or could not be ended with this program.
pub(crate) fn spawn(command: &mut Command) -> io::Result<KeptChild> {
    let Some(keeper) = KEEPER.get() else {
        return Ok(KeptChild {
            child: command.spawn()?,
            _tie: None,
        });
    };
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn()?;
    match keeper.keep(&mut child) {
        Ok(tie) => Ok(KeptChild {
            child,
            _tie: Some(tie),
        }),
        Err(err) => {
            if let Err(err) = child.kill().and_then(|()| child.wait()) {
                warn!(%err, "Could not end a program again");
            }
            Err(err)
        }
    }
}
