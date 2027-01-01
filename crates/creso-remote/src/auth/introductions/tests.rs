use std::error::Error;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use super::*;
use crate::auth::{PairFailure, PairedDeviceInfo};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const PHONE: &str = "phone-0000-0000-0001";
const TABLET: &str = "tablet-000-0000-0002";
const OTHER: &str = "0123456789abcdef0123456789abcdef";

fn client(id: &str, kind: DeviceKind) -> Newcomer<'_> {
    Newcomer {
        label: Some("Same name"),
        identity: ClientIdentity::new(Some(id), Some(kind)),
    }
}

struct Host {
    auth: AuthManager,
    path: PathBuf,
    _folder: tempfile::TempDir,
}

impl Host {
    fn new(connects: bool) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("remote-devices.json");
        let mut auth = AuthManager::load_or_empty(path.clone());
        auth.set_connects(connects);
        Ok(Self {
            auth,
            path,
            _folder: folder,
        })
    }

    fn restart(&mut self) {
        self.auth = AuthManager::load_or_empty(self.path.clone());
        self.auth.set_connects(true);
    }

    /// The user types the code on the device.
    fn pair(&mut self, id: &str, kind: DeviceKind) -> TestResult<(PairedDeviceInfo, String)> {
        let code = self.auth.start_pairing()?.code;
        self.redeem(&code, id, kind)
    }

    fn redeem(
        &mut self,
        code: &str,
        id: &str,
        kind: DeviceKind,
    ) -> TestResult<(PairedDeviceInfo, String)> {
        let paired = self.auth.redeem_pairing(IP, code, client(id, kind), None);
        Ok(paired.map_err(|err| format!("{err:?}"))?)
    }

    /// What an older phone asks for.
    fn introduce(&mut self, device_id: &str, client_id: &str) -> Result<String, ConnectError> {
        let made = self.auth.introduce(device_id, client_id, None);
        made.map(|ticket| ticket.secret)
    }

    fn labels(&self) -> Vec<Option<String>> {
        let devices = self.auth.list_devices().into_iter();
        devices.map(|device| device.via).collect()
    }
}

#[test]
fn a_ticket_works_once_for_its_client_and_outlives_a_restart() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let ticket = host.introduce(&phone.id, OTHER)?;
    assert!(!std::fs::read_to_string(&host.path)?.contains(&ticket));
    let id = host.auth.computer_id().map(str::to_owned);
    host.restart();
    assert_eq!(host.auth.computer_id().map(str::to_owned), id);

    let no = Err(PairFailure::InvalidOrExpired);
    let stranger = client("somebody-else-00001", DeviceKind::Computer);
    assert_eq!(host.auth.redeem_pairing(IP, &ticket, stranger, None), no);
    let unnamed = host
        .auth
        .redeem_pairing(IP, &ticket, Some("No identity"), None);
    assert_eq!(unnamed, no);
    let phone_again = client(OTHER, DeviceKind::Phone);
    assert_eq!(host.auth.redeem_pairing(IP, &ticket, phone_again, None), no);

    let (computer, token) = host.redeem(&ticket, OTHER, DeviceKind::Computer)?;
    assert_eq!(computer.via.as_deref(), Some("Same name"));
    assert!(host.auth.verify_token(&token).is_some());
    let again = client(OTHER, DeviceKind::Computer);
    assert_eq!(host.auth.redeem_pairing(IP, &ticket, again, None), no);
    Ok(())
}

