//! Logs an error that comes back with every frame only the first time.

use std::cell::RefCell;
use std::fmt::Display;
use std::hash::{BuildHasher as _, BuildHasherDefault};
use std::panic::Location;

use gpui_util::collections::{FxHashSet, FxHasher};

/// The errors remembered. After that many different ones no further error is logged.
const MAX_ERRORS: usize = 256;

thread_local! {
    static LOGGED: RefCell<FxHashSet<u64>> = RefCell::default();
}

/// The value of `result`. Its error is logged unless the same place logged the same one before.
#[track_caller]
pub(crate) fn log_once<T, E: Display>(result: Result<T, E>) -> Option<T> {
    let error = match result {
        Ok(value) => return Some(value),
        Err(error) => format!("{error:#}"),
    };
    let caller = Location::caller();
    if is_new(caller, &error) {
        log::error!("{}:{}: {error} (logged once)", caller.file(), caller.line());
    }
    None
}

fn is_new(caller: &Location<'_>, error: &str) -> bool {
    let key = BuildHasherDefault::<FxHasher>::default().hash_one((caller.line(), error));
    LOGGED.with_borrow_mut(|logged| logged.len() < MAX_ERRORS && logged.insert(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_error_is_new_only_once() {
        let here = Location::caller();
        assert!(is_new(here, "a glyph"));
        assert!(!is_new(here, "a glyph"));
        assert!(is_new(here, "another glyph"));
        for index in 0..2 * MAX_ERRORS {
            is_new(here, &index.to_string());
        }
        assert!(!is_new(here, "one too many"));
        assert_eq!(log_once(Ok::<_, String>(1)), Some(1));
    }
}
