//! Two computers that a phone brings together while no address leads from one to the other.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_chats_client::computers::{
    ComputerEvent, ComputerState, ComputerStore, EndedBy, PairingLink, SavedComputer, Visitor,
    WaitingOffer, end_with, join, pair, take_offer,
};
use creso_remote::{ConnectError, IntroductionDto, TicketResponse};
use creso_smart::{Access, Invitation, Newcomer};
use tokio::runtime::Runtime;

use crate::NO_RELAY;
use crate::common::{Computer, Program, TestResult, next, until};

const TABLET: &str = "tablet-000-0000-0002";

struct Desk {
    computer: Computer,
    store: ComputerStore,
    _folder: tempfile::TempDir,
}

fn unix_secs() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// Waits until the computer itself ends the pairing.
fn ends(program: &Program) -> TestResult {
    while !matches!(next(&program.events)?, ComputerEvent::Ended) {}
    Ok(())
}

fn redeem(invitation: &str, label: &str, client_id: &str) -> TestResult<Access> {
    let phone = Newcomer {
        label,
        client_id: Some(client_id),
        kind: "phone",
    };
    let invitation = Invitation::read(invitation)?;
    let paired = Runtime::new()?.block_on(Access::pair(&invitation, phone))?;
    assert_eq!(paired.connects, label == "Phone", "only who was scanned");
    Ok(paired.access)
}

impl Desk {
    fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let computer = Computer::new(NO_RELAY, None)?;
        computer.bridge.set_connect_devices(true);
        Ok(Self {
            computer,
            store: ComputerStore::new(folder.path().join("list.json"), folder.path()),
            _folder: folder,
        })
    }

    fn visitor(&self) -> Visitor {
        Visitor {
            label: "Studio".into(),
            id: self.computer.bridge.computer_id(),
        }
    }

    fn id(&self) -> TestResult<String> {
        Ok(self.computer.bridge.computer_id().ok_or("no ID")?)
    }

    /// The phone scans the QR code of this computer.
    fn scanned(&self) -> TestResult<Access> {
        redeem(&self.computer.invites()?, "Phone", "phone-0000-0000-0001")
    }

    /// What the phone tells this computer about the one it has `access` to.
    fn hears_of(&self, access: &Access) -> TestResult<WaitingOffer> {
        let asks = serde_json::json!({ "client_id": self.id()?, "scanned_ago_secs": 0 });
        let asked = access.ask("/api/v1/connect/tickets", Some(serde_json::to_vec(&asks)?));
        let answer = Runtime::new()?.block_on(asked)?;
        assert_eq!(answer.status, 200);
        let ticket: TicketResponse = serde_json::from_slice(&answer.body)?;
        Ok(WaitingOffer {
            offer: IntroductionDto {
                host_id: ticket.host_id,
                name: ticket.host_name,
                addresses: Vec::new(),
                ticket: ticket.ticket,
                invitation: ticket.invitation,
                scanned_ago_secs: None,
            },
            until_secs: u64::MAX,
            scanned_at_secs: unix_secs(),
        })
    }

    fn take(&self, waits: &WaitingOffer) -> Result<bool, ConnectError> {
        take_offer(&self.store, &self.visitor(), waits, true, || true)
    }

    fn only(&self) -> TestResult<SavedComputer> {
        let list = self.store.load()?.computers;
        let [only] = list.as_slice() else {
            return Err(format!("not one computer: {list:?}").into());
        };
        Ok(only.clone())
    }

    fn connects(&self) -> TestResult<Program> {
        let known = self.only()?;
        let token = self.store.token(&known.id)?.ok_or("no token")?;
        Program::connects(&known.address, &token)
    }
}

