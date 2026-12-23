use gpui_kit::Action;

/// Moves the cursor to the next merge conflict of the file.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct NextConflict;

/// Moves the cursor to the previous merge conflict of the file.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct PreviousConflict;

/// Resolves the conflict at the cursor with its current side.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct AcceptCurrentConflictSide;

/// Resolves the conflict at the cursor with its incoming side.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct AcceptIncomingConflictSide;

/// Resolves the conflict at the cursor with both sides.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct AcceptBothConflictSides;

/// Asks an agent to resolve the conflict at the cursor.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct ResolveConflictWithAgent;

/// Asks an agent to resolve every conflict of the file.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub struct ResolveAllConflictsWithAgent;
