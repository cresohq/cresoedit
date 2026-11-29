use creso_core::SplitAxis;

/// Converts a pointer position relative to the split bounds into the first pane's ratio.
pub(super) const fn split_ratio_at(
    axis: SplitAxis,
    position: (f32, f32),
    size: (f32, f32),
) -> Option<f32> {
    let (offset, extent) = match axis {
        SplitAxis::Vertical => (position.0, size.0),
        SplitAxis::Horizontal => (position.1, size.1),
    };
    if extent <= 1.0 {
        return None;
    }
    Some(offset / extent)
}

#[cfg(test)]
mod tests {
    use super::split_ratio_at;
    use creso_core::SplitAxis;

    #[test]
    fn measures_from_the_axis_perpendicular_to_the_divider() {
        let position = (128.0, 48.0);
        let size = (256.0, 192.0);
        assert_eq!(
            split_ratio_at(SplitAxis::Vertical, position, size),
            Some(0.5)
        );
        assert_eq!(
            split_ratio_at(SplitAxis::Horizontal, position, size),
            Some(0.25)
        );
    }

    #[test]
    fn ignores_degenerate_bounds_on_the_active_axis() {
        assert_eq!(
            split_ratio_at(SplitAxis::Vertical, (20.0, 30.0), (1.0, 100.0)),
            None
        );
        assert_eq!(
            split_ratio_at(SplitAxis::Horizontal, (20.0, 30.0), (100.0, 0.0)),
            None
        );
    }

    #[test]
    fn leaves_outside_positions_for_the_layout_to_clamp() {
        assert_eq!(
            split_ratio_at(SplitAxis::Vertical, (-64.0, 0.0), (256.0, 100.0)),
            Some(-0.25)
        );
        assert_eq!(
            split_ratio_at(SplitAxis::Horizontal, (0.0, 128.0), (256.0, 64.0)),
            Some(2.0)
        );
        assert!(
            split_ratio_at(SplitAxis::Horizontal, (0.0, 128.0), (256.0, f32::NAN))
                .is_some_and(f32::is_nan)
        );
    }
}
