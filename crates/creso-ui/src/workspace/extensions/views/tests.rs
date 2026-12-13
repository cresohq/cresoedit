use std::sync::Arc;

use super::model::{ViewKey, ViewStatusItem};
use super::{ExtensionViews, TreeButton};

fn key(view: &str) -> ViewKey {
    ViewKey {
        extension: "creso.github-stars".to_owned(),
        view: view.to_owned(),
    }
}

#[test]
fn stopping_all_views_clears_status_items_and_tree_buttons() {
    let mut views = ExtensionViews {
        status: Arc::from(vec![ViewStatusItem {
            key: key("stars"),
            label: "★ 26".to_owned(),
            tooltip: "26 stars".to_owned(),
        }]),
        trees: Arc::from(vec![TreeButton {
            key: key("tree"),
            title: "Tree".to_owned(),
        }]),
        ..ExtensionViews::default()
    };

    views.stop_all();

    assert!(views.status_items().is_empty());
    assert!(views.tree_buttons().is_empty());
}
