use std::sync::{Arc, Weak};

use creso_extension_api::dialog::{Field, FieldKind, PickItem};
use creso_extensions::session::{Progress, SessionKey, SessionRegistry};
use serde_json::{Value, json};

use super::*;

fn field(id: &str, kind: FieldKind, default: Option<Value>) -> Field {
    Field {
        id: id.into(),
        label: id.into(),
        kind,
        default,
        error: None,
    }
}

fn item(label: &str, detail: Option<&str>) -> PickItem {
    PickItem {
        id: label.into(),
        label: label.into(),
        detail: detail.map(Into::into),
    }
}

fn key(extension: &str) -> SessionKey {
    SessionKey {
        window: 1,
        extension_id: extension.into(),
        purpose: "documents".into(),
    }
}

fn progress(request: u64, percent: Option<u8>) -> Progress {
    Progress {
        request,
        title: "Indexing".into(),
        percent,
        cancellable: true,
    }
}

#[test]
fn one_dialog_per_window_and_the_same_extension_replaces_its_own() {
    assert_eq!(arrival(OpenModal::Nothing, "a"), Arrival::Show);
    assert_eq!(arrival(OpenModal::Extension("a"), "a"), Arrival::Replace);
    assert_eq!(arrival(OpenModal::Extension("b"), "a"), Arrival::Busy);
    assert_eq!(arrival(OpenModal::Editor, "a"), Arrival::Busy);
    let origin = Origin::Session {
        registry: Weak::new(),
        key: key("a"),
        handle: None,
    };
    assert_eq!(origin.extension(), "a");
    assert!(origin.is_session(&key("a")) && !origin.is_session(&key("b")));
}

#[test]
fn pick_lists_filter_by_every_word_in_label_or_detail() {
    let items = [
        item("Hello", Some("friendly")),
        item("Welcome", None),
        item("Hi there", Some("short")),
    ];
    assert_eq!(matching_items(&items, ""), [0, 1, 2]);
    assert_eq!(matching_items(&items, "  WEL "), [1]);
    assert_eq!(matching_items(&items, "h short"), [2]);
    assert_eq!(matching_items(&items, "nothing"), Vec::<usize>::new());
}

#[test]
fn forms_start_from_defaults_and_check_numbers_and_choices() {
    let fields = [
        field(
            "name",
            FieldKind::Text { placeholder: None },
            Some(json!("Ada")),
        ),
        field(
            "count",
            FieldKind::Number {
                min: Some(1.0),
                max: Some(10.0),
            },
            Some(json!(3)),
        ),
        field("loud", FieldKind::Checkbox, Some(json!(true))),
        field(
            "color",
            FieldKind::Choice {
                options: vec!["red".into(), "blue".into()],
            },
            Some(json!("blue")),
        ),
    ];
    let entries: Vec<Entry> = fields.iter().map(initial_entry).collect();
    assert_eq!(
        entries,
        [
            Entry::Text("Ada".into()),
            Entry::Text("3".into()),
            Entry::Checked(true),
            Entry::Choice(Some(1)),
        ]
    );
    let values = submit(&fields, &entries);
    assert_eq!(
        values.ok().map(|values| json!(values)),
        Some(json!({"name": "Ada", "count": 3, "loud": true, "color": "blue"}))
    );

    let wrong = [
        Entry::Text(String::new()),
        Entry::Text("11".into()),
        Entry::Checked(false),
        Entry::Choice(None),
    ];
    assert_eq!(
        submit(&fields, &wrong).err(),
        Some(vec![
            None,
            Some("Enter a number from 1 to 10".into()),
            None,
            Some("Choose one".into()),
        ])
    );
    let fraction = [field(
        "f",
        FieldKind::Number {
            min: None,
            max: None,
        },
        None,
    )];
    assert_eq!(
        submit(&fraction, &[Entry::Text(" 2.5 ".into())])
            .ok()
            .map(|v| json!(v)),
        Some(json!({"f": 2.5}))
    );
    assert!(submit(&fraction, &[Entry::Text("NaN".into())]).is_err());
    assert!(submit(&fraction, &[]).is_err());
}

#[test]
fn progress_items_update_in_place_and_leave_with_their_request_or_session() {
    let registry = Arc::new(SessionRegistry::default());
    let weak = Arc::downgrade(&registry);
    let mut list = ProgressList::default();
    assert!(list.update(key("a"), weak.clone(), progress(1, Some(10))));
    assert!(!list.update(key("a"), weak.clone(), progress(1, Some(10))));
    assert!(list.update(key("a"), weak.clone(), progress(1, Some(20))));
    assert!(list.update(key("a"), weak.clone(), progress(2, None)));
    assert!(list.update(key("b"), weak, progress(1, None)));
    assert_eq!(list.items().len(), 3);
    assert_eq!(
        list.items().first().map(|item| item.progress.percent),
        Some(Some(20))
    );
    assert!(
        list.cancel_target(&key("a"), 2).is_some() && list.cancel_target(&key("a"), 3).is_none()
    );
    assert!(list.done(&key("a"), 1));
    assert!(!list.done(&key("a"), 1));
    assert!(list.ended(&key("a")));
    assert!(!list.ended(&key("a")));
    assert_eq!(list.items().len(), 1);
    drop(registry);
    assert!(
        list.cancel_target(&key("b"), 1).is_none(),
        "the window closed"
    );
}
