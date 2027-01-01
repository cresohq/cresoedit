//! Two computers with real servers, and a phone that reaches both.

use std::error::Error;

use creso_remote::{
    ClientIdentity, DeviceKind, PairRequest, PairResponse, RemoteBridge, RemoteServerConfig,
    RemoteServerHandle, TicketResponse,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const TABLET: &str = "tablet-000-0000-0002";

struct Desk {
    bridge: RemoteBridge,
    store: ComputerStore,
    server: Option<RemoteServerHandle>,
    port: u16,
    _folder: tempfile::TempDir,
}

/// A device and what one computer gave it.
struct Device {
    address: String,
    token: String,
}

fn send<T: DeserializeOwned>(url: &str, token: &str, body: &Value) -> TestResult<(u16, Option<T>)> {
    let config = ureq::Agent::config_builder().http_status_as_error(false);
    let agent: ureq::Agent = config.build().into();
    let request = agent
        .post(url)
        .header("Authorization", format!("Bearer {token}"));
    let mut response = request.send_json(body)?;
    Ok((
        response.status().as_u16(),
        response.body_mut().read_json().ok(),
    ))
}

impl Desk {
    fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(folder.path().join("state/devices.json"), true);
        bridge.set_connect_devices(true);
        let list = folder.path().join("state/computers.json");
        let mut desk = Self {
            bridge,
            store: ComputerStore::new(list, &folder.path().join("config")),
            server: None,
            port: 0,
            _folder: folder,
        };
        desk.start()?;
        Ok(desk)
    }

    fn start(&mut self) -> TestResult {
        let config = RemoteServerConfig {
            bind_addr: "127.0.0.1".into(),
            port: self.port,
            public_url: None,
            smart_relay: None,
        };
        let server = RemoteServerHandle::start(&config, self.bridge.clone())?;
        self.port = server.bound_addr().port();
        self.server = Some(server);
        Ok(())
    }

    fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Every computer here has the same name.
    fn visitor(&self) -> Visitor {
        Visitor {
            label: "Studio".into(),
            id: self.bridge.computer_id(),
        }
    }

    fn redeem(&self, code: &str, id: &str) -> TestResult<Device> {
        let request = PairRequest {
            code: code.to_owned(),
            device_label: Some("Phone".into()),
            client_id: Some(id.to_owned()),
            kind: Some(DeviceKind::Phone),
        };
        let url = format!("{}/api/v1/pair", self.address());
        let (_, answer) = send::<PairResponse>(&url, "", &serde_json::to_value(request)?)?;
        Ok(Device {
            address: self.address(),
            token: answer.ok_or("not paired")?.token,
        })
    }

    fn phone(&self) -> TestResult<Device> {
        self.redeem(&self.bridge.start_pairing()?.code, "phone-0000-0000-0001")
    }

    /// What `phone` tells this computer about `other`.
    fn offer_of(&self, other: &Self, phone: &Device) -> TestResult<IntroductionDto> {
        let id = self.bridge.computer_id();
        let (_, ticket) = phone.ask_ticket(&id.ok_or("no ID")?)?;
        let ticket = ticket.ok_or("no ticket")?;
        Ok(IntroductionDto {
            host_id: ticket.host_id,
            name: "Studio".into(),
            addresses: vec![other.address()],
            ticket: ticket.ticket,
            invitation: ticket.invitation,
            scanned_ago_secs: None,
        })
    }

    fn take(&self, offer: &IntroductionDto) -> Result<bool, ConnectError> {
        self.take_scanned(offer, unix_secs())
    }

    /// The user scanned the code for it at `scanned_at_secs`.
    fn take_scanned(
        &self,
        offer: &IntroductionDto,
        scanned_at_secs: u64,
    ) -> Result<bool, ConnectError> {
        let waits = waits(offer, scanned_at_secs);
        take_offer(&self.store, &self.visitor(), &waits, false, || true)
    }

    fn list(&self) -> TestResult<Vec<SavedComputer>> {
        Ok(self.store.load()?.computers)
    }

    /// Who is listed here as a computer.
    fn computers(&self) -> usize {
        let devices = self.bridge.list_devices().into_iter();
        let kinds = devices.filter_map(|device| self.bridge.device_identity(&device.id));
        kinds
            .filter(|client: &ClientIdentity| client.kind == DeviceKind::Computer)
            .count()
    }
}

fn waits(offer: &IntroductionDto, scanned_at_secs: u64) -> WaitingOffer {
    WaitingOffer {
        offer: offer.clone(),
        until_secs: u64::MAX,
        scanned_at_secs,
    }
}

