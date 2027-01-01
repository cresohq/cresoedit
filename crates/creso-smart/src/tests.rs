use std::net::SocketAddr;
use std::time::Duration;

use iroh::SecretKey;
use proptest::prelude::*;

use crate::ticket::expires_in;
use crate::{Access, Invitation, InvitationError, Path, RelayAddress, Ticket, classify_address};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn invitation(lasts: Duration) -> Result<Invitation, Box<dyn std::error::Error>> {
    let computer = SecretKey::generate();
    Ok(Invitation {
        ticket: Ticket::sign(&computer, None, expires_in(lasts)),
        relay: RelayAddress::read("https://relay.example.com")?,
        addresses: vec!["192.168.1.20:4000".parse()?, "[fd00::1]:4001".parse()?],
        code: "ABCD-EFGH-JKLM".into(),
    })
}

#[test]
fn an_invitation_comes_back_even_with_broken_lines() -> TestResult {
    let sent = invitation(Duration::from_mins(2))?;
    let text = sent.to_string();
    let (start, end) = text.split_at(60);
    for text in [text.clone(), format!("  {start}\r\n {end}\n")] {
        assert_eq!(Invitation::read(&text)?, sent);
    }
    assert!(!sent.is_over());
    assert!(!format!("{sent:?}").contains("ABCD"), "it is a secret");
    Ok(())
}

#[test]
fn an_invitation_ends_and_a_ticket_of_a_device_is_none() -> TestResult {
    let mut over = invitation(Duration::ZERO)?;
    let computer = SecretKey::generate();
    over.ticket = Ticket::sign(&computer, None, 1);
    assert!(Invitation::read(&over.to_string())?.is_over());
    over.ticket = Ticket::sign(&computer, Some(computer.public()), u32::MAX);
    assert_eq!(
        Invitation::read(&over.to_string()),
        Err(InvitationError::Damaged)
    );
    Ok(())
}

#[test]
fn only_a_plain_https_address_is_a_relay() {
    for (text, name) in [
        ("https://relay.example.com", Some("relay.example.com")),
        (
            " https://relay.example.com:8443/ ",
            Some("relay.example.com"),
        ),
        ("http://127.0.0.1:8787", Some("127.0.0.1")),
        ("http://relay.example.com", None),
        ("https://relay.example.com/path", None),
        ("https://relay.example.com/?token=1", None),
        ("https://user:secret@relay.example.com", None),
        ("relay.example.com", None),
        ("", None),
    ] {
        let read = RelayAddress::read(text).ok().map(|relay| relay.name());
        assert_eq!(read.as_deref(), name, "{text:?}");
    }
}

#[test]
fn a_path_is_only_local_in_a_network_this_computer_is_in() -> TestResult {
    let networks = [("192.168.1.5".parse()?, 24), ("2001:db8:1::5".parse()?, 64)];
    for (address, path) in [
        ("192.168.1.20", Path::Lan),
        ("::ffff:192.168.1.20", Path::Lan),
        ("127.0.0.1", Path::Lan),
        ("2001:db8:1::9", Path::Lan),
        // Private, but of another network, for example through a VPN.
        ("192.168.2.20", Path::Direct),
        ("10.8.0.2", Path::Direct),
        ("fd12::1", Path::Direct),
        ("2001:db8:2::9", Path::Internet),
        ("203.0.113.9", Path::Internet),
        ("100.64.0.1", Path::Tailscale),
        ("100.127.255.254", Path::Tailscale),
        ("100.128.0.1", Path::Internet),
        ("fd7a:115c:a1e0::1", Path::Tailscale),
    ] {
        assert_eq!(
            classify_address(address.parse()?, &networks),
            path,
            "{address}"
        );
    }
    Ok(())
}

#[test]
fn what_is_no_access_is_not_taken() {
    for text in [
        "",
        "{",
        "{}",
        r#"{"smart":1,"token":"a","secret":"00","relay":"","ticket":"","addresses":[]}"#,
    ] {
        assert!(Access::read(text).is_none(), "{text}");
    }
}

proptest! {
    /// It comes from a camera, a clipboard, or another program.
    #[test]
    fn a_changed_invitation_is_refused(at in 0_usize..133, bit in 0_u8..8, code in "[A-Z0-9-]{1,20}") {
        use base64::Engine as _;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let computer = SecretKey::from_bytes(&[7; 32]);
        let sent = Invitation {
            ticket: Ticket::sign(&computer, None, 2_000_000_000),
            relay: RelayAddress::read("https://relay.example.com")?,
            addresses: vec![SocketAddr::from(([10, 0, 0, 1], 1))],
            code,
        };
        let text = sent.to_string();
        prop_assert_eq!(Invitation::read(&text), Ok(sent));
        let (prefix, rest) = text.split_once('.').ok_or_else(|| TestCaseError::fail("no dot"))?;
        let mut bytes = URL_SAFE_NO_PAD.decode(rest)?;
        if let Some(byte) = bytes.get_mut(at) {
            *byte ^= 1 << bit;
        }
        let changed = format!("{prefix}.{}", URL_SAFE_NO_PAD.encode(bytes));
        prop_assert_eq!(Invitation::read(&changed), Err(InvitationError::Damaged));
    }

    #[test]
    fn nothing_unexpected_breaks_the_reader(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        use base64::Engine as _;
        let text = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let read = Invitation::read(&format!("CRESO-CONNECT-1.{text}"));
        prop_assert!(read.is_err());
    }
}
