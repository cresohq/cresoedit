//! The whole way without a relay: the invitation, pairing, the connection, and its end. Both sides
//! are on this computer.

#[path = "../common/mod.rs"]
mod common;
mod connects;
mod on_demand;

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::{Arc, Barrier};

use common::{Computer, Program, TestResult, next, until, visitor};
use creso_chats_client::computers::{
    Address, ComputerState, ComputerStore, PairError, PairingLink, Path, Token, is_invitation,
    pair, pair_invited, sign_out,
};
use creso_remote::SmartRelay;
use creso_smart::{Access, Invitation, Line, request};

/// Nothing answers there.
const NO_RELAY: &str = "http://127.0.0.1:1";

#[test]
fn an_invitation_pairs_one_device_which_then_connects_until_it_is_removed() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let invitation = computer.invites()?;
    assert!(is_invitation(&invitation));
    let scanned = creso_remote::build_pairing_qr_text(
        "http://192.168.1.20:4789/?pair=ABCD-EFGH-JKLM",
        Some(&invitation),
    );
    assert!(is_invitation(&scanned));
    let (address, admission) = pair_invited(&invitation, &visitor("Laptop"))?;
    let token = admission.token;
    assert!(address.is_smart());
    assert_eq!(admission.host_id, computer.bridge.computer_id());
    assert!(!admission.introduces, "automatic connections are off there");
    let devices = computer.bridge.list_devices();
    let [device] = devices.as_slice() else {
        return Err(format!("{devices:?}").into());
    };
    assert_eq!(device.label, "Laptop");
    // A used one pairs nobody, and neither does its code in the local network.
    assert_eq!(
        pair_invited(&invitation, &visitor("Thief")),
        Err(PairError::WrongCode)
    );
    let code = Invitation::read(&invitation)?.code;
    let local = PairingLink::read(&format!("127.0.0.1:{}", computer.port))?.address;
    assert_eq!(
        pair(&local, &code, &visitor("Thief")),
        Err(PairError::WrongCode)
    );

    let program = Program::connects(&address, &token)?;
    let _caller = computer.greets()?;
    assert_eq!(program.path()?, Some(Path::Lan));
    program.is(&ComputerState::Connected)?;
    assert!(computer.bridge.revoke_device(&device.id)?);
    assert_eq!(program.path()?, None, "the old way must not stay");
    until("the end", || program.events.is_closed().then_some(()))?;
    let again = Program::connects(&address, &token)?;
    assert!(
        again.is(&ComputerState::Connected).is_err(),
        "it was removed"
    );
    Ok(())
}

#[test]
fn of_two_devices_at_the_same_time_one_is_paired() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let invitation = Arc::new(computer.invites()?);
    let start = Arc::new(Barrier::new(2));
    let devices = ["One", "Two"].map(|label| {
        let (invitation, start) = (Arc::clone(&invitation), Arc::clone(&start));
        std::thread::spawn(move || {
            start.wait();
            pair_invited(&invitation, &visitor(label)).map(|_| ())
        })
    });
    let mut results = Vec::new();
    for device in devices {
        results.push(device.join().map_err(|_| "a device panicked")?);
    }
    results.sort_by_key(Result::is_err);
    assert_eq!(results, [Ok(()), Err(PairError::WrongCode)]);
    assert_eq!(computer.bridge.list_devices().len(), 1);
    Ok(())
}

#[test]
fn what_is_no_good_invitation_leaves_nothing_behind() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let other = Computer::new(NO_RELAY, None)?;
    let invitation = computer.invites()?;
    let (start, end) = invitation.split_at(invitation.len() - 1);
    for damaged in [
        start.to_owned(),
        format!("{start}{end}AAAA"),
        "CRESO-CONNECT-1.".into(),
    ] {
        assert_eq!(
            pair_invited(&damaged, &visitor("Laptop")),
            Err(PairError::Damaged),
            "{damaged}"
        );
    }

    // Somebody sends the device to another computer: the one of the invitation has to answer.
    let mut wrong = Invitation::read(&invitation)?;
    wrong.addresses = Invitation::read(&other.invites()?)?.addresses;
    let wrong = pair_invited(&wrong.to_string(), &visitor("Laptop"));
    assert!(
        matches!(wrong, Err(PairError::NotReachable(_))),
        "{wrong:?}"
    );

    // The user closed it.
    computer.bridge.cancel_pairing();
    assert_eq!(
        pair_invited(&invitation, &visitor("Laptop")),
        Err(PairError::WrongCode)
    );
    for computer in [&computer, &other] {
        assert_eq!(computer.bridge.list_devices().len(), 0);
    }
    Ok(())
}

