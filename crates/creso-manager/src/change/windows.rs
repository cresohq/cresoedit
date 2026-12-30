//! On Windows the manager ends with the editor, so it never has to change.
#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_ref_mut,
    reason = "the other systems have a state here"
)]

use std::fs::File;
use std::future::pending;
use std::io;
use std::path::PathBuf;

use crate::greeting::Greeting;
use crate::place::Place;
use crate::server::Before;

#[expect(clippy::unnecessary_wraps, reason = "the other systems have one")]
pub(crate) const fn before(_greeting: &Greeting) -> io::Result<Before> {
    Ok(Before::Nobody)
}

pub(crate) const fn listens() {}

#[derive(Debug)]
#[expect(clippy::empty_enums, reason = "there never is one")]
pub(crate) enum Successor {}

impl Successor {
    pub(crate) const fn take_over(self, _state: Vec<u8>) -> io::Result<()> {
        match self {}
    }
}

#[derive(Debug)]
pub(crate) struct Change;

impl Change {
    pub(crate) const fn new(_enabled: bool) -> Self {
        Self
    }

    pub(crate) fn newer_program(&mut self, _program: PathBuf) {}

    pub(crate) const fn look(&mut self, _alone: bool) -> bool {
        false
    }

    pub(crate) const fn is_over(&self) -> bool {
        false
    }

    pub(crate) const fn start(&mut self) -> bool {
        true
    }

    pub(crate) const fn failed(&mut self, _why: &str) {}

    pub(crate) const fn hand_over(
        &mut self,
        _greeting: &Greeting,
        _own: &Greeting,
        _alone: bool,
        _place: &Place,
    ) -> Option<(Successor, File)> {
        None
    }

    pub(crate) async fn next(&mut self) -> Option<Greeting> {
        pending().await
    }
}
