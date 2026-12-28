use creso_kit::Action;

/// Lists the references of the symbol at the cursor.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso)]
pub struct FindReferences;

/// Renames the symbol at the cursor across files.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso)]
pub struct RenameSymbol;

/// Opens the Problems list.
#[derive(Action, Clone, Debug, Default, PartialEq, Eq)]
#[action(namespace = creso)]
pub struct ShowProblems;