#[test]
fn only_devices_paired_by_code_with_the_setting_on_introduce_others() -> TestResult {
    let mut host = Host::new(false)?;
    let (before, _) = host.pair(PHONE, DeviceKind::Phone)?;
    assert_eq!(host.introduce(&before.id, OTHER), Err(ConnectError::Off));
    // Turning it on gives an existing pairing nothing.
    host.auth.set_connects(true);
    let refused = Err(ConnectError::NotAllowed);
    assert_eq!(host.introduce(&before.id, OTHER), refused);
    let code = host.auth.start_pairing()?.code;
    let old_app = host.auth.redeem_pairing(IP, &code, Some("Old app"), None);
    let (old_app, _) = old_app.map_err(|err| format!("{err:?}"))?;
    assert_eq!(host.introduce(&old_app.id, OTHER), refused);

    // Pairing by code again does.
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let ticket = host.introduce(&phone.id, OTHER)?;
    let (computer, _) = host.redeem(&ticket, OTHER, DeviceKind::Computer)?;
    // The computer brings a tablet, and the tablet nobody.
    let ticket = host.introduce(&computer.id, TABLET)?;
    let (tablet, _) = host.redeem(&ticket, TABLET, DeviceKind::Phone)?;
    assert_eq!(host.introduce(&tablet.id, "another-computer-01"), refused);
    // Nobody is introduced to itself.
    let own = host.auth.computer_id().map(str::to_owned);
    let own = own.ok_or("no ID")?;
    assert_eq!(host.introduce(&phone.id, &own), refused);
    Ok(())
}

#[test]
fn an_invitation_counts_like_a_code_and_a_ticket_works_through_one() -> TestResult {
    let mut host = Host::new(true)?;
    let (_, token) = host.pair(PHONE, DeviceKind::Phone)?;
    let proven = Some("key");
    let code = host.auth.start_pairing()?.code;
    let claims = client(PHONE, DeviceKind::Phone);
    let invited = host.auth.redeem_pairing(IP, &code, claims, proven);
    let (invited, its_token) = invited.map_err(|err| format!("{err:?}"))?;
    assert!(host.auth.verify_token(&its_token).is_some());
    assert!(
        host.auth.verify_token(&token).is_none(),
        "the phone is listed once"
    );

    let ticket = host.introduce(&invited.id, OTHER)?;
    let computer = client(OTHER, DeviceKind::Computer);
    let paired = host
        .auth
        .redeem_pairing(IP, &ticket, computer, Some("its key"));
    paired.map_err(|err| format!("{err:?}"))?;
    let listed = host.auth.devices.last().ok_or("not listed")?;
    assert_eq!(listed.identity.as_deref(), Some("its key"));
    assert!(listed.introduces);
    Ok(())
}

#[test]
fn only_a_scan_after_the_removal_brings_a_device_back() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    host.auth.block_client(OTHER);
    for at in host.auth.blocked_at.values_mut() {
        *at -= 60;
    }
    for ago in [59, 60, 600, u64::MAX] {
        let asked = host.auth.introduce(&phone.id, OTHER, Some(ago)).map(drop);
        assert_eq!(asked, Err(ConnectError::Removed), "{ago} seconds ago");
    }
    host.auth.introduce(&phone.id, OTHER, Some(30))?;
    // It is not removed any more, whatever comes late.
    host.auth.introduce(&phone.id, OTHER, Some(600))?;

    // An older phone does not say when: its own pairing counts.
    host.auth.block_client(OTHER);
    assert_eq!(host.introduce(&phone.id, OTHER), Err(ConnectError::Removed));
    // Removed with a version that did not write down when.
    host.auth.blocked_at.clear();
    host.introduce(&phone.id, OTHER)?;

    // A computer only passes on what it knows.
    let (computer, _) = host.pair(OTHER, DeviceKind::Computer)?;
    host.auth.block_client(TABLET);
    host.auth.blocked_at.clear();
    assert_eq!(
        host.introduce(&computer.id, TABLET),
        Err(ConnectError::Removed)
    );
    host.auth.introduce(&computer.id, TABLET, Some(30))?;
    Ok(())
}