#[test]
fn without_signing_in_there_is_only_pairing() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let (_, token) = computer.paired()?;
    let bearer = access_of(&token)?.token;
    // Another device that was let in because there is an invitation.
    let invitation = Invitation::read(&computer.invites()?)?;
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let line = Line::open(&creso_smart::Reach::invited(&invitation)?).await?;
        for route in [
            "/",
            "/api/v1/health",
            "/api/v1/me",
            "/api/smart/v1/way",
            "/api/v1/pair",
        ] {
            let answer = request(line.stream().await?, route, None, None).await?;
            assert_eq!(answer.status, 401, "{route}");
            // The token of another device is worth nothing here.
            let answer = request(line.stream().await?, route, Some(&bearer), None).await?;
            assert_eq!(answer.status, 401, "{route} with a stolen token");
        }
        line.close().await;
        TestResult::Ok(())
    })?;
    // Nor is it in the local network, where nobody proves who they are.
    let mut plain = TcpStream::connect(("127.0.0.1", computer.port))?;
    let asks = format!(
        "GET /api/v1/me HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {bearer}\r\nConnection: close\r\n\r\n"
    );
    plain.write_all(asks.as_bytes())?;
    let mut answer = String::new();
    plain.read_to_string(&mut answer)?;
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    Ok(())
}

#[test]
fn a_removed_device_does_not_stay_because_another_one_is_invited() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let (address, token) = computer.paired()?;
    let program = Program::connects(&address, &token)?;
    let _caller = computer.greets()?;
    program.is(&ComputerState::Connected)?;
    let _shown = computer.invites()?;
    let devices = computer.bridge.list_devices();
    let device = devices.first().ok_or("no device")?;
    assert!(computer.bridge.revoke_device(&device.id)?);
    until("the end", || program.events.is_closed().then_some(()))
}

#[test]
fn guests_never_use_up_the_connections_of_paired_devices() -> TestResult {
    let computer = Computer::new(NO_RELAY, None)?;
    let (address, token) = computer.paired()?;
    let invitation = Invitation::read(&computer.invites()?)?;
    let runtime = tokio::runtime::Runtime::new()?;
    let mut guests = Vec::new();
    while let Ok(line) = runtime.block_on(async {
        let line = Line::open(&creso_smart::Reach::invited(&invitation)?).await?;
        TestResult::Ok(line)
    }) {
        guests.push(line);
        assert!(guests.len() < 16, "there is no end");
    }
    let program = Program::connects(&address, &token)?;
    let _caller = computer.greets()?;
    program.is(&ComputerState::Connected)?;
    Ok(())
}

/// What the private file of the device has.
fn access_of(token: &Token) -> TestResult<Access> {
    Ok(Access::read(&file_of(token)?).ok_or("no access")?)
}

fn file_of(token: &Token) -> TestResult<String> {
    let folder = tempfile::tempdir()?;
    let store = ComputerStore::new(folder.path().join("list.json"), folder.path());
    store.keep_token("a1", token)?;
    let file = folder.path().join("computer-credentials/a1/token");
    Ok(std::fs::read_to_string(file)?)
}

#[test]
fn a_device_comes_back_after_the_computer_started_again_and_signs_out() -> TestResult {
    let mut computer = Computer::new(NO_RELAY, None)?;
    let (address, token) = computer.paired()?;
    computer.server = None;
    assert_eq!(computer.bridge.smart_status(), None);
    computer.start()?;
    until("the identity", || computer.bridge.smart_status())?;
    // Its port is another one, so only an invitation tells where it is without a relay.
    let invitation = Invitation::read(&computer.invites()?)?;
    let again = moved(&token, &invitation)?;
    let program = Program::connects(&address, &again)?;
    let _caller = computer.greets()?;
    program.is(&ComputerState::Connected)?;
    drop(program.line);
    assert!(sign_out(&address, &again));
    assert_eq!(computer.bridge.list_devices().len(), 0);
    Ok(())
}

/// The same access with the addresses of `invitation`, which has to be of the same computer.
fn moved(token: &Token, invitation: &Invitation) -> TestResult<Token> {
    let mut access: serde_json::Value = serde_json::from_str(&file_of(token)?)?;
    let before = access_of(token)?;
    assert_eq!(
        before.computer(),
        invitation.computer()?.to_string(),
        "the identity stays"
    );
    let addresses = serde_json::to_value(&invitation.addresses)?;
    *access.get_mut("addresses").ok_or("no addresses")? = addresses;
    Ok(Token::new(&access.to_string()).ok_or("no token")?)
}

#[test]
fn the_settings_hear_what_is_missing() -> TestResult {
    for relay in ["", "relay.example.com"] {
        let computer = Computer::new(relay, None)?;
        let status = until("the status", || computer.bridge.smart_status())?;
        assert_eq!(status.relay, SmartRelay::Invalid, "{relay:?}");
        computer.bridge.start_pairing()?;
        assert_eq!(computer.bridge.invitation(), None);
    }
    let broken = Computer::new(NO_RELAY, Some("not a key"))?;
    let status = until("the status", || broken.bridge.smart_status())?;
    assert!(matches!(status.relay, SmartRelay::Failed(_)), "{status:?}");
    Ok(())
}

#[test]
fn a_computer_with_an_address_says_which_way_it_is_reached() -> TestResult {
    let computer = Computer::new("", None)?;
    let address: Address = PairingLink::read(&format!("127.0.0.1:{}", computer.port))?.address;
    let code = computer.bridge.start_pairing()?.code;
    let token = pair(&address, &code, &visitor("Laptop"))?.token;
    let program = Program::connects(&address, &token)?;
    let _caller = computer.greets()?;
    assert_eq!(
        program.path()?,
        Some(Path::Address),
        "something here may pass it on"
    );
    drop(program.line);
    while next(&program.events).is_ok() {}
    Ok(())
}
