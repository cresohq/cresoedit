//! The last font to fall back to.

use crate::{FontId, PlatformTextSystem};

/// Any installed font that can draw text, for a system that has none of the fallback families.
pub(crate) fn any_font(text_system: &dyn PlatformTextSystem) -> Option<FontId> {
    let mut names = text_system.all_font_names();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .find_map(|name| text_system.font_id(&crate::font(name)).ok())
}