#[test]
fn two_scans_connect_two_computers_which_bring_a_tablet_along() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let (at_a, at_b) = (a.scanned()?, b.scanned()?);
    for (desk, other, access) in [(&a, &b, &at_b), (&b, &a, &at_a)] {
        let waits = desk.hears_of(access)?;
        assert_eq!(desk.take(&waits), Ok(true));
        assert_eq!(desk.take(&waits), Ok(false), "told twice");
        let known = desk.only()?;
        assert!(known.address.is_smart() && known.introduces);
        assert_eq!(known.host_id, other.computer.bridge.computer_id());
        let program = desk.connects()?;
        let _caller = other.computer.greets()?;
        program.is(&ComputerState::Connected)?;
    }

    let b_id = b.id()?;
    let asks = |smart| join(&a.store, TABLET, unix_secs(), &b_id, smart);
    assert_eq!(asks(false), Err(ConnectError::NotReachable), "turned off");
    let brought = asks(true)?;
    assert_eq!(brought.addresses, [] as [&str; 0]);
    let tablet = redeem(
        &brought.invitation.ok_or("no invitation")?,
        "Tablet",
        TABLET,
    )?;
    let me = Runtime::new()?.block_on(tablet.ask("/api/v1/me", None))?;
    assert_eq!(me.status, 200);
    Ok(())
}

#[test]
fn a_computer_with_an_address_is_reached_from_anywhere_after_a_scan() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let address = PairingLink::read(&format!("127.0.0.1:{}", b.computer.port))?.address;
    let code = b.computer.bridge.start_pairing()?.code;
    let admission = pair(&address, &code, &a.visitor())?;
    let mut known = SavedComputer::new("Mine".into(), address, &[]);
    known.host_id = admission.host_id;
    known.introduces = admission.introduces;
    a.store.keep_token(&known.id, &admission.token)?;
    a.store.change(|saved| saved.put(known.clone()))?;

    let waits = a.hears_of(&b.scanned()?)?;
    let without = take_offer(&a.store, &a.visitor(), &waits, false, || true);
    assert_eq!(without, Ok(false), "Smart Connect is off here");

    // While Smart Connect does not get through, the address stays and the introduction waits.
    let mut blocked = waits.clone();
    let mut invitation = Invitation::read(&blocked.offer.invitation.ok_or("no invitation")?)?;
    invitation.addresses = vec!["127.0.0.1:1".parse()?];
    blocked.offer.invitation = Some(invitation.to_string());
    assert_eq!(a.take(&blocked), Err(ConnectError::NotReachable));
    assert!(!a.only()?.address.is_smart());

    assert_eq!(a.take(&waits), Ok(true));
    let now = a.only()?;
    assert!(now.address.is_smart());
    assert_eq!((now.id, now.name), (known.id, known.name));
    Ok(())
}

#[test]
fn a_computer_that_ends_the_pairing_says_so_and_a_new_scan_brings_it_back() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let at_b = b.scanned()?;
    let first = a.hears_of(&at_b)?;
    assert_eq!(a.take(&first), Ok(true));
    let program = a.connects()?;
    let _caller = b.computer.greets()?;
    program.is(&ComputerState::Connected)?;

    assert!(
        end_with(&b.store, &a.id()?, EndedBy::User, unix_secs(), true)
            .is_ok_and(|changed| !changed)
    );
    // Without blocking: the clock would have to go on for a later scan.
    b.computer.bridge.remove_computer(&a.id()?, false)?;
    ends(&program)?;
    // Also later, when it only asks again.
    ends(&a.connects()?)?;

    // The user removes it here, too, and the phone still has the introduction from before.
    assert!(end_with(
        &a.store,
        &b.id()?,
        EndedBy::User,
        unix_secs(),
        true
    )?);
    assert_eq!(a.store.load()?.computers, []);
    assert_eq!(a.take(&first), Err(ConnectError::Removed));
    let scanned = WaitingOffer {
        scanned_at_secs: unix_secs() + 10,
        ..a.hears_of(&b.scanned()?)?
    };
    assert_eq!(a.take(&scanned), Ok(true));
    until("the computer", || a.only().ok())?;
    Ok(())
}