#[test]
fn a_computer_that_is_removed_loses_everything_and_others_nothing() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let (_, token) = host.pair(OTHER, DeviceKind::Computer)?;
    let unused = host.introduce(&phone.id, OTHER)?;
    assert_eq!(host.auth.computer_with(&token), None, "it never came");
    assert!(host.auth.verify_token(&token).is_some());
    assert_eq!(host.auth.computer_with(&token).as_deref(), Some(OTHER));

    let mut other = host.auth.list_devices().into_iter().map(|device| device.id);
    let other = other.next_back().ok_or("no computer")?;
    let for_tablet = host.introduce(&other, "tablet-0000-0000-0001")?;

    assert!(!host.auth.was_ended(&token));
    assert!(host.auth.remove_client(OTHER, false)?);
    assert!(host.auth.verify_token(&token).is_none());
    let tablet = client("tablet-0000-0000-0001", DeviceKind::Phone);
    let late = host.auth.redeem_pairing(IP, &for_tablet, tablet, None);
    assert!(late.is_err(), "nobody vouches for it any more");
    let computer = || client(OTHER, DeviceKind::Computer);
    let late = host.auth.redeem_pairing(IP, &unused, computer(), None);
    assert!(late.is_err());
    // The other side ended it, so nothing keeps it away.
    host.introduce(&phone.id, OTHER)?;
    assert!(!host.auth.remove_client(OTHER, true)?);
    host.restart();
    assert!(host.auth.was_ended(&token) && !host.auth.was_ended("other"));
    assert_eq!(host.introduce(&phone.id, OTHER), Err(ConnectError::Removed));
    assert!(host.auth.has_device(&phone.id));
    Ok(())
}

#[test]
fn a_removed_device_comes_back_only_by_code() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let ticket = host.introduce(&phone.id, OTHER)?;
    let (computer, token) = host.redeem(&ticket, OTHER, DeviceKind::Computer)?;
    let open = host.introduce(&computer.id, TABLET)?;
    assert!(host.auth.revoke_device(&computer.id)?);
    assert!(host.auth.verify_token(&token).is_none());
    // What it had started is over as well.
    let tablet = client(TABLET, DeviceKind::Phone);
    assert!(host.auth.redeem_pairing(IP, &open, tablet, None).is_err());
    host.restart();
    let removed = Err(ConnectError::Removed);
    assert_eq!(host.introduce(&phone.id, OTHER), removed);

    let (_, token) = host.pair(OTHER, DeviceKind::Computer)?;
    host.introduce(&phone.id, OTHER)?;
    // One that leaves by itself may come back.
    assert!(host.auth.sign_out(&token)?);
    host.introduce(&phone.id, OTHER)?;

    host.auth.revoke_all()?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    host.introduce(&phone.id, OTHER)?;
    Ok(())
}

#[test]
fn a_client_that_pairs_again_is_listed_once() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, old) = host.pair(PHONE, DeviceKind::Phone)?;
    let (_, lost) = host.pair(PHONE, DeviceKind::Phone)?;
    // The answer may be lost, so the old token works until the new one is used.
    assert!(host.auth.verify_token(&old).is_some());
    assert!(!host.auth.take_replaced());
    let (_, new) = host.pair(PHONE, DeviceKind::Phone)?;
    assert!(host.auth.verify_token(&new).is_some());
    assert!(host.auth.take_replaced());
    for token in [&old, &lost] {
        assert!(host.auth.verify_token(token).is_none());
    }
    assert_eq!(host.labels(), [None]);
    assert!(!host.auth.has_device(&phone.id));

    // A new token that cannot be kept is given back, and the one from before still works.
    let (_, unused) = host.pair(PHONE, DeviceKind::Phone)?;
    assert!(host.auth.sign_out(&unused)?);
    assert!(host.auth.verify_token(&new).is_some());
    Ok(())
}

