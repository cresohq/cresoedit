//! Host integration for GitHub CLI setup.
use creso_kit::{App, Window};

pub trait GitHubHost {
    fn shows_actions(&self, cx: &App) -> bool;
    fn install_gh(&self, window: &mut Window, cx: &mut App);
    fn sign_into_gh(&self, window: &mut Window, cx: &mut App);
}
