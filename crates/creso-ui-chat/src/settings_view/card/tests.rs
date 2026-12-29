use creso_kit::{
    Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, Window, div, px, red, rems,
};

use super::{CliTaskProgress, card_header, show_task_log, summary_text};

#[test]
fn collapsed_cards_keep_errors_and_running_logs_visible() {
    let mut task = CliTaskProgress::default();
    assert!(!show_task_log(&task, true));
    task.running = true;
    task.logs.push(String::from("Sign in to continue"));
    assert!(show_task_log(&task, false));
    task.running = false;
    task.last_result = Some((false, String::from("Failed")));
    assert!(show_task_log(&task, false));
    task.last_result = Some((true, String::from("Done")));
    assert!(!show_task_log(&task, false));
    assert!(show_task_log(&task, true));
}

/// Width of the switch and buttons in [`Card`].
const ACTIONS_REMS: f32 = 17.0;

/// The header of a card of `width` for an installed CLI with an update.
struct Card {
    width: Pixels,
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let text = summary_text(
            "Copilot",
            "ACP (JSON-RPC 2.0)",
            String::from("1.0.0 · Official Installer · update to 1.0.129"),
            red(),
            red(),
        );
        let icon = div()
            .size(rems(1.25))
            .flex_shrink_0()
            .debug_selector(|| String::from("icon"));
        let actions = div()
            .flex()
            .flex_wrap()
            .debug_selector(|| String::from("actions"))
            .children((0..2).map(|_| div().w(rems(ACTIONS_REMS / 2.0)).h(rems(1.5))));
        div().flex().flex_col().items_start().child(
            card_header(
                div()
                    .flex()
                    .flex_wrap()
                    .child(icon)
                    .child(text.debug_selector(|| String::from("text"))),
                actions,
            )
            .debug_selector(|| String::from("card"))
            .w(self.width),
        )
    }
}

struct Layout {
    card: Bounds<Pixels>,
    icon: Bounds<Pixels>,
    text: Bounds<Pixels>,
    actions: Bounds<Pixels>,
    rem: Pixels,
}

fn layout(width: f32, cx: &mut TestAppContext) -> Option<Layout> {
    let width = px(width);
    let (_, cx) = cx.add_window_view(|_, _| Card { width });
    cx.run_until_parked();
    let rem = cx.update(|window, _| window.rem_size());
    Some(Layout {
        card: cx.debug_bounds("card")?,
        icon: cx.debug_bounds("icon")?,
        text: cx.debug_bounds("text")?,
        actions: cx.debug_bounds("actions")?,
        rem,
    })
}

#[creso_kit::test]
fn the_buttons_stay_right_of_the_summary_in_a_wide_card(cx: &mut TestAppContext) {
    let found = layout(720.0, cx);
    assert!(found.is_some_and(
        |Layout {
             card,
             text,
             actions,
             ..
         }| {
            let gap = actions.left() - text.right();
            gap > px(0.0)
                && actions.right() == card.right()
                && actions.center().y == card.center().y
        }
    ));
}

#[creso_kit::test]
fn a_narrow_card_wraps_its_summary_by_words(cx: &mut TestAppContext) {
    for width in [330.0, 217.0, 160.0] {
        let found = layout(width, cx);
        assert!(
            found.is_some_and(
                |Layout {
                     card,
                     icon,
                     text,
                     actions,
                     rem,
                 }| {
                    // One character per line would take over 40 lines.
                    text.size.height < rem * 10.0
                        && text.left() >= icon.right()
                        && text.right() <= card.right()
                        && actions.top() >= text.bottom()
                        && actions.right() <= card.right()
                }
            ),
            "at a width of {width}"
        );
    }
}

#[creso_kit::test]
fn the_summary_moves_below_the_icon_when_a_word_would_not_fit_next_to_it(cx: &mut TestAppContext) {
    let found = layout(100.0, cx);
    assert!(found.is_some_and(
        |Layout {
             card,
             icon,
             text,
             actions,
             ..
         }| {
            let gap = text.top() - icon.bottom();
            gap >= px(0.0) && text.size.width == card.size.width && actions.top() >= text.bottom()
        }
    ));
}
