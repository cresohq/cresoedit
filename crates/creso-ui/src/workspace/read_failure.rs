//! Something shown that could not be refreshed: the user is told once, and the message goes away
//! when refreshing works again.

use super::CresoWorkspace;

/// What a refresh changed about the message in the status bar.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FailureNews {
    /// The first of several failures in a row: show this message.
    Failed(String),
    /// Refreshing works again: this message is no longer true.
    Recovered(String),
}

/// Compares a refresh with the message in `told`. Every change on disk starts a refresh, so a
/// failure that goes on is no news.
pub(super) fn failure_news(
    told: &mut Option<String>,
    message: Option<String>,
) -> Option<FailureNews> {
    match (told.is_some(), message) {
        (false, Some(message)) => {
            *told = Some(message.clone());
            Some(FailureNews::Failed(message))
        }
        (true, None) => told.take().map(FailureNews::Recovered),
        _ => None,
    }
}

/// Shows the message of a failure or removes it again.
pub(super) fn show_failure_news(ws: &mut CresoWorkspace, news: FailureNews) {
    match news {
        FailureNews::Failed(message) => ws.set_error(message),
        FailureNews::Recovered(message) => ws.take_back_error(&message),
    }
}

#[cfg(test)]
mod tests {
    use super::{FailureNews, failure_news};

    #[test]
    fn a_failure_is_told_once_and_taken_back_when_it_is_over() {
        let mut told = None;
        let message = |text: &str| Some(String::from(text));
        let failed = |text: &str| Some(FailureNews::Failed(String::from(text)));
        assert_eq!(failure_news(&mut told, None), None);
        assert_eq!(
            failure_news(&mut told, message("no host")),
            failed("no host")
        );
        assert_eq!(failure_news(&mut told, message("no host")), None);
        assert_eq!(failure_news(&mut told, message("timed out")), None);
        assert_eq!(
            failure_news(&mut told, None),
            Some(FailureNews::Recovered(String::from("no host")))
        );
        assert_eq!(failure_news(&mut told, None), None);
        assert_eq!(
            failure_news(&mut told, message("no host")),
            failed("no host")
        );
    }
}
