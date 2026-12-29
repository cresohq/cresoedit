//! Glyphs of a damaged font that would panic in the scaler.
//!
//! skrifa reads the first flag of an outline without asking whether it has points
//! (`SimpleGlyph::read_points_fast` in read-fonts), so an outline with data but no contours is out
//! of bounds there.

use skrifa::raw::{FontRef, TableProvider as _, tables::glyf::Glyph, types::GlyphId};
use smallvec::{SmallVec, smallvec};

/// How many parts of a glyph are looked at. Damaged ones may refer to each other forever.
const MAX_PARTS: usize = 256;

/// Whether `glyph_id` or a part of it is an outline without any point.
pub(crate) fn has_no_points(
    font: &cosmic_text::Font,
    db: &cosmic_text::fontdb::Database,
    glyph_id: u16,
) -> bool {
    let index = db.face(font.id()).map_or(0, |face| face.index);
    let Ok(font) = FontRef::from_index(font.data(), index) else {
        return false;
    };
    let (Ok(loca), Ok(glyf)) = (font.loca(None), font.glyf()) else {
        return false;
    };
    let mut parts: SmallVec<[GlyphId; 8]> = smallvec![glyph_id.into()];
    let mut next = 0;
    while let Some(part) = parts.get(next).copied()
        && next < MAX_PARTS
    {
        next += 1;
        match loca.get_glyf(part, &glyf) {
            Ok(Some(Glyph::Simple(outline))) if outline.num_points() == 0 => return true,
            Ok(Some(Glyph::Composite(glyph))) => parts.extend(
                glyph
                    .component_glyphs_and_flags()
                    .map(|(part, _)| GlyphId::from(part))
                    .take(MAX_PARTS),
            ),
            _ => {}
        }
    }
    false
}
