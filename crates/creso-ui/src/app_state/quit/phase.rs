//! Where a quit stands, and what another quit request or a closing window does meanwhile.
//! GPUI-free.

/// The state of the Quit command.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuitPhase {
    /// No quit is under way.
    #[default]
    Idle,
    /// The Save or Discard dialogs are asking about tabs no backup covers.
    Asking,
    /// Everything was answered (or a termination signal arrived): saves finish, the unsaved
    /// tabs are backed up, then the app quits.
    Finishing,
}

/// What a quit request does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuitStart {
    /// Ask the windows first.
    Ask,
    /// Back up and quit without asking.
    Finish,
    /// The dialogs of this quit are open already: bring them forward.
    ShowDialog,
    /// The app is about to quit already.
    Ignore,
}

/// What a quit request does in `phase`. `ask` is `false` for a termination signal, which
/// quits even while a dialog waits for an answer.
pub(crate) const fn quit_start(phase: QuitPhase, ask: bool) -> QuitStart {
    match (phase, ask) {
        (QuitPhase::Idle, true) => QuitStart::Ask,
        (QuitPhase::Idle | QuitPhase::Asking, false) => QuitStart::Finish,
        (QuitPhase::Asking, true) => QuitStart::ShowDialog,
        (QuitPhase::Finishing, _) => QuitStart::Ignore,
    }
}

/// The phase after the dialogs answered (`confirmed`: nobody cancelled), and whether this quit
/// goes on to finish. A signal may have taken over meanwhile; then it finishes the quit.
pub(crate) const fn after_asking(phase: QuitPhase, confirmed: bool) -> (QuitPhase, bool) {
    match (phase, confirmed) {
        (QuitPhase::Asking, true) => (QuitPhase::Finishing, true),
        (QuitPhase::Asking, false) => (QuitPhase::Idle, false),
        (other, _) => (other, false),
    }
}

/// Whether a window closes without asking about its tabs: only once the quit was confirmed.
/// While the quit dialogs still ask, a closing window asks for itself.
pub(crate) const fn closes_without_asking(phase: QuitPhase, quitting: bool) -> bool {
    quitting || matches!(phase, QuitPhase::Finishing)
}

#[cfg(test)]
mod tests {
    use super::{QuitPhase, QuitStart, after_asking, closes_without_asking, quit_start};

    #[test]
    fn a_quit_asks_once_and_a_signal_always_quits() {
        assert_eq!(quit_start(QuitPhase::Idle, true), QuitStart::Ask);
        assert_eq!(quit_start(QuitPhase::Idle, false), QuitStart::Finish);
        assert_eq!(quit_start(QuitPhase::Asking, true), QuitStart::ShowDialog);
        assert_eq!(quit_start(QuitPhase::Asking, false), QuitStart::Finish);
        assert_eq!(quit_start(QuitPhase::Finishing, true), QuitStart::Ignore);
        assert_eq!(quit_start(QuitPhase::Finishing, false), QuitStart::Ignore);
    }

    #[test]
    fn answers_finish_or_cancel_the_quit_unless_a_signal_took_over() {
        assert_eq!(
            after_asking(QuitPhase::Asking, true),
            (QuitPhase::Finishing, true)
        );
        assert_eq!(
            after_asking(QuitPhase::Asking, false),
            (QuitPhase::Idle, false)
        );
        assert_eq!(
            after_asking(QuitPhase::Finishing, false),
            (QuitPhase::Finishing, false),
            "a signal is finishing the quit: a Cancel no longer stops it"
        );
        assert_eq!(
            after_asking(QuitPhase::Finishing, true),
            (QuitPhase::Finishing, false),
            "the signal's quit runs once"
        );
    }

    /// Regression: closing another window while the Quit dialog asks must not drop its edits.
    #[test]
    fn windows_ask_while_the_quit_dialog_is_open() {
        assert!(!closes_without_asking(QuitPhase::Idle, false));
        assert!(!closes_without_asking(QuitPhase::Asking, false));
        assert!(closes_without_asking(QuitPhase::Finishing, false));
        assert!(closes_without_asking(QuitPhase::Idle, true));
    }
}
