//! Conversion between PDF user space and the displayed `CropBox` space of the protocol.
//!
//! Displayed space has its origin at the displayed top-left corner of the page box, y pointing
//! down, after the page's own `/Rotate` (clockwise).

use creso_extension_api::paged::PageRotation;

/// A page's visible box in user space plus its `/Rotate`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageBox {
    /// Left, bottom, right, top in user space.
    pub(crate) left: f32,
    pub(crate) bottom: f32,
    pub(crate) right: f32,
    pub(crate) top: f32,
    pub(crate) rotate: PageRotation,
}

impl PageBox {
    const fn width(self) -> f32 {
        self.right - self.left
    }

    const fn height(self) -> f32 {
        self.top - self.bottom
    }

    /// User-space point to displayed space.
    pub(crate) fn to_display(self, x: f32, y: f32) -> (f32, f32) {
        // Unrotated top-left space first.
        let (a, b) = (x - self.left, self.top - y);
        match self.rotate {
            PageRotation::None => (a, b),
            PageRotation::Clockwise => (self.height() - b, a),
            PageRotation::Half => (self.width() - a, self.height() - b),
            PageRotation::CounterClockwise => (b, self.width() - a),
        }
    }

    /// Displayed point to user space.
    pub(crate) fn to_user(self, u: f32, v: f32) -> (f32, f32) {
        let (a, b) = match self.rotate {
            PageRotation::None => (u, v),
            PageRotation::Clockwise => (v, self.height() - u),
            PageRotation::Half => (self.width() - u, self.height() - v),
            PageRotation::CounterClockwise => (self.width() - v, u),
        };
        (self.left + a, self.top - b)
    }

    /// User-space rectangle `[left, bottom, right, top]` to a displayed `[x0, y0, x1, y1]`.
    pub(crate) fn rect_to_display(self, rect: [f32; 4]) -> [f32; 4] {
        let [left, bottom, right, top] = rect;
        let (u0, v0) = self.to_display(left, bottom);
        let (u1, v1) = self.to_display(right, top);
        [u0.min(u1), v0.min(v1), u0.max(u1), v0.max(v1)]
    }

    /// Corners of a displayed box in user space, in `QuadPoints` order: upper-left, upper-right,
    /// lower-left, lower-right as seen on screen.
    pub(crate) fn quad_to_user(self, quad: [f32; 4]) -> [(f32, f32); 4] {
        let [x0, y0, x1, y1] = quad;
        [
            self.to_user(x0, y0),
            self.to_user(x1, y0),
            self.to_user(x0, y1),
            self.to_user(x1, y1),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn page(rotate: PageRotation) -> PageBox {
        PageBox {
            left: 10.0,
            bottom: 20.0,
            right: 110.0,
            top: 220.0,
            rotate,
        }
    }

    #[test]
    fn displayed_corners_follow_the_page_rotation() {
        // The user-space top-left corner (10, 220).
        assert_eq!(page(PageRotation::None).to_display(10.0, 220.0), (0.0, 0.0));
        assert_eq!(
            page(PageRotation::Clockwise).to_display(10.0, 220.0),
            (200.0, 0.0)
        );
        assert_eq!(
            page(PageRotation::Half).to_display(10.0, 220.0),
            (100.0, 200.0)
        );
        assert_eq!(
            page(PageRotation::CounterClockwise).to_display(10.0, 220.0),
            (0.0, 100.0)
        );
    }

    #[test]
    fn user_and_display_round_trip_for_every_rotation() {
        for rotate in [
            PageRotation::None,
            PageRotation::Clockwise,
            PageRotation::Half,
            PageRotation::CounterClockwise,
        ] {
            let page = page(rotate);
            let (u, v) = page.to_display(42.0, 77.0);
            let (x, y) = page.to_user(u, v);
            assert!(
                (x - 42.0).abs() < 1e-4 && (y - 77.0).abs() < 1e-4,
                "{rotate:?}"
            );
            let rect = page.rect_to_display([20.0, 30.0, 40.0, 60.0]);
            assert!(rect[0] < rect[2] && rect[1] < rect[3]);
        }
        let quad = page(PageRotation::None).quad_to_user([0.0, 0.0, 10.0, 5.0]);
        assert_eq!(
            quad,
            [(10.0, 220.0), (20.0, 220.0), (10.0, 215.0), (20.0, 215.0)]
        );
    }
}
