//! Tests of the scroll state patch in `kit/creso-kit-engine` (`fast/splice.rs`).
//!
//! A cached view drawn again around a nested list that was scrolled to an item and notified
//! (the Explorer inside the sidebar, revealing the active file) kept the scroll state as it was
//! before the scroll. The next time the view around it was drawn, the cached view was built
//! again in full although nothing in it had changed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use creso_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollStrategy,
    StyleRefinement, Styled as _, TestAppContext, UniformListScrollHandle, VisualTestContext,
    Window, div, px, uniform_list,
};

fn slot(height: f32) -> StyleRefinement {
    StyleRefinement::default().w(px(300.0)).h(px(height))
}

/// The view around the cached frame, as the workspace is around the sidebar.
struct Around {
    frame: Entity<Frame>,
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().child(self.frame.clone().cached(slot(300.0)))
    }
}

/// A cached view that holds cached lists, as the sidebar holds the Explorer.
struct Frame {
    lists: Vec<Entity<Rows>>,
    builds: Rc<Cell<usize>>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        div().size_full().children(
            self.lists
                .iter()
                .map(|list| list.clone().cached(slot(100.0))),
        )
    }
}

struct Rows {
    index: usize,
    scroll: UniformListScrollHandle,
    builds: Rc<Cell<usize>>,
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        div().size_full().child(
            uniform_list(("rows", self.index), 200, |range, _, _| {
                range
                    .map(|row| div().h(px(20.0)).child(format!("row {row}")))
                    .collect()
            })
            .track_scroll(&self.scroll)
            .size_full(),
        )
    }
}

struct Fixture {
    cx: VisualTestContext,
    around: Entity<Around>,
    lists: Vec<Entity<Rows>>,
    scroll: UniformListScrollHandle,
    frame_builds: Rc<Cell<usize>>,
    list_builds: Vec<Rc<Cell<usize>>>,
}

impl Fixture {
    /// A frame with `lists` lists that all follow the same scroll handle.
    fn open(lists: usize, cx: &mut TestAppContext) -> Self {
        let scroll = UniformListScrollHandle::new();
        let frame_builds = Rc::new(Cell::new(0));
        let list_builds: Vec<_> = (0..lists).map(|_| Rc::new(Cell::new(0))).collect();
        let made = Rc::new(RefCell::new(None));
        let (cx, _) = super::open(
            {
                let (scroll, frame_builds, list_builds, made) = (
                    scroll.clone(),
                    frame_builds.clone(),
                    list_builds.clone(),
                    made.clone(),
                );
                move |cx| {
                    let lists: Vec<_> = list_builds
                        .into_iter()
                        .enumerate()
                        .map(|(index, builds)| {
                            let scroll = scroll.clone();
                            cx.new(|_| Rows {
                                index,
                                scroll,
                                builds,
                            })
                        })
                        .collect();
                    let frame = cx.new(|_| Frame {
                        lists: lists.clone(),
                        builds: frame_builds,
                    });
                    let around = cx.new(|_| Around { frame });
                    *made.borrow_mut() = Some((around.clone(), lists));
                    vec![around.into()]
                }
            },
            cx,
        );
        let Some((around, lists)) = made.borrow_mut().take() else {
            panic!("the views were not made");
        };
        Self {
            cx,
            around,
            lists,
            scroll,
            frame_builds,
            list_builds,
        }
    }

    fn builds(&self) -> (usize, Vec<usize>) {
        (
            self.frame_builds.get(),
            self.list_builds.iter().map(|builds| builds.get()).collect(),
        )
    }

    /// Scrolls to a row and notifies only the first list, then draws.
    fn scroll_and_notify_first_list(&mut self) {
        let Some(list) = self.lists.first().cloned() else {
            panic!("the fixture has no list");
        };
        self.scroll.scroll_to_item(100, ScrollStrategy::Top);
        self.cx.update(|_, cx| list.update(cx, |_, cx| cx.notify()));
        self.cx.run_until_parked();
    }

    /// Notifies the view around the frame, so the frame is reached again, then draws.
    fn draw_around_frame(&mut self) {
        let around = self.around.clone();
        self.cx
            .update(|_, cx| around.update(cx, |_, cx| cx.notify()));
        self.cx.run_until_parked();
    }
}

#[creso_kit::test]
fn a_frame_around_a_scrolled_list_is_not_built_again_later(cx: &mut TestAppContext) {
    let mut fixture = Fixture::open(1, cx);
    let (frame, lists) = fixture.builds();

    fixture.scroll_and_notify_first_list();
    let scrolled: Vec<usize> = lists.iter().map(|builds| builds + 1).collect();
    assert_eq!(
        fixture.builds(),
        (frame, scrolled.clone()),
        "only the scrolled list is built"
    );

    fixture.draw_around_frame();
    assert_eq!(
        fixture.builds(),
        (frame, scrolled),
        "the frame is still up to date"
    );
}

/// Two lists that follow the same scroll handle are both built by the scroll, the second one
/// without being notified. The frame is drawn around both and stays up to date.
#[creso_kit::test]
fn a_frame_around_two_lists_scrolled_together_is_not_built_again_later(cx: &mut TestAppContext) {
    let mut fixture = Fixture::open(2, cx);
    let (frame, lists) = fixture.builds();

    fixture.scroll_and_notify_first_list();
    let scrolled: Vec<usize> = lists.iter().map(|builds| builds + 1).collect();
    assert_eq!(
        fixture.builds(),
        (frame, scrolled.clone()),
        "both lists follow the scroll"
    );

    fixture.draw_around_frame();
    assert_eq!(
        fixture.builds(),
        (frame, scrolled),
        "the frame is still up to date"
    );
}
