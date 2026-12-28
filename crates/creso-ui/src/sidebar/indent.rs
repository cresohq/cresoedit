use creso_kit::rems;

/// Horizontal step per tree nesting level in `rem`.
const DEPTH_STEP_REMS: f32 = 0.875;
/// Uniform row height for explorer tree rows.
pub(super) const TREE_ROW_HEIGHT_REMS: f32 = 1.625;
/// Base left inset for depth-0 rows in `rem`.
const BASE_INDENT_REMS: f32 = 0.375;

/// Converts a tree nesting depth into a scalable horizontal indentation offset in `rem`.
pub(crate) fn depth_indent_rems(depth: usize) -> creso_kit::Rems {
    let clamped = u16::try_from(depth.min(16)).unwrap_or(16);
    rems(f32::mul_add(
        f32::from(clamped),
        DEPTH_STEP_REMS,
        BASE_INDENT_REMS,
    ))
}

/// Horizontal offset in `rem` for the vertical indent guide line belonging to ancestor `level`.
pub(super) fn indent_guide_rems(level: usize) -> creso_kit::Rems {
    let clamped = u16::try_from(level.min(16)).unwrap_or(16);
    rems(f32::mul_add(
        f32::from(clamped),
        DEPTH_STEP_REMS,
        BASE_INDENT_REMS + 0.4375,
    ))
}
