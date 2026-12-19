//! The horizontal box (borders and padding) of a chat tab, free of GPUI so it can be tested.
//!
//! The Expanded strip wraps its tabs greedily, so the active tab must be exactly as wide as an
//! inactive one: otherwise switching chats can re-wrap the rows or shift tabs sideways. The active
//! tab's thick left accent border takes its extra width from the left padding.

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
/// Space between the left border's outer edge and the content of an inactive tab.
const LEFT_INSET: f32 = 11.0;
/// Right padding (`pr_0p5`).
const PADDING_RIGHT: f32 = 2.0;

impl TabBox {
    /// The box of an active or inactive tab; both have the same total width.
    pub(in crate::agent_panel) fn new(is_active: bool) -> Self {
        let border_left = if is_active { ACCENT_BORDER } else { BORDER };
        Self {
            border_left,
            padding_left: LEFT_INSET - border_left,
            padding_right: PADDING_RIGHT,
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

    #[test]
    fn active_and_inactive_tabs_are_equally_wide() {
        let active = TabBox::new(true);
        let inactive = TabBox::new(false);
        assert!((active.horizontal() - inactive.horizontal()).abs() < f32::EPSILON);
        assert!((active.border_left + active.padding_left - 11.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_active_tab_keeps_its_thick_accent() {
        let active = TabBox::new(true);
        let inactive = TabBox::new(false);
        assert!(active.border_left > inactive.border_left);
        assert!(active.padding_left > 0.0);
        assert!((active.border_right - inactive.border_right).abs() < f32::EPSILON);
    }
}
