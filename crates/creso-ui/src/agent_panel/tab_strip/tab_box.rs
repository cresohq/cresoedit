//! The horizontal box (borders and padding) of a chat tab, free of GPUI so it can be tested.
//!
//! The Expanded strip wraps its tabs greedily, so the active tab must be exactly as wide as an
//! inactive one: otherwise switching chats can re-wrap the rows or shift tabs sideways. The active
//! tab's thick left accent border takes its extra width from the left padding. Borders stay in
//! pixels while the padding follows the interface zoom (the rem size), like the rest of the strip.

/// Borders and padding of a chat tab along the row, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::agent_panel) struct TabBox {
    pub(in crate::agent_panel) border_left: f32,
    pub(in crate::agent_panel) padding_left: f32,
    pub(in crate::agent_panel) padding_right: f32,
    pub(in crate::agent_panel) border_right: f32,
}

/// Width of every border except the active tab's left accent.
const BORDER: f32 = 1.0;
/// Width of the active tab's left accent border.
const ACCENT_BORDER: f32 = 4.0;
/// Left padding of an inactive tab, in rems (`pl_2p5`).
const PADDING_LEFT_REMS: f32 = 0.625;
/// Right padding, in rems (`pr_0p5`).
const PADDING_RIGHT_REMS: f32 = 0.125;

impl TabBox {
    /// The box of an active or inactive tab at the given rem size; both have the same total width.
    pub(in crate::agent_panel) fn new(is_active: bool, rem: f32) -> Self {
        let inset = PADDING_LEFT_REMS.mul_add(rem, BORDER);
        let border_left = if is_active { ACCENT_BORDER } else { BORDER };
        Self {
            border_left,
            padding_left: (inset - border_left).max(0.0),
            padding_right: PADDING_RIGHT_REMS * rem,
            border_right: BORDER,
        }
    }

    /// Left border, left padding, right padding, and right border together.
    #[cfg(test)]
    fn horizontal(self) -> f32 {
        self.border_left + self.padding_left + self.padding_right + self.border_right
    }
}

#[cfg(test)]
mod tests {
    use super::TabBox;

    /// Rem sizes from the smallest to the largest interface zoom (70 % to 200 %).
    const REMS: [f32; 4] = [11.2, 16.0, 20.0, 32.0];

    #[test]
    fn active_and_inactive_tabs_are_equally_wide() {
        for rem in REMS {
            let active = TabBox::new(true, rem);
            let inactive = TabBox::new(false, rem);
            assert!((active.horizontal() - inactive.horizontal()).abs() < 1e-4);
        }
        let inactive = TabBox::new(false, 16.0);
        assert!((inactive.border_left + inactive.padding_left - 11.0).abs() < f32::EPSILON);
    }

    #[test]
    fn padding_follows_the_interface_zoom() {
        let small = TabBox::new(false, 11.2);
        let large = TabBox::new(false, 32.0);
        assert!(small.horizontal() < TabBox::new(false, 16.0).horizontal());
        assert!(large.padding_left > small.padding_left);
        assert!(large.padding_right > small.padding_right);
    }

    #[test]
    fn the_active_tab_keeps_its_thick_accent() {
        for rem in REMS {
            let active = TabBox::new(true, rem);
            let inactive = TabBox::new(false, rem);
            assert!(active.border_left > inactive.border_left);
            assert!(active.padding_left > 0.0);
            assert!((active.border_right - inactive.border_right).abs() < f32::EPSILON);
        }
    }
}
