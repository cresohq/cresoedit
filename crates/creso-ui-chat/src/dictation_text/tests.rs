#![expect(
    clippy::unwrap_used,
    reason = "`creso_kit::test` ignores a returned error, so a test must panic to fail"
)]

use creso_kit::component::input::{InlineToken, InputContent, Textarea, TextareaState};
use creso_kit::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window, WindowHandle,
};

use super::{caret_to_keep, insert_transcript, transcript_addition, with_transcript};

#[test]
fn separates_the_transcript_from_the_text_before_it() {
    let added = |existing, transcript| transcript_addition(existing, transcript);
    assert_eq!(added("", " Hello "), Some(String::from("Hello")));
    assert_eq!(added("Before", " Hello "), Some(String::from(" Hello")));
    assert_eq!(added("Before ", "Hello"), Some(String::from("Hello")));
    assert_eq!(added("Before\n", "Hello"), Some(String::from("Hello")));
    assert_eq!(added("Before", "  \n"), None);
}

#[test]
fn only_a_caret_inside_the_text_stays_where_it_is() {
    assert_eq!(caret_to_keep(&(2..2), 5), Some(2));
    assert_eq!(caret_to_keep(&(5..5), 5), None);
    assert_eq!(caret_to_keep(&(0..5), 5), None);
    assert_eq!(caret_to_keep(&(1..3), 5), None);
}

struct Field(Entity<TextareaState>);

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        Textarea::new(&self.0)
    }
}

fn field(content: InputContent, cx: &mut TestAppContext) -> WindowHandle<Field> {
    cx.update(creso_kit::init);
    cx.add_window(|window, cx| {
        Field(cx.new(|cx| {
            let mut input = TextareaState::new(window, cx);
            input.set_value(content, window, cx);
            input
        }))
    })
}

fn update<R>(
    field: WindowHandle<Field>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut TextareaState, &mut Window, &mut Context<'_, TextareaState>) -> R,
) -> R {
    field
        .update(cx, |field, window, cx| {
            field.0.update(cx, |input, cx| f(input, window, cx))
        })
        .unwrap()
}

#[creso_kit::test]
fn a_selection_is_not_replaced_by_the_transcript(cx: &mut TestAppContext) {
    let field = field(InputContent::new("One. Two."), cx);
    update(field, cx, |input, window, cx| {
        input.set_selected_range(0..9, cx);
        insert_transcript(input, "Three.", window, cx);
        assert_eq!(input.value().as_ref(), "One. Two. Three.");
        assert_eq!(input.selected_range(), 16..16);
    });
}

#[creso_kit::test]
fn a_caret_inside_the_text_stays_and_the_transcript_goes_to_the_end(cx: &mut TestAppContext) {
    let field = field(InputContent::new("One. Two."), cx);
    update(field, cx, |input, window, cx| {
        input.set_selected_range(4..4, cx);
        insert_transcript(input, "Three.", window, cx);
        assert_eq!(input.value().as_ref(), "One. Two. Three.");
        assert_eq!(input.selected_range(), 4..4);
    });
}

#[creso_kit::test]
fn attachments_survive_a_dictation_and_undoing_it(cx: &mut TestAppContext) {
    let content = InputContent::new("Sieh dir @a.rs an, @b.rs")
        .with_token(9..14, InlineToken::new("att-1", "@a.rs"))
        .unwrap()
        .with_token(19..24, InlineToken::new("att-2", "@b.rs"))
        .unwrap();
    let field = field(content.clone(), cx);
    update(field, cx, |input, window, cx| {
        insert_transcript(input, "Danke.", window, cx);
        assert_eq!(input.value().as_ref(), "Sieh dir @a.rs an, @b.rs Danke.");
        assert_eq!(input.tokens(), content.tokens());

        input.undo_edit(window, cx);
        assert_eq!(input.content(), content);
    });
}

#[test]
fn a_draft_outside_the_field_keeps_its_tokens() {
    let content = InputContent::new("See @main.rs")
        .with_token(4..12, InlineToken::new("file", "@main.rs"))
        .unwrap();
    let longer = with_transcript(&content, " please ");
    assert_eq!(longer.text().as_ref(), "See @main.rs please");
    assert_eq!(longer.tokens(), content.tokens());
    assert_eq!(with_transcript(&content, " "), content);
}
