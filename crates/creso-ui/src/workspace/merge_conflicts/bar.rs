//! The bar above a conflict: the buttons to resolve it, the agent's progress, and the choice to
//! take or drop its proposal. A thin view: the workspace keeps the state and pushes a
//! [`BarModel`].

use std::cell::Cell;
use std::rc::Rc;

use creso_core::DocumentId;
use creso_core::merge_conflict::ConflictChoice;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::spinner::Spinner;
use creso_kit::component::tooltip::Tooltip;
use creso_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use creso_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::blocks::BlockKey;
use crate::actions::shortcut_text;
use crate::inline_edit::view::{Note, accept_key};
use crate::workspace::CresoWorkspace;

/// What a button of the bar asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BarAction {
    Accept(ConflictChoice),
    Resolve,
    /// Stops the request, also one that still waits.
    Cancel,
    AcceptProposal,
    RejectProposal,
    DismissNote,
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BarPhase {
    Choices,
    Queued,
    Working,
    /// A proposal with this many lines.
    Proposal(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BarModel {
    pub(super) phase: BarPhase,
    /// The agent that works or worked on the block (`Claude`).
    pub(super) agent: SharedString,
    pub(super) note: Option<Note>,
}

pub(super) struct ConflictBar {
    workspace: WeakEntity<CresoWorkspace>,
    doc_id: DocumentId,
    key: BlockKey,
    model: BarModel,
    /// Set by the overlay when the pane is too narrow for the full labels.
    narrow: Rc<Cell<bool>>,
}

impl ConflictBar {
    pub(super) const fn new(
        workspace: WeakEntity<CresoWorkspace>,
        doc_id: DocumentId,
        key: BlockKey,
        model: BarModel,
        narrow: Rc<Cell<bool>>,
    ) -> Self {
        Self {
            workspace,
            doc_id,
            key,
            model,
            narrow,
        }
    }

    /// Shows `model`; renders again only when it changed.
    pub(super) fn set_model(&mut self, model: BarModel, cx: &mut Context<'_, Self>) {
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    fn button(&self, id: &'static str, action: BarAction) -> Button {
        let (workspace, doc_id, key) = (self.workspace.clone(), self.doc_id, self.key);
        Button::new(id).xsmall().on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |ws, cx| {
                super::run_bar_action(ws, doc_id, key, action, window, cx);
            });
        })
    }

    fn choices(&self) -> Vec<AnyElement> {
        let narrow = self.narrow.get();
        let choice =
            |id, long: &'static str, short: &'static str, action, tooltip: &'static str| {
                self.button(id, action)
                    .ghost()
                    .label(if narrow { short } else { long })
                    .tooltip(tooltip)
                    .into_any_element()
            };
        vec![
            choice(
                "conflict-current",
                tr!("git.bar.accept_current"),
                tr!("git.bar.current"),
                BarAction::Accept(ConflictChoice::Current),
                tr!("git.bar.keep_the_current_side_of_this"),
            ),
            choice(
                "conflict-incoming",
                tr!("git.bar.accept_incoming"),
                tr!("git.bar.incoming"),
                BarAction::Accept(ConflictChoice::Incoming),
                tr!("git.bar.keep_the_incoming_side_of_this"),
            ),
            choice(
                "conflict-both",
                tr!("git.bar.accept_both"),
                tr!("git.bar.both"),
                BarAction::Accept(ConflictChoice::Both),
                tr!("git.bar.keep_the_current_side_followed_by"),
            ),
            choice(
                "conflict-agent",
                tr!("git.bar.resolve_with_agent"),
                tr!("git.bar.agent"),
                BarAction::Resolve,
                tr!("git.bar.let_an_agent_propose_a_resolution"),
            ),
        ]
    }

    fn first_row(&self, cx: &Context<'_, Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let agent = &self.model.agent;
        let cancel = || {
            self.button("conflict-cancel", BarAction::Cancel)
                .outline()
                .label(tr!("common.cancel"))
        };
        match self.model.phase {
            BarPhase::Choices => row().children(self.choices()),
            BarPhase::Queued => status(
                tr!("git.bar.waiting_for", agent),
                false,
                vec![cancel()],
                muted,
            ),
            BarPhase::Working => status(
                tr!("git.bar.is_resolving_this_conflict", agent),
                true,
                vec![cancel()],
                muted,
            ),
            BarPhase::Proposal(lines) => {
                let text = match lines {
                    0 => tr!("git.bar.proposes_to_remove_these_lines", agent),
                    1 => tr!("git.bar.proposes_1_line", agent),
                    _ => tr!("git.bar.proposes_lines", agent, lines),
                };
                let accept = self
                    .button("conflict-accept", BarAction::AcceptProposal)
                    .primary()
                    .label(tr!("git.bar.accept_2"))
                    .tooltip(tr!("git.bar.accept", accept_key = accept_key()));
                let reject = self
                    .button("conflict-reject", BarAction::RejectProposal)
                    .outline()
                    .label(tr!("git.bar.reject_2"))
                    .tooltip(tr!(
                        "git.bar.reject",
                        shortcut_text = shortcut_text("{key:escape}")
                    ));
                status(text, false, vec![accept, reject], muted)
            }
        }
    }

    fn note(&self, note: &Note, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let color = if note.error {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let text = note.text.clone();
        row()
            .child(
                div()
                    .id("conflict-note")
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .text_color(color)
                    .child(note.text.clone())
                    .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)),
            )
            .child(
                self.button("conflict-note-close", BarAction::DismissNote)
                    .ghost()
                    .icon(IconName::Close)
                    .tooltip(tr!("git.bar.hide_this_message")),
            )
    }
}

/// The bar's first row while an agent is involved: what happens, and the buttons for it.
fn status(text: String, spinner: bool, buttons: Vec<Button>, color: creso_kit::Hsla) -> Div {
    row()
        .when(spinner, |row| {
            row.child(Spinner::new().xsmall().color(color))
        })
        .child(
            div()
                .min_w(px(0.0))
                .truncate()
                .text_xs()
                .text_color(color)
                .child(text),
        )
        .children(
            buttons
                .into_iter()
                .map(|button| div().flex_shrink_0().child(button)),
        )
}

fn row() -> Div {
    div().flex().items_center().gap_1p5().min_w(px(0.0))
}

impl Render for ConflictBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("ConflictBar");
        div()
            .id("merge-conflict")
            .occlude()
            .cursor_default()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_center()
            .child(self.first_row(cx))
            .children(self.model.note.as_ref().map(|note| self.note(note, cx)))
    }
}
