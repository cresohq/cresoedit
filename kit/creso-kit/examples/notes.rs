//! The smallest complete program: a window with a text field and a list.
//!
//! Type a note and press Enter to add it. Click a note to remove it.
//!
//! ```sh
//! cargo run -p creso-kit --example notes
//! ```

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::{ActiveTheme as _, Root};
use creso_kit::*;

struct Notes {
    input: Entity<InputState>,
    notes: Vec<SharedString>,
    _input_events: Subscription,
}

impl Notes {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a note"));
        input.update(cx, |input, cx| input.focus(window, cx));
        let input_events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.add(window, cx);
            }
        });
        Self {
            input,
            notes: vec!["Buy milk".into(), "Call the plumber".into()],
            _input_events: input_events,
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.input.read(cx).value();
        if note.trim().is_empty() {
            return;
        }
        self.notes.push(note);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }
}

impl Render for Notes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let hover = theme.accent;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.input)))
                    .child(
                        Button::new("add")
                            .primary()
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
            // Only the rows in view are built.
            .child(
                uniform_list(
                    "notes",
                    self.notes.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let rows = this.notes.iter().enumerate();
                        rows.skip(range.start)
                            .take(range.len())
                            .map(|(index, note)| {
                                div()
                                    .id(index)
                                    .w_full()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .hover(|row| row.bg(hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.notes.remove(index);
                                        cx.notify();
                                    }))
                                    .child(note.clone())
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1(),
            )
    }
}

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(420.), px(360.)),
                cx,
            ))),
            ..Default::default()
        };
        cx.spawn(async move |cx| {
            cx.open_window(options, |window, cx| {
                let notes = cx.new(|cx| Notes::new(window, cx));
                cx.new(|cx| Root::new(notes, window, cx))
            })
            .await
        })
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}