#[test]
fn a_computer_cannot_take_over_the_access_of_a_phone() -> TestResult {
    let mut host = Host::new(true)?;
    let (_, token) = host.pair(PHONE, DeviceKind::Phone)?;
    let (computer, _) = host.pair(OTHER, DeviceKind::Computer)?;
    let refused = Err(ConnectError::NotAllowed);
    assert_eq!(host.introduce(&computer.id, PHONE), refused);
    assert!(host.auth.verify_token(&token).is_some());

    // Neither that of a phone another computer brought.
    let (second, _) = host.pair("another-computer-01", DeviceKind::Computer)?;
    let first = host.introduce(&computer.id, TABLET)?;
    let (_, lost) = host.redeem(&first, TABLET, DeviceKind::Phone)?;
    let again = host.introduce(&computer.id, TABLET)?;
    let (_, tablet) = host.redeem(&again, TABLET, DeviceKind::Phone)?;
    let meanwhile = host.introduce(&second.id, TABLET)?;
    let (_, other) = host.redeem(&meanwhile, TABLET, DeviceKind::Phone)?;
    assert!(host.auth.verify_token(&tablet).is_some());
    assert!(host.auth.verify_token(&lost).is_none());
    assert!(host.auth.verify_token(&other).is_some());
    assert!(host.auth.verify_token(&tablet).is_some());
    assert_eq!(host.introduce(&second.id, TABLET), refused);
    Ok(())
}

#[test]
fn a_ticket_ends_with_its_issuer_also_after_that_paired_again() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let open = host.introduce(&phone.id, OTHER)?;
    let (phone, token) = host.pair(PHONE, DeviceKind::Phone)?;
    assert!(host.auth.verify_token(&token).is_some());
    host.auth.revoke_device(&phone.id)?;
    let computer = client(OTHER, DeviceKind::Computer);
    assert!(host.auth.redeem_pairing(IP, &open, computer, None).is_err());
    Ok(())
}

#[test]
fn a_ticket_that_waits_outlives_a_few_new_ones() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, _) = host.pair(PHONE, DeviceKind::Phone)?;
    let waits = host.introduce(&phone.id, OTHER)?;
    let unused = host.introduce(&phone.id, OTHER)?;
    host.redeem(&waits, OTHER, DeviceKind::Computer)?;
    let again = client(OTHER, DeviceKind::Computer);
    assert!(host.auth.redeem_pairing(IP, &unused, again, None).is_err());
    for _ in 0..2 * MOST_TICKETS {
        host.introduce(&phone.id, OTHER)?;
    }
    assert_eq!(host.auth.tickets.len(), MOST_TICKETS_OF_ONE);
    Ok(())
}

#[test]
fn copied_files_do_not_make_two_computers_one() -> TestResult {
    let folder = tempfile::tempdir()?;
    let first = id_on(Some("first"), folder.path());
    assert!(first.is_some());
    assert_eq!(id_on(Some("first"), folder.path()), first);
    // The system may not answer once.
    assert_eq!(id_on(None, folder.path()), first);
    let second = id_on(Some("second"), folder.path());
    assert!(second.is_some() && second != first);
    // They may also share the folder.
    for (machine, id) in [("first", &first), ("second", &second), ("first", &first)] {
        assert_eq!(id_on(Some(machine), folder.path()), *id, "{machine}");
    }
    assert_eq!(id_on(None, folder.path()), None, "it could be either");

    let folder = tempfile::tempdir()?;
    let unmarked = id_on(None, folder.path());
    assert!(unmarked.is_some());
    assert_eq!(id_on(Some("first"), folder.path()), unmarked);
    assert_ne!(id_on(Some("second"), folder.path()), unmarked);
    Ok(())
}

#[test]
fn turning_it_off_ends_open_introductions() -> TestResult {
    let mut host = Host::new(true)?;
    let (phone, token) = host.pair(PHONE, DeviceKind::Phone)?;
    let ticket = host.introduce(&phone.id, OTHER)?;
    host.auth.set_connects(false);
    host.auth.set_connects(true);
    let computer = client(OTHER, DeviceKind::Computer);
    assert!(
        host.auth
            .redeem_pairing(IP, &ticket, computer, None)
            .is_err()
    );
    assert!(host.auth.verify_token(&token).is_some());
    Ok(())
}
