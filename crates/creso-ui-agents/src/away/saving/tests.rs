use std::collections::BTreeSet;
use std::error::Error;

use creso_chats_client::computers::PairingLink;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

fn address(text: &str) -> Result<Address, Box<dyn Error>> {
    Ok(PairingLink::read(text).map_err(|_| "no address")?.address)
}

fn computer(id: &str, host_id: Option<&str>) -> Result<SavedComputer, Box<dyn Error>> {
    let mut computer = SavedComputer::new(id.into(), address(&format!("{id}.local"))?, &[]);
    computer.id = id.into();
    computer.host_id = host_id.map(str::to_owned);
    Ok(computer)
}

#[test]
fn older_looks_are_never_written_over_newer_ones_or_over_computers() -> TestResult {
    let folder = tempfile::tempdir()?;
    let store = ComputerStore::new(folder.path().join("computers.json"), folder.path());
    let (desk, studio) = (computer("desk", None)?, computer("studio", Some("s"))?);
    store.change(|saved| saved.computers = vec![desk.clone(), studio.clone()])?;
    let order = Saves::new();
    let (first, second) = (order.next(), order.next());
    let looks = Looks {
        names: vec![("desk".into(), "Mine".into()), ("gone".into(), "x".into())],
        folds: Folds {
            local: true,
            remote: BTreeSet::from(["desk".into()]),
        },
    };
    order.write(&store, &looks, second)?;
    order.write(&store, &Looks::default(), first)?;
    let saved = store.load()?;
    let named = SavedComputer {
        name: "Mine".into(),
        ..desk
    };
    // The studio was added by the manager, and this editor has not heard of it.
    assert_eq!(saved.computers, [named, studio]);
    assert_eq!(saved.folds, looks.folds);

    forget(&store, "desk")?;
    forget(&store, "studio")?;
    let saved = store.load()?;
    assert!(saved.computers.is_empty() && saved.folds.remote.is_empty());
    assert!(saved.folds.local);
    assert!(saved.removed.has("s") && !saved.removed.has("desk"));
    Ok(())
}

#[test]
fn a_computer_is_known_by_what_it_calls_itself() -> TestResult {
    let token = Token::new("t").ok_or("no token")?;
    let saved = Saved {
        computers: vec![
            computer("old", None)?,
            computer("desk", Some("d"))?,
            computer("studio", Some("s"))?,
        ],
        ..Saved::default()
    };
    for (case, again, at, host_id, expected) in [
        (
            "another address",
            None,
            "new.local",
            Some("d"),
            Some("desk"),
        ),
        (
            "added by an older version",
            None,
            "old.local",
            Some("o"),
            Some("old"),
        ),
        ("an older version", None, "desk.local", None, Some("desk")),
        (
            "another one at its address",
            None,
            "desk.local",
            Some("x"),
            None,
        ),
        (
            "set up anew",
            Some("desk"),
            "desk.local",
            Some("x"),
            Some("desk"),
        ),
        (
            "not the one meant",
            Some("desk"),
            "new.local",
            Some("s"),
            Some("studio"),
        ),
        ("a new one", None, "new.local", Some("x"), None),
    ] {
        let admission = Admission {
            token: token.clone(),
            host_id: host_id.map(str::to_owned),
            introduces: true,
        };
        let found = entry(&saved, again, &address(at)?, &admission);
        let known = saved.computers.iter().find(|known| known.id == found.id);
        assert_eq!(known.map(|known| known.id.as_str()), expected, "{case}");
        assert_eq!(found.host_id.as_deref(), host_id, "{case}");
        assert_eq!((found.pairings, found.address), (1, address(at)?), "{case}");
    }
    Ok(())
}

#[test]
fn pairing_by_hand_brings_back_a_removed_computer() -> TestResult {
    let folder = tempfile::tempdir()?;
    let store = ComputerStore::new(folder.path().join("computers.json"), folder.path());
    let (desk, studio) = (computer("desk", Some("d"))?, computer("studio", Some("s"))?);
    store.change(|saved| saved.computers = vec![desk.clone(), studio])?;
    forget(&store, "desk")?;
    forget(&store, "studio")?;
    assert!(store.load()?.removed.has("d"));
    let paired = Paired {
        store: store.clone(),
        before: desk.address.clone(),
        computer: desk.clone(),
        token: Token::new("new").ok_or("no token")?,
    };
    assert!(matches!(keep(&paired), Ok(None)));
    let saved = store.load()?;
    assert_eq!(saved.computers, [desk]);
    assert!(saved.removed.has("s") && !saved.removed.has("d"));
    Ok(())
}

#[test]
fn a_token_that_cannot_be_kept_leaves_the_one_from_before() -> TestResult {
    let folder = tempfile::tempdir()?;
    // A folder is where the list would be, so it cannot be saved.
    let list = folder.path().join("computers.json");
    std::fs::create_dir(&list)?;
    let store = ComputerStore::new(list, folder.path());
    let mut computer = computer("desk", None)?;
    // Nothing listens there.
    computer.address = address("127.0.0.1:9")?;
    let old = Token::new("old").ok_or("no token")?;
    store.keep_token(&computer.id, &old)?;
    let paired = Paired {
        store,
        before: computer.address.clone(),
        computer,
        token: Token::new("new").ok_or("no token")?,
    };
    assert!(matches!(keep(&paired), Err(AddError::NotSaved(_))));
    assert_eq!(paired.store.token(&paired.computer.id)?, Some(old));
    Ok(())
}
