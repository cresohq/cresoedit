use super::*;

fn sources(model: &EditModel) -> Vec<u32> {
    model.pages().iter().map(|page| page.source).collect()
}

fn rotate(pages: &[usize], turn: Turn) -> Edit {
    Edit::Rotate {
        pages: pages.to_vec(),
        turn,
    }
}

fn delete(pages: &[usize]) -> Edit {
    Edit::Delete {
        pages: pages.to_vec(),
    }
}

fn moved(pages: &[usize], target: usize) -> Edit {
    Edit::Move {
        pages: pages.to_vec(),
        target,
    }
}

#[test]
fn rotations_deletes_and_moves_with_undo_and_redo() {
    let mut model = EditModel::new(4);
    assert!(!model.is_dirty() && !model.can_undo());

    assert_eq!(model.apply(&rotate(&[0, 2], Turn::Right)), Ok(()));
    assert_eq!(
        model.pages().first().map(|page| page.rotation),
        Some(Rotation::Clockwise)
    );
    assert!(model.is_dirty());

    assert_eq!(model.apply(&delete(&[1])), Ok(()));
    assert_eq!(sources(&model), [0, 2, 3]);

    assert_eq!(model.apply(&moved(&[2], 0)), Ok(()));
    assert_eq!(sources(&model), [3, 0, 2]);
    assert_eq!(model.apply(&moved(&[0, 1], 3)), Ok(()));
    assert_eq!(sources(&model), [2, 3, 0]);
    assert_eq!(model.apply(&moved(&[0], 0)), Err(EditError::Nothing));

    assert_eq!(model.apply(&Edit::Undo), Ok(()));
    assert_eq!(sources(&model), [3, 0, 2]);
    assert!(model.apply(&Edit::Undo).is_ok() && model.apply(&Edit::Undo).is_ok());
    assert_eq!(sources(&model), [0, 1, 2, 3]);
    assert_eq!(model.apply(&Edit::Redo), Ok(()));
    assert_eq!(sources(&model), [0, 2, 3]);
    assert!(model.apply(&Edit::Undo).is_ok() && model.apply(&Edit::Undo).is_ok());
    assert_eq!(model.apply(&Edit::Undo), Err(EditError::Nothing));
    assert!(
        !model.is_dirty(),
        "undoing everything returns to the saved state"
    );
}

#[test]
fn deleting_every_page_is_refused() {
    let mut model = EditModel::new(2);
    assert_eq!(model.apply(&delete(&[0, 1])), Err(EditError::LastPage));
    assert_eq!(model.apply(&delete(&[0])), Ok(()));
    assert_eq!(model.apply(&delete(&[0])), Err(EditError::LastPage));
    assert_eq!(sources(&model), [1]);
}

#[test]
fn rotating_four_times_is_clean_again_and_saving_moves_the_clean_point() {
    let mut model = EditModel::new(1);
    for _ in 0..4 {
        assert_eq!(model.apply(&rotate(&[0], Turn::Left)), Ok(()));
    }
    assert!(!model.is_dirty());
    assert!(model.can_undo());
    assert_eq!(model.apply(&Edit::Undo), Ok(()));
    assert!(model.is_dirty());
    model.mark_saved();
    assert!(!model.is_dirty());
    assert!(model.can_redo());
}

#[test]
fn highlights_are_added_removed_and_saved_for_kept_pages() {
    let mut model = EditModel::new(3);
    let add = Edit::Highlight {
        marks: vec![
            (0, vec![[1.0, 2.0, 3.0, 4.0]]),
            (2, vec![[5.0, 6.0, 7.0, 8.0]]),
        ],
        color: HighlightColor::Yellow,
    };
    assert_eq!(model.apply(&add), Ok(()));
    let ids: Vec<u64> = model.highlights().iter().map(|h| h.id).collect();
    assert_eq!(ids, [1, 2]);
    let empty = Edit::Highlight {
        marks: vec![(1, Vec::new())],
        color: HighlightColor::Green,
    };
    assert_eq!(model.apply(&empty), Err(EditError::Nothing));
    // Both highlights were one step.
    assert_eq!(model.apply(&Edit::Undo), Ok(()));
    assert_eq!(model.highlights(), &[]);
    assert_eq!(model.apply(&Edit::Redo), Ok(()));
    assert_eq!(model.apply(&delete(&[2])), Ok(()));
    assert_eq!(model.apply(&rotate(&[1], Turn::Right)), Ok(()));
    let (pages, markup) = model.save_request();
    assert_eq!(
        pages,
        vec![
            SavePage {
                source: 0,
                rotation: Rotation::None
            },
            SavePage {
                source: 1,
                rotation: Rotation::Clockwise
            }
        ]
    );
    assert_eq!(
        markup,
        vec![Markup {
            page: 0,
            quads: vec![[1.0, 2.0, 3.0, 4.0]],
            color: HighlightColor::Yellow.rgb(),
        }],
        "the highlight on the deleted page is dropped"
    );
    assert_eq!(model.apply(&Edit::Unhighlight { id: 1 }), Ok(()));
    assert_eq!(model.highlights_on(0).count(), 0);
    assert_eq!(model.apply(&Edit::Undo), Ok(()));
    assert_eq!(model.highlights_on(0).count(), 1);
}

#[test]
fn edits_survive_a_json_round_trip_and_colors_cycle() -> Result<(), serde_json::Error> {
    let edit = Edit::Highlight {
        marks: vec![(3, vec![[1.5, 2.0, 3.0, 4.0]])],
        color: HighlightColor::Pink,
    };
    let json = serde_json::to_value(&edit)?;
    assert_eq!(json.get("edit"), Some(&serde_json::json!("highlight")));
    assert_eq!(serde_json::from_value::<Edit>(json)?, edit);
    assert_eq!(HighlightColor::Pink.next(), HighlightColor::Yellow);
    assert_eq!(HighlightColor::Yellow.next(), HighlightColor::Green);
    Ok(())
}
