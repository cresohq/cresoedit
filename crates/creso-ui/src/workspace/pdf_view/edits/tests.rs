use super::*;

fn sources(model: &EditModel) -> Vec<u32> {
    model.pages().iter().map(|page| page.source).collect()
}

#[test]
fn rotations_deletes_and_moves_with_undo_and_redo() {
    let mut model = EditModel::new(4);
    assert!(!model.is_dirty() && !model.can_undo());

    assert_eq!(model.rotate(&[0, 2], Turn::Right), Ok(()));
    assert_eq!(
        model.pages().first().map(|page| page.rotation),
        Some(PageRotation::Clockwise)
    );
    assert!(model.is_dirty());

    assert_eq!(model.delete(&[1]), Ok(()));
    assert_eq!(sources(&model), [0, 2, 3]);

    assert_eq!(model.move_pages(&[2], 0), Ok(()));
    assert_eq!(sources(&model), [3, 0, 2]);
    assert_eq!(model.move_pages(&[0, 1], 3), Ok(()));
    assert_eq!(sources(&model), [2, 3, 0]);
    assert_eq!(model.move_pages(&[0], 0), Err(EditError::Nothing));

    assert!(model.undo());
    assert_eq!(sources(&model), [3, 0, 2]);
    assert!(model.undo() && model.undo());
    assert_eq!(sources(&model), [0, 1, 2, 3]);
    assert!(model.redo());
    assert_eq!(sources(&model), [0, 2, 3]);
    assert!(model.undo() && model.undo());
    assert!(!model.undo());
    assert!(
        !model.is_dirty(),
        "undoing everything returns to the saved state"
    );
}

#[test]
fn deleting_every_page_is_refused() {
    let mut model = EditModel::new(2);
    assert_eq!(model.delete(&[0, 1]), Err(EditError::LastPage));
    assert_eq!(model.delete(&[0]), Ok(()));
    assert_eq!(model.delete(&[0]), Err(EditError::LastPage));
    assert_eq!(sources(&model), [1]);
}

#[test]
fn rotating_four_times_is_clean_again() {
    let mut model = EditModel::new(1);
    assert_eq!(model.dirty_change(), None);
    for _ in 0..4 {
        assert_eq!(model.rotate(&[0], Turn::Left), Ok(()));
        if model.is_dirty() {
            model.dirty_change();
        }
    }
    assert!(!model.is_dirty());
    assert_eq!(model.dirty_change(), Some(false));
    assert_eq!(model.dirty_change(), None);
    assert!(model.can_undo());
}

#[test]
fn highlights_are_added_removed_and_saved_for_kept_pages() -> Result<(), EditError> {
    let mut model = EditModel::new(3);
    let ids = model.add_highlights(
        vec![
            (0, vec![[1.0, 2.0, 3.0, 4.0]]),
            (2, vec![[5.0, 6.0, 7.0, 8.0]]),
        ],
        HighlightColor::Yellow,
    )?;
    let [first, second] = ids.as_slice() else {
        return Err(EditError::Nothing);
    };
    let first = *first;
    assert_ne!(first, *second);
    assert_eq!(model.highlights_on(0).count(), 1);
    assert_eq!(
        model.add_highlights(vec![(1, Vec::new())], HighlightColor::Green),
        Err(EditError::Nothing)
    );
    // Both highlights were one step.
    assert!(model.undo());
    assert_eq!(model.highlights().len(), 0);
    assert!(model.redo());
    assert_eq!(model.delete(&[2]), Ok(()));
    assert_eq!(model.rotate(&[1], Turn::Right), Ok(()));
    let (pages, markup) = model.save_request();
    assert_eq!(
        pages,
        vec![
            SavePage {
                source: 0,
                rotation: PageRotation::None
            },
            SavePage {
                source: 1,
                rotation: PageRotation::Clockwise
            }
        ]
    );
    assert_eq!(
        markup.len(),
        1,
        "the highlight on the deleted page is dropped"
    );
    assert_eq!(
        markup.first(),
        Some(&Markup::Highlight {
            page: 0,
            quads: vec![[1.0, 2.0, 3.0, 4.0]],
            color: MarkupColor(HighlightColor::Yellow.rgb()),
        })
    );
    assert_eq!(model.remove_highlight(first), Ok(()));
    assert_eq!(model.highlights_on(0).count(), 0);
    assert!(model.undo());
    assert_eq!(model.highlights_on(0).count(), 1);
    Ok(())
}
