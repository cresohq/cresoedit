//! A shared frame around one text control and its addons.
//!
//! The parts follow shadcn's input group: [`InputGroup`] is the frame,
//! [`InputGroupInput`] and [`InputGroupTextarea`] are the ordinary [`Input`]
//! and [`Textarea`] placed in it, [`InputGroupAddon`] holds text, icons and
//! buttons on one of its four sides, [`InputGroupButton`] is a [`Button`] with
//! compact input-group presentation and [`InputGroupText`] is muted text. The
//! caller keeps the `InputState` or `TextareaState`; the group owns only
//! composition and the frame.

#[cfg(test)]
mod tests;
