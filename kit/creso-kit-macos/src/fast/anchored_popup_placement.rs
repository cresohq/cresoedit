// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The screen area a popup is kept inside. Coordinates are screen points with
//! y growing downwards.

use gpui::{Bounds, Pixels};

/// A screen's whole frame and the part of it windows may use (`visibleFrame`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScreenArea {
    pub(crate) frame: Bounds<Pixels>,
    pub(crate) visible: Bounds<Pixels>,
}

/// The area a popup is kept inside: the visible part of the screen its parent
/// window is shown on. A window is only shown on one screen when displays
/// have separate Spaces, so the anchor's own screen may not show the parent
/// at all. Without a parent screen, the screen holding the anchor's center,
/// then the one overlapping the anchor most.
pub(crate) fn popup_area(
    screens: &[ScreenArea],
    parent_screen: Option<usize>,
    anchor: Bounds<Pixels>,
) -> Option<Bounds<Pixels>> {
    if let Some(screen) = parent_screen.and_then(|index| screens.get(index)) {
        return Some(screen.visible);
    }
    let center = anchor.center();
    screens
        .iter()
        .find(|screen| screen.frame.contains(&center))
        .or_else(|| {
            screens
                .iter()
                .max_by(|a, b| overlap(a.frame, anchor).total_cmp(&overlap(b.frame, anchor)))
        })
        .map(|screen| screen.visible)
}

fn overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let intersection = a.intersect(&b);
    intersection.size.width.as_f32().max(0.) * intersection.size.height.as_f32().max(0.)
}

#[cfg(test)]
mod tests {
    use super::{ScreenArea, popup_area};
    use gpui::{Bounds, point, px, size};

    fn screens() -> [ScreenArea; 2] {
        // A 3008x1692 screen with a 1800x1169 one to its right, bottoms aligned.
        [
            ScreenArea {
                frame: Bounds::new(point(px(0.), px(-1692.)), size(px(3008.), px(1692.))),
                visible: Bounds::new(point(px(74.), px(-1662.)), size(px(2934.), px(1662.))),
            },
            ScreenArea {
                frame: Bounds::new(point(px(3008.), px(-1169.)), size(px(1800.), px(1169.))),
                visible: Bounds::new(point(px(3008.), px(-1131.)), size(px(1800.), px(1131.))),
            },
        ]
    }

    #[test]
    fn keeps_to_the_screen_showing_the_parent() {
        // The anchor's center is on the second screen, the parent is shown on the first.
        let anchor = Bounds::new(point(px(2977.), px(-647.)), size(px(198.), px(30.)));
        assert_eq!(
            popup_area(&screens(), Some(0), anchor),
            Some(screens()[0].visible)
        );
    }

    #[test]
    fn without_a_parent_screen_uses_the_anchors() {
        let anchor = Bounds::new(point(px(2977.), px(-647.)), size(px(198.), px(30.)));
        assert_eq!(
            popup_area(&screens(), None, anchor),
            Some(screens()[1].visible)
        );
        let off_screen = Bounds::new(point(px(2990.), px(-1500.)), size(px(10.), px(10.)));
        assert_eq!(
            popup_area(&screens(), None, off_screen),
            Some(screens()[0].visible)
        );
        assert_eq!(popup_area(&[], None, anchor), None);
    }
}
