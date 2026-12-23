use std::error::Error;

use super::{ApiKey, CredentialStore, turn_error};
use crate::{AgentError, ProviderId};

const KEY: &str = "sk-ant-api03-secret-value";

#[test]
fn debug_never_shows_the_key() -> Result<(), AgentError> {
    let key = ApiKey::new(KEY)?;
    assert_eq!(format!("{key:?}"), "ApiKey(…)");
    assert!(!format!("{:?}", Some(&key)).contains("secret"));
    Ok(())
}

#[test]
fn rejects_empty_and_multi_line_keys_and_trims() -> Result<(), AgentError> {
    assert!(matches!(ApiKey::new("  "), Err(AgentError::InvalidApiKey)));
    assert!(matches!(
        ApiKey::new("sk-ant\nsecond"),
        Err(AgentError::InvalidApiKey)
    ));
    assert!(ApiKey::new(&"k".repeat(2000)).is_err());
    assert_eq!(ApiKey::new(&format!("  {KEY}\n"))?.expose(), KEY);
    Ok(())
}

#[test]
fn stores_reads_and_clears_the_key() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = CredentialStore::new(dir.path());
    assert!(!store.is_set(ProviderId::Claude)?);
    store.store(ProviderId::Claude, &ApiKey::new("first")?)?;
    store.store(ProviderId::Claude, &ApiKey::new(KEY)?)?;
    assert_eq!(store.read(ProviderId::Claude)?, Some(ApiKey::new(KEY)?));
    assert!(store.is_set(ProviderId::Claude)?);
    let file = dir.path().join("agent-credentials/claude/api-key");
    assert_eq!(std::fs::read_to_string(&file)?, KEY);
    store.clear(ProviderId::Claude)?;
    store.clear(ProviderId::Claude)?;
    assert_eq!(store.read(ProviderId::Claude)?, None);
    Ok(())
}

#[cfg(unix)]
#[test]
fn key_file_is_readable_by_the_user_only() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    CredentialStore::new(dir.path()).store(ProviderId::Claude, &ApiKey::new(KEY)?)?;
    let folder = dir.path().join("agent-credentials/claude");
    let mode = |path: &std::path::Path| -> std::io::Result<u32> {
        Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
    };
    assert_eq!(mode(&folder)?, 0o700);
    assert_eq!(mode(&folder.join("api-key"))?, 0o600);
    Ok(())
}

#[test]
fn an_unreadable_key_file_is_an_error_not_a_missing_key() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("agent-credentials/claude");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("api-key"), "first\nsecond")?;
    let store = CredentialStore::new(dir.path());
    let err = store
        .read(ProviderId::Claude)
        .err()
        .ok_or("expected an error")?;
    assert!(err.to_string().contains("set it again"), "{err}");
    store.clear(ProviderId::Claude)?;
    assert!(!store.is_set(ProviderId::Claude)?);
    Ok(())
}

#[test]
fn providers_without_api_keys_are_refused() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = CredentialStore::new(dir.path());
    assert!(matches!(
        store.store(ProviderId::Codex, &ApiKey::new(KEY)?),
        Err(AgentError::Unsupported(_))
    ));
    assert!(store.read(ProviderId::Cursor).is_err());
    Ok(())
}

#[test]
fn rejected_keys_get_a_clear_error_only_when_the_key_was_sent() {
    let claude = ProviderId::Claude;
    for raw in [
        "Authentication required",
        "Invalid API key · Fix external API key",
        r#"401 {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        "Your credit balance is too low to access the Anthropic API",
    ] {
        assert!(
            matches!(
                turn_error(true, claude, raw.to_owned()),
                AgentError::RejectedApiKey(ProviderId::Claude)
            ),
            "{raw}"
        );
        assert!(matches!(
            turn_error(false, claude, raw.to_owned()),
            AgentError::Protocol(_)
        ));
    }
    assert!(matches!(
        turn_error(true, claude, String::from("Internal error")),
        AgentError::Protocol(message) if message == "Internal error"
    ));
}

#[test]
fn server_keys_live_in_their_own_private_files() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = CredentialStore::new(dir.path());
    assert_eq!(store.read_server("lm-studio")?, None);
    store.store_server("lm-studio", &ApiKey::new(KEY)?)?;
    assert_eq!(store.read_server("lm-studio")?, Some(ApiKey::new(KEY)?));
    assert_eq!(store.read_server("other")?, None);
    let file = dir
        .path()
        .join("agent-credentials/server-lm-studio/api-key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file)?.permissions().mode() & 0o777,
            0o600
        );
    }
    std::fs::write(&file, "a\nb")?;
    assert!(store.read_server("lm-studio").is_err());
    store.clear_server("lm-studio")?;
    store.clear_server("lm-studio")?;
    assert!(!file.exists());
    for id in ["", "..", "a/b", "../claude"] {
        assert!(store.read_server(id).is_err(), "{id}");
        assert!(store.store_server(id, &ApiKey::new(KEY)?).is_err(), "{id}");
    }
    Ok(())
}
