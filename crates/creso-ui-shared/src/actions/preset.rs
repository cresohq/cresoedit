//! The keymap preset in effect (Default or Emacs). Default keys are resolved against it; tests
//! and other pure code pass a preset explicitly instead.

use std::sync::atomic::{AtomicBool, Ordering};

use creso_core::KeymapPreset;

static EMACS: AtomicBool = AtomicBool::new(false);

/// The preset in effect.
pub(crate) fn current() -> KeymapPreset {
    if EMACS.load(Ordering::Relaxed) {
        KeymapPreset::Emacs
    } else {
        KeymapPreset::Default
    }
}

/// Puts `preset` in effect; `true` when it differs from the one before.
pub(crate) fn set_current(preset: KeymapPreset) -> bool {
    let emacs = preset == KeymapPreset::Emacs;
    EMACS.swap(emacs, Ordering::Relaxed) != emacs
}
