//! Help links shared by the Pilot and pull request views.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{Icon, Sizable};

/// Online documentation of Creso Pilot and the PR view.
const DOCS_URL: &str = "https://github.com/cresohq/cresoedit/blob/main/docs/creso-pilot.md";

/// "Docs" button opening the Pilot and PR view documentation.
pub fn pilot_docs_button(id: &'static str) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::Info).xsmall())
        .label(tr!("shared.documentation.docs"))
        .tooltip(tr!("shared.documentation.how_creso_pilot_and_the_pull"))
        .on_click(|_, _, cx| cx.open_url(DOCS_URL))
}
