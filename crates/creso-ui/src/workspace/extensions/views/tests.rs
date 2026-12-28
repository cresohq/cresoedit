use std::sync::Arc;

use super::model::{ViewKey, ViewStatusItem};
use super::status_menu::Hidden;
use super::{Context, CresoWorkspace, refresh_extension_view};
use super::{ExtensionViews, Rebuilt, TreeButton, WindowContext};

#[cfg(test)]
impl super::super::ExtensionSidebar {
    pub(crate) fn perf_label(&self) -> Option<&str> {
        self.views.status.first().map(|item| item.label.as_str())
    }
    pub(crate) fn perf_refresh(ws: &mut CresoWorkspace, cx: &Context<'_, CresoWorkspace>) {
        if let Some(item) = ws.extensions.views.status.first().cloned() {
            refresh_extension_view(ws, &item.key, cx);
        }
    }
    pub(crate) fn perf_panel(
        &self,
    ) -> Option<creso_kit::Entity<crate::extension_panel::ExtensionPanel>> {
        self.views
            .panels
            .values()
            .next()
            .map(|open| open.entity.clone())
    }
    pub(crate) fn stop_perf_views(&mut self) {
        self.views.stop_all();
    }
}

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

#[test]
fn rebuilding_reports_status_and_tree_changes_apart() {
    let item = ViewStatusItem {
        key: key("stars"),
        label: "★ 26".to_owned(),
        tooltip: "26 stars".to_owned(),
    };
    let button = TreeButton {
        key: key("tree"),
        title: "Tree".to_owned(),
    };
    let hidden = Hidden(std::collections::BTreeSet::new());
    let context = WindowContext::default();

    // Without live views nothing applies, so everything that was shown goes away.
    let mut views = ExtensionViews {
        status: Arc::from(vec![item.clone()]),
        trees: Arc::from(vec![button]),
        ..ExtensionViews::default()
    };
    let both = views.rebuild(&context, &hidden);
    assert!(both.status && both.trees);
    assert_eq!(views.rebuild(&context, &hidden), Rebuilt::default());

    // Only the status items changed: the workspace needs no redraw.
    let mut views = ExtensionViews {
        status: Arc::from(vec![item]),
        ..ExtensionViews::default()
    };
    let status_only = views.rebuild(&context, &hidden);
    assert!(status_only.status && !status_only.trees);
}
