//! What the status bar and the sidebar show for extension views, without GPUI.

use std::collections::HashSet;

use creso_extensions::ui::{TreeItem, ViewModel};

/// One view of one extension.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ViewKey {
    pub(crate) extension: String,
    pub(crate) view: String,
}

impl ViewKey {
    const BUTTON_PREFIX: &'static str = "view:";

    /// Id of the sidebar switcher button, distinct from document provider ids.
    pub(crate) fn button_id(&self) -> String {
        format!("{}{}/{}", Self::BUTTON_PREFIX, self.extension, self.view)
    }

    /// Reverses [`Self::button_id`].
    pub(crate) fn from_button_id(id: &str) -> Option<Self> {
        let (extension, view) = id.strip_prefix(Self::BUTTON_PREFIX)?.split_once('/')?;
        Some(Self {
            extension: extension.to_owned(),
            view: view.to_owned(),
        })
    }
}

/// Latest render result of a view.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ViewState {
    Loading,
    Ready(ViewModel),
    Failed(String),
}

/// A status bar item drawn for an extension view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewStatusItem {
    pub(crate) key: ViewKey,
    pub(crate) label: String,
    pub(crate) tooltip: String,
}

/// The status item for a visible status view, or `None` when the extension hid it or has not
/// rendered it yet. A re-render keeps the previous model, so a shown item does not flicker.
pub(crate) fn status_item(
    key: &ViewKey,
    extension_name: &str,
    title: &str,
    state: Option<&ViewState>,
) -> Option<ViewStatusItem> {
    let (label, tooltip) = match state {
        Some(ViewState::Ready(ViewModel::Status { label, tooltip })) => (
            label.clone(),
            tooltip
                .clone()
                .unwrap_or_else(|| format!("{extension_name}: {title}")),
        ),
        None
        | Some(
            ViewState::Loading
            | ViewState::Ready(ViewModel::Hidden | ViewModel::Tree { .. } | ViewModel::Panel(_)),
        ) => {
            return None;
        }
        Some(ViewState::Failed(error)) => {
            (format!("{title} ⚠"), format!("{extension_name}: {error}"))
        }
    };
    Some(ViewStatusItem {
        key: key.clone(),
        label,
        tooltip,
    })
}

/// What the panel entity of a view shows for `state`.
pub(crate) fn panel_state(state: &ViewState) -> crate::extension_panel::PanelState {
    use crate::extension_panel::PanelState;
    match state {
        ViewState::Loading => PanelState::Loading,
        ViewState::Failed(error) => PanelState::Failed(error.clone()),
        ViewState::Ready(ViewModel::Panel(model)) => {
            PanelState::Ready(std::sync::Arc::new((**model).clone()))
        }
        ViewState::Ready(_) => PanelState::Failed("This view returned no panel".to_owned()),
    }
}

/// One visible tree row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeRow {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) description: Option<String>,
    pub(crate) depth: usize,
    pub(crate) has_children: bool,
    pub(crate) expanded: bool,
}

/// Visible rows in display order. `toggled` holds the ids whose expansion the user flipped
/// from the model's default.
pub(crate) fn tree_rows(items: &[TreeItem], toggled: &HashSet<String>) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    push_rows(items, 0, toggled, &mut rows);
    rows
}

fn push_rows(items: &[TreeItem], depth: usize, toggled: &HashSet<String>, rows: &mut Vec<TreeRow>) {
    for item in items {
        let has_children = !item.children.is_empty();
        let expanded = has_children && (item.expanded != toggled.contains(&item.id));
        rows.push(TreeRow {
            id: item.id.clone(),
            label: item.label.clone(),
            description: item.description.clone(),
            depth,
            has_children,
            expanded,
        });
        if expanded {
            push_rows(&item.children, depth + 1, toggled, rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, expanded: bool, children: Vec<TreeItem>) -> TreeItem {
        TreeItem {
            id: id.into(),
            label: id.to_uppercase(),
            description: None,
            children,
            expanded,
        }
    }

    #[test]
    fn rows_follow_default_and_toggled_expansion() {
        let items = vec![
            item("rs", true, vec![item("main", false, Vec::new())]),
            item("md", false, vec![item("readme", false, Vec::new())]),
        ];
        let ids = |rows: Vec<TreeRow>| rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        assert_eq!(
            ids(tree_rows(&items, &HashSet::new())),
            ["rs", "main", "md"]
        );
        let toggled = HashSet::from(["rs".to_owned(), "md".to_owned()]);
        let rows = tree_rows(&items, &toggled);
        assert_eq!(
            rows.iter().map(|row| row.depth).collect::<Vec<_>>(),
            [0, 0, 1]
        );
        assert_eq!(ids(rows), ["rs", "md", "readme"]);
    }

    #[test]
    fn status_items_appear_once_rendered_and_hide_on_request() {
        let key = ViewKey {
            extension: "creso.stats".into(),
            view: "files".into(),
        };
        assert!(status_item(&key, "Stats", "Files", None).is_none());
        assert!(status_item(&key, "Stats", "Files", Some(&ViewState::Loading)).is_none());
        let ready = ViewState::Ready(ViewModel::Status {
            label: "12 files".into(),
            tooltip: None,
        });
        let item = status_item(&key, "Stats", "Files", Some(&ready));
        assert_eq!(
            item.map(|item| (item.label, item.tooltip)),
            Some(("12 files".into(), "Stats: Files".into()))
        );
        assert!(
            status_item(
                &key,
                "Stats",
                "Files",
                Some(&ViewState::Ready(ViewModel::Hidden))
            )
            .is_none()
        );
        let failed = status_item(
            &key,
            "Stats",
            "Files",
            Some(&ViewState::Failed("Stopped".into())),
        );
        assert_eq!(
            failed.map(|item| item.tooltip),
            Some("Stats: Stopped".into())
        );
    }

    #[test]
    fn button_ids_round_trip() {
        let key = ViewKey {
            extension: "creso.stats".into(),
            view: "languages".into(),
        };
        assert_eq!(ViewKey::from_button_id(&key.button_id()), Some(key));
        assert_eq!(ViewKey::from_button_id("creso.joplin"), None);
    }
}
