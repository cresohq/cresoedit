// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Whether the pointer is in the window, for hit testing.
//!
//! `MouseExited` carries the exit position, which lies on the window edge and
//! so is still inside hitboxes flush with that edge (such as maximized title
//! bar buttons on X11). Hit testing ignores the last position from the exit
//! until the next pointer event, so those hitboxes stop showing as hovered.

use crate::{DispatchPhase, FileDropEvent, Frame, HitTest, MouseExitEvent, PlatformInput, Window};

/// Records whether `event` moves the pointer out of the window or back in.
pub(crate) fn note_input(window: &mut Window, event: &PlatformInput) {
    match event {
        PlatformInput::MouseExited(_) => window.fast_pointer_outside = true,
        PlatformInput::KeyDown(_)
        | PlatformInput::KeyUp(_)
        | PlatformInput::ModifiersChanged(_)
        | PlatformInput::MousePressure(_)
        | PlatformInput::FileDrop(FileDropEvent::Exited | FileDropEvent::Ended) => {}
        _ => window.fast_pointer_outside = false,
    }
}

/// Hit tests `frame` at the pointer, or nothing while the pointer is outside.
pub(crate) fn hit_test(window: &Window, frame: &Frame) -> HitTest {
    if window.fast_pointer_outside {
        HitTest::default()
    } else {
        frame.hit_test(window.mouse_position)
    }
}

/// The frames that asked for another one because of a hover.
#[derive(Default)]
pub(crate) struct HoverRebuilds {
    /// The number of the last such frame.
    frame: u64,
    /// How many there were in a row, up to that one.
    in_a_row: u8,
}

/// Has the subtrees around the element being painted built again on the next frame, because it is
/// hovered differently than when it was laid out. An element that its hover style moves away from
/// the pointer would go on forever, so only a few frames in a row ask for another.
fn rebuild_for_hover(window: &mut Window) {
    const MOST_IN_A_ROW: u8 = 3;
    let frame = window.fast_popups.frames;
    let rebuilds = &mut window.fast_layers.hover_rebuilds;
    if rebuilds.frame != frame {
        rebuilds.in_a_row = if rebuilds.frame + 1 == frame {
            rebuilds.in_a_row.saturating_add(1)
        } else {
            1
        };
        rebuilds.frame = frame;
    }
    if rebuilds.in_a_row > MOST_IN_A_ROW {
        return;
    }
    let state = &mut window.retained_state;
    state
        .subtrees_dirty_next_frame
        .extend(state.subtree_stack.iter().cloned());
    window.request_animation_frame();
}

/// Records the hover state an element paints with, so the next mouse move compares against
/// what is on screen. An element can become hovered without a mouse move (an occluding overlay
/// closes under a still pointer); if the move that leaves it compared against a stale `false`,
/// nothing would be redrawn and the hover style would stay (gpui-kit#4072).
///
/// The pointer can also leave the window straight from a hovered element, with no mouse move
/// outside it first (macOS only sends `MouseExited`). Upstream only updates hover styles on
/// mouse moves, so `hover` and `group_hover` stayed on; clear them on the exit too
/// (gpui-kit#3552).
pub(crate) fn note_painted_hover(
    state: &Option<std::rc::Rc<std::cell::RefCell<crate::ElementHoverState>>>,
    style: Option<&crate::StyleRefinement>,
    group: bool,
    hitbox: &crate::HitboxId,
    window: &mut Window,
) {
    let Some(state) = state else {
        return;
    };
    let hovered = !window.last_input_was_touch() && hitbox.is_hovered(window);
    let laid_out_hovered = {
        let mut state = state.borrow_mut();
        let state = if group {
            &mut state.group
        } else {
            &mut state.element
        };
        std::mem::replace(state, hovered)
    };
    // Something opened or closed over the element under a still pointer. What it laid out, an icon
    // in the text color of its hover style for one, still has the other look.
    if laid_out_hovered != hovered && style.is_some_and(|style| style.text.is_some()) {
        rebuild_for_hover(window);
    }

    let state = state.clone();
    let current_view = window.current_view();
    let subtrees = crate::fast::retained::enclosing_retained_subtrees(window);
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let was_hovered = {
            let mut state = state.borrow_mut();
            let hovered = if group {
                &mut state.group
            } else {
                &mut state.element
            };
            std::mem::replace(hovered, false)
        };
        if was_hovered {
            crate::fast::retained::invalidate_retained_subtrees(window, &subtrees);
            cx.notify(current_view);
        }
    });
}
