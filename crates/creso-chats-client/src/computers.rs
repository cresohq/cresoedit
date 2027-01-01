//! Other computers that run `CresoEdit`: the list of them, pairing, and the connection to one.
//!
//! They are reached like a phone reaches them: at the address of their Remote Companion, with a
//! token that comes from a one-time code.

mod address;
mod ending;
mod introductions;
mod line;
mod pairing;
mod removed;
mod smart;
mod store;

pub use address::{Address, AddressError, PairingLink};
pub use ending::{EndedBy, end_with, take_ended};
pub use introductions::{join, take_offer};
pub use line::{ComputerEvent, ComputerLine, ComputerState, Path, connect, unique_name};
pub use pairing::{Admission, PairError, Token, Visitor, host_id_at, pair, sign_out};
pub use removed::Removed;
pub use smart::{is_invitation, pair_invited};
pub use store::{ComputerStore, Folds, Saved, SavedComputer, StoreFailure, WaitingOffer};