impl Device {
    fn ask_ticket(&self, client_id: &str) -> TestResult<(u16, Option<TicketResponse>)> {
        let url = format!("{}/api/v1/connect/tickets", self.address);
        send(&url, &self.token, &json!({ "client_id": client_id }))
    }
}

#[test]
fn two_computers_with_one_name_connect_and_bring_a_tablet_along() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let (at_a, at_b) = (a.phone()?, b.phone()?);
    assert_eq!(a.take(&a.offer_of(&b, &at_b)?), Ok(true));
    assert_eq!(b.take(&b.offer_of(&a, &at_a)?), Ok(true));
    // Again, for example because the answer was lost.
    assert_eq!(a.take(&a.offer_of(&b, &at_b)?), Ok(false));
    for (desk, other) in [(&a, &b), (&b, &a)] {
        let list = desk.list()?;
        let [known] = list.as_slice() else {
            return Err(format!("not one computer: {list:?}").into());
        };
        assert_eq!(known.host_id, other.bridge.computer_id());
        assert!(known.introduces);
        assert_eq!(desk.computers(), 1);
    }

    // The phones are gone; A brings the tablet to B.
    let b_id = b.bridge.computer_id().ok_or("no ID")?;
    let introduction = join(&a.store, TABLET, 0, &b_id, false)?;
    assert_eq!(introduction.addresses, [b.address()]);
    let own = a.list()?.first().ok_or("no computer")?.id.clone();
    let own = a.store.token(&own)?.ok_or("no token")?;
    assert_ne!(introduction.ticket, own.expose(), "the token stays here");
    let tablet = b.redeem(&introduction.ticket, TABLET)?;
    assert_ne!(tablet.token, own.expose());
    assert_eq!(tablet.ask_ticket("another-computer-01")?.0, 403);
    assert_eq!(
        join(&a.store, TABLET, 0, "nobody-00000000001", false),
        Err(ConnectError::Unknown)
    );

    // B removes the tablet: nobody brings it back.
    let devices = b.bridge.list_devices();
    let listed = devices.last().ok_or("no tablet")?;
    assert_eq!(listed.via.as_deref(), Some("Studio"));
    b.bridge.revoke_device(&listed.id)?;
    assert_eq!(
        join(&a.store, TABLET, 0, &b_id, false),
        Err(ConnectError::Refused)
    );
    Ok(())
}

#[test]
fn an_offer_waits_for_a_computer_that_is_off() -> TestResult {
    let (a, mut b) = (Desk::new()?, Desk::new()?);
    let offer = a.offer_of(&b, &b.phone()?)?;
    drop(b.server.take());
    assert_eq!(a.take(&offer), Err(ConnectError::NotReachable));
    assert_eq!(a.list()?, []);
    b.start()?;
    assert_eq!(a.take(&offer), Ok(true));

    let b_id = b.bridge.computer_id().ok_or("no ID")?;
    drop(b.server.take());
    assert_eq!(
        join(&a.store, TABLET, 0, &b_id, false),
        Err(ConnectError::NotReachable)
    );
    Ok(())
}

#[test]
fn a_computer_paired_with_an_invitation_is_left_alone() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let half = "a1".repeat(16);
    let smart = PairingLink::read(&format!("https://{half}.{half}.smart-connect.invalid"));
    let smart = smart.map_err(|_| "no address")?.address;
    let mut known = SavedComputer::new("B".into(), smart.clone(), &[]);
    known.host_id = b.bridge.computer_id();
    a.store
        .change(|saved| saved.computers.push(known.clone()))?;
    let token = Token::new("token").ok_or("no token")?;
    a.store.keep_token(&known.id, &token)?;

    assert_eq!(a.take(&a.offer_of(&b, &b.phone()?)?), Ok(false));
    assert_eq!(a.list()?, [known]);
    assert_eq!(a.computers() + b.computers(), 0);
    // It is never looked for: that would tell others its identity.
    assert_eq!(signed_in_at(&smart, &token), Err(NoHelp::NotReachable));
    let mut offer = a.offer_of(&b, &b.phone()?)?;
    offer.addresses = vec![smart.to_string()];
    assert_eq!(addresses(&offer), []);
    Ok(())
}

#[test]
fn what_the_user_removed_or_turned_off_stays_so() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let phone = b.phone()?;
    let offer = a.offer_of(&b, &phone)?;
    let stopped = take_offer(&a.store, &a.visitor(), &waits(&offer, 0), false, || false);
    assert_eq!(stopped, Err(ConnectError::Refused));
    assert_eq!((a.list()?.len(), b.computers()), (0, 0));

    assert_eq!(a.take(&a.offer_of(&b, &phone)?), Ok(true));
    let id = a.list()?.first().ok_or("no computer")?.id.clone();
    a.store.change(|saved| drop(saved.remove(&id)))?;
    let offer = a.offer_of(&b, &phone)?;
    assert_eq!(a.take(&offer), Err(ConnectError::Removed));
    assert_eq!(a.list()?, []);
    Ok(())
}

