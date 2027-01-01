//! The Community label, author, and Source link of third-party catalog extensions.

use creso_extensions::addons::{CatalogSource, Release};
use creso_kit::component::Sizable;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::{Context, Div, ParentElement, Styled, div};

use super::super::panel::message;
use crate::workspace::CresoWorkspace;

/// The line in the details of a third-party catalog extension, or `None` for CresoEdit's own extensions.
pub(super) fn render_community(release: &Release, cx: &Context<'_, CresoWorkspace>) -> Option<Div> {
    if !release.is_community() {
        return None;
    }
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(message(&community_label(release.source.as_ref()), cx));
    if let Some(source) = &release.source {
        let url = source.url();
        row = row.child(
            Button::new(format!("addon-source-{}", release.manifest.id))
                .small()
                .link()
                .label(tr!("extensions.community.source"))
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    }
    Some(row)
}

/// `Community · by <author>`, or just `Community` without a recorded source.
pub(super) fn community_label(source: Option<&CatalogSource>) -> String {
    source.map_or_else(
        || tr!("extensions.community.community").to_owned(),
        |source| {
            tr!(
                "extensions.community.community_by",
                author = source.author.trim()
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use creso_extensions::addons::CatalogSource;

    use super::community_label;

    #[test]
    fn label_names_the_author() {
        let source = CatalogSource {
            repository: "https://github.com/jane/reverse".to_owned(),
            commit: "0".repeat(40),
            author: " Jane Doe ".to_owned(),
        };
        assert_eq!(community_label(Some(&source)), "Community · by Jane Doe");
        assert_eq!(community_label(None), "Community");
    }
}
