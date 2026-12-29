use super::{ChoiceKind, ChoiceStyle, ConfirmDialog, Reply, detail_paragraphs};

#[test]
fn choices_keep_the_order_they_were_added_in() {
    let dialog = ConfirmDialog::new("t", "Run in")
        .option("This project", "Here")
        .option("Cloud", "Remote")
        .secondary("Cancel");
    let labels: Vec<_> = dialog.choices.iter().map(|c| c.label.as_ref()).collect();
    assert_eq!(labels, ["This project", "Cloud", "Cancel"]);
    assert!(dialog.has_options());
    assert_eq!(
        dialog.choices.get(2).map(|c| c.kind.clone()),
        Some(ChoiceKind::Button(ChoiceStyle::Secondary))
    );
}

#[test]
fn button_styles_follow_the_builder() {
    let dialog = ConfirmDialog::new("t", "Clear?")
        .secondary("Cancel")
        .danger("Clear")
        .primary("OK");
    let styles: Vec<_> = dialog.choices.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        styles,
        [
            ChoiceKind::Button(ChoiceStyle::Secondary),
            ChoiceKind::Button(ChoiceStyle::Danger),
            ChoiceKind::Button(ChoiceStyle::Primary),
        ]
    );
    assert!(!dialog.has_options());
}

#[test]
fn first_answer_wins() {
    let (sender, receiver) = async_channel::bounded(1);
    let reply = Reply::new(sender);
    let click = reply.clone();
    click.send(1);
    reply.send(0);
    reply.dismiss();
    assert_eq!(receiver.try_recv().ok(), Some(1));
    assert!(receiver.try_recv().is_err());
}

#[test]
fn dismissal_closes_the_channel_without_an_answer() {
    let (sender, receiver) = async_channel::bounded(1);
    let reply = Reply::new(sender);
    reply.dismiss();
    reply.send(1);
    assert!(receiver.try_recv().is_err());
    assert!(receiver.is_closed());
}

#[test]
fn dropping_the_dialog_closes_the_channel() {
    let (sender, receiver) = async_channel::bounded::<usize>(1);
    drop(Reply::new(sender));
    assert!(receiver.is_closed());
}

#[test]
fn detail_splits_paragraphs_and_keeps_lines() {
    let detail = "Intro line.\n\nFiles to leave as they are:\na.rs\n  b.rs\n\n\n\nTail";
    assert_eq!(
        detail_paragraphs(detail),
        vec![
            vec!["Intro line."],
            vec!["Files to leave as they are:", "a.rs", "  b.rs"],
            vec!["Tail"],
        ]
    );
    assert_eq!(detail_paragraphs("\n\n"), Vec::<Vec<&str>>::new());
}