#[test]
fn a_computer_from_an_older_version_is_not_listed_twice() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let older = Visitor {
        label: "Studio".into(),
        id: None,
    };
    // The phone reaches it under another address.
    let address = PairingLink::read(&format!("localhost:{}", b.port))?.address;
    let code = b.bridge.start_pairing()?.code;
    let admission = pair(&address, &code, &older)?;
    assert!(!admission.introduces);
    let computer = SavedComputer::new("My desk".into(), address.clone(), &[]);
    a.store.keep_token(&computer.id, &admission.token)?;
    a.store
        .change(|saved| saved.computers.push(computer.clone()))?;

    assert_eq!(a.take(&a.offer_of(&b, &b.phone()?)?), Ok(true));
    let list = a.list()?;
    assert_eq!(list.len(), 1);
    let now = list.first().ok_or("no computer")?;
    assert_eq!((&now.id, now.name.as_str()), (&computer.id, "My desk"));
    assert!(now.introduces && now.pairings == 1);
    assert_eq!(now.address, address, "the user chose it");
    // The phone and the new pairing.
    assert_eq!(b.bridge.list_devices().len(), 2);
    Ok(())
}

#[test]
fn a_connection_that_cannot_be_saved_keeps_the_one_from_before() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let phone = b.phone()?;
    assert_eq!(a.take(&a.offer_of(&b, &phone)?), Ok(true));
    a.store.change(|saved| {
        for known in &mut saved.computers {
            known.introduces = false;
        }
    })?;
    let known = a.list()?.first().ok_or("no computer")?.clone();
    let token = a.store.token(&known.id)?.ok_or("no token")?;
    let offer = a.offer_of(&b, &phone)?;
    // The user removes it in this moment, so the new access is not kept.
    let removed = take_offer(&a.store, &a.visitor(), &waits(&offer, 0), false, || {
        a.store
            .change(|saved| drop(saved.remove(&known.id)))
            .is_ok()
    });
    assert_eq!(removed, Err(ConnectError::Removed));
    assert_eq!((a.list()?.len(), a.store.token(&known.id)?), (0, None));
    // Whoever removed it signs out with the token from before; the new one is gone already.
    assert!(signed_in_at(&known.address, &token).is_ok());
    Ok(())
}

#[test]
fn a_computer_that_was_removed_by_its_address_stays_away() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let phone = b.phone()?;
    let address = PairingLink::read(&b.address())?.address;
    let older = SavedComputer::new("Desk".into(), address, &[]);
    a.store.change(|saved| {
        saved.put(older.clone());
        saved.remove(&older.id);
    })?;
    let offer = a.offer_of(&b, &phone)?;
    assert_eq!(a.take(&offer), Err(ConnectError::Removed));

    // The user pairs with it again, under another address. The old one is no obstacle then.
    let address = PairingLink::read(&format!("localhost:{}", b.port))?.address;
    let admission = pair(&address, &b.bridge.start_pairing()?.code, &a.visitor())?;
    let mut again = SavedComputer::new("Desk".into(), address, &[]);
    again.host_id = admission.host_id;
    a.store.keep_token(&again.id, &admission.token)?;
    a.store.change(|saved| saved.put(again.clone()))?;
    assert_eq!(a.take(&a.offer_of(&b, &phone)?), Ok(true));
    assert_eq!(a.list()?.len(), 1);
    Ok(())
}

#[test]
fn a_computer_that_moved_to_a_new_machine_stays_the_same_entry() -> TestResult {
    let (a, b) = (Desk::new()?, Desk::new()?);
    let phone = b.phone()?;
    assert_eq!(a.take(&a.offer_of(&b, &phone)?), Ok(true));
    let before = a.list()?;
    let b_id = b.bridge.computer_id().ok_or("no ID")?;
    let moved = || {
        a.store.change(|saved| {
            for known in &mut saved.computers {
                known.host_id = Some("the-old-machine-01".into());
            }
        })
    };
    moved()?;
    assert_eq!(a.take(&a.offer_of(&b, &phone)?), Ok(false));
    assert_eq!(a.list()?, before);

    moved()?;
    let old = join(&a.store, TABLET, 0, "the-old-machine-01", false);
    assert_eq!(old, Err(ConnectError::Unknown));
    assert_eq!(a.list()?, before);
    assert!(join(&a.store, TABLET, 0, &b_id, false).is_ok());
    Ok(())
}
