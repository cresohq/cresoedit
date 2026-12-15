use super::*;

fn count() -> Event {
    Event::Command {
        id: "count".into(),
        selection: None,
        target: None,
        item: None,
        file: None,
    }
}

#[test]
fn round_trip_and_reject_wrong_version_before_dispatch() -> io::Result<()> {
    let mut request = Envelope::new(count());
    let mut output = Vec::new();
    dispatch(
        serde_json::to_vec(&request)?.as_slice(),
        &mut output,
        |event, settings| {
            assert!(settings.is_empty());
            assert!(matches!(event, Event::Command { id, selection: None, .. } if id == "count"));
            Effect::Status { label: "42".into() }
        },
    )?;
    let result: Envelope<Effect> = serde_json::from_slice(&output)?;
    assert_eq!(result.api_version, VERSION);
    assert!(matches!(result.payload, Effect::Status { label } if label == "42"));
    request.api_version += 1;
    let mut called = false;
    assert!(
        dispatch(
            serde_json::to_vec(&request)?.as_slice(),
            &mut output,
            |_, _| {
                called = true;
                Effect::None
            }
        )
        .is_err()
    );
    assert!(!called);
    Ok(())
}

#[test]
fn settings_reach_the_handler_and_are_omitted_when_empty() -> io::Result<()> {
    let plain = serde_json::to_string(&Envelope::new(count()))?;
    assert!(!plain.contains("settings"));
    let mut settings = Settings::default();
    settings.insert("limit", serde_json::json!(3));
    let request = Envelope::with_settings(count(), settings);
    let mut output = Vec::new();
    dispatch(
        serde_json::to_vec(&request)?.as_slice(),
        &mut output,
        |_, settings| {
            assert_eq!(settings.number("limit"), Some(3.0));
            Effect::None
        },
    )?;
    let reply = String::from_utf8_lossy(&output).into_owned();
    assert!(!reply.contains("settings"));
    Ok(())
}

#[test]
fn secrets_are_optional_on_the_wire_and_hidden_in_debug() -> serde_json::Result<()> {
    let list = || protocol::Action::List {
        parent: None,
        query: String::new(),
        page: 1,
    };
    let plain = serde_json::to_string(&Event::Documents {
        action: list(),
        secret: None,
    })?;
    assert!(!plain.contains("secret"));
    let event = Event::Documents {
        action: list(),
        secret: Some(Secret::new("token-123".into())),
    };
    assert!(!format!("{event:?}").contains("token-123"));
    let decoded: Event = serde_json::from_str(&serde_json::to_string(&event)?)?;
    assert!(matches!(
        decoded,
        Event::Documents { secret: Some(secret), .. } if secret.expose() == "token-123"
    ));
    // Events from hosts without the field still decode.
    let old: Event = serde_json::from_str(&plain)?;
    assert!(matches!(old, Event::Documents { secret: None, .. }));
    Ok(())
}

#[test]
fn only_a_hello_line_starts_a_session() -> io::Result<()> {
    assert!(is_hello(br#"{"type":"hello","api_version":1}"#));
    assert!(!is_hello(b"{\n"));
    assert!(!is_hello(b""));
    assert!(!is_hello(&serde_json::to_vec(&Envelope::new(count()))?));
    let mut output = Vec::new();
    let request = serde_json::to_vec_pretty(&Envelope::new(count()))?;
    run_or_serve_io(
        io::Cursor::new(request),
        &mut output,
        |_, _| Effect::None,
        &[],
        Quiet,
    )?;
    assert!(serde_json::from_slice::<Envelope<Effect>>(&output).is_ok());
    Ok(())
}

struct Quiet;

impl session::Service for Quiet {
    fn call(&mut self, _: &mut session::Context<'_>, _: session::Incoming) -> session::Reply {
        session::Reply::Cancelled
    }
}
