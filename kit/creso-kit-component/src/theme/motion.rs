// Modified for creso-kit; see kit/ORIGIN.md.
use std::time::Duration;

use gpui_base::Spring;

/// Semantic motion policy shared by styled components.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MotionTokens {
    pub spring_control: Spring,
    pub spring_move: Spring,
}

impl Default for MotionTokens {
    fn default() -> Self {
        Self {
            spring_control: Spring::new(Duration::from_millis(180)),
            spring_move: Spring::new(Duration::from_millis(280))
                .with_damping(0.85)
                .with_epsilon(0.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_and_pixel_springs_use_unit_appropriate_tolerances() {
        let motion = MotionTokens::default();

        assert!(motion.spring_control.epsilon() < 0.01);
        assert_eq!(motion.spring_move.epsilon(), 0.1);
    }
}
