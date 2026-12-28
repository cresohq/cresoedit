// Modified for creso-kit; see kit/ORIGIN.md.
use super::{InputBaseState, InputMode};

/// State for a single-line text input.
///
/// This is the shared editing engine in its single-line kind. Multi-line
/// layout, auto-grow, and code-editor configuration do not exist on this type —
/// those methods live on [`super::TextareaState`] and [`super::EditorState`].
pub type InputState = InputBaseState<InputMode>;
