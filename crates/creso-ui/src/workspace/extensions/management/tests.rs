use super::*;

#[test]
fn writes_update_the_tree_and_search_by_id_without_losing_siblings() -> Result<(), &'static str> {
    let mut folders = HashMap::new();
    let mut root = ExtensionList::default();
    let mut search = ExtensionList::default();
    let note = Item::new("one", "Same", ItemKind::Document);
    let sibling = Item::new("two", "Same", ItemKind::Document);
    let book = Item::new("book", "Inbox", ItemKind::Folder);
    Change::Created(None, book.clone()).update_lists(&mut root, &mut folders, &mut search);
    assert_eq!(root.items, std::slice::from_ref(&book));
    for item in [&note, &sibling] {
        Change::Created(Some(book.id.clone()), item.clone()).update_lists(
            &mut root,
            &mut folders,
            &mut search,
        );
        search.items.push(item.clone());
    }
    let inbox = folders.get("book").ok_or("missing notebook")?;
    assert!(inbox.expanded && !inbox.list.has_more);
    Change::Renamed(note, "Draft".into()).update_lists(&mut root, &mut folders, &mut search);
    let renamed = Item::new("one", "Draft", ItemKind::Document);
    assert_eq!(search.items, [renamed.clone(), sibling.clone()]);
    Change::Moved(renamed.clone(), "other".into()).update_lists(
        &mut root,
        &mut folders,
        &mut search,
    );
    assert_eq!(
        folders.get("book").ok_or("missing source")?.list.items,
        std::slice::from_ref(&sibling)
    );
    let other = folders.get("other").ok_or("missing destination")?;
    assert!(other.list.has_more && other.list.page == 0 && other.expanded);
    assert_eq!(other.list.items, std::slice::from_ref(&renamed));
    Change::Trashed(renamed).update_lists(&mut root, &mut folders, &mut search);
    assert_eq!(search.items, [sibling]);
    assert_eq!(
        folders
            .get("other")
            .ok_or("missing destination")?
            .list
            .items,
        Vec::<Item>::new()
    );
    Ok(())
}

#[test]
fn failed_writes_are_never_announced_as_changes() {
    let request =
        ExtensionRequest::Manage(Action::trash(Item::new("id", "Note", ItemKind::Document)));
    assert!(Change::from_result(&request, &Err(ExtensionError::InvalidResponse)).is_none());
    assert!(Change::from_result(&request, &Ok(Response::Changed)).is_some());
}
