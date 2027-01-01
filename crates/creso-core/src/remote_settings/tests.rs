use std::path::PathBuf;

use super::{DEFAULT_REMOTE_PORT, RemoteAccessConfig, RemoteBindMode, SMART_RELAY};

#[test]
fn defaults_are_disabled_and_lan_ready() {
    let cfg = RemoteAccessConfig::default();
    assert!(!cfg.enabled);
    assert_eq!(cfg.bind_mode, RemoteBindMode::Lan);
    assert_eq!(cfg.bind_mode.bind_addr(), "0.0.0.0");
    assert_eq!(cfg.port, DEFAULT_REMOTE_PORT);
    assert!(cfg.allow_approvals);
    assert_eq!(cfg.normalized_public_url(), None);
    assert_eq!(cfg.pinned_projects, Vec::<PathBuf>::new());
}

#[test]
fn public_url_normalization_accepts_http_and_https_only() {
    let mut cfg = RemoteAccessConfig {
        public_url: String::from("  https://creso.home.arpa/  "),
        ..RemoteAccessConfig::default()
    };
    assert_eq!(
        cfg.normalized_public_url().as_deref(),
        Some("https://creso.home.arpa")
    );

    cfg.public_url = String::from("javascript:alert(1)");
    assert_eq!(cfg.normalized_public_url(), None);

    cfg.port = 80;
    cfg.sanitize();
    assert_eq!(cfg.port, DEFAULT_REMOTE_PORT);
}

#[test]
fn round_trips_via_toml() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = RemoteAccessConfig {
        connect_devices: true,
        enabled: true,
        stay_reachable: true,
        bind_mode: RemoteBindMode::Localhost,
        port: 5123,
        public_url: String::from("https://creso.example.com"),
        allow_approvals: false,
        pinned_projects: vec![
            PathBuf::from("/tmp/project-alpha"),
            PathBuf::from("/tmp/project-beta"),
        ],
        smart_connect: Some(false),
        smart_connect_relay: String::from("https://relay.example.com"),
    };
    let encoded = toml::to_string(&cfg)?;
    let decoded: RemoteAccessConfig = toml::from_str(&encoded)?;
    assert_eq!(decoded, cfg);
    Ok(())
}

#[test]
fn legacy_toml_without_pinned_projects_defaults_empty() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"
enabled = true
bind_mode = "lan"
port = 4789
public_url = ""
allow_approvals = true
"#;
    let decoded: RemoteAccessConfig = toml::from_str(raw)?;
    assert!(decoded.enabled);
    assert_eq!(decoded.pinned_projects, Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn a_config_with_the_settings_of_the_old_live_loads() -> Result<(), Box<dyn std::error::Error>> {
    let raw = r#"
font_size = 15.0

[remote]
enabled = true
port = 5123
live_project_changes = true
live_projects_folder = "/tmp/projects"
"#;
    let config: crate::AppConfig = toml::from_str(raw)?;
    assert!(config.remote.enabled);
    assert_eq!(config.remote.port, 5123);
    let saved = toml::to_string(&config)?;
    assert!(!saved.contains("live_project"), "{saved}");
    Ok(())
}

#[test]
fn only_new_setups_start_with_automatic_connections() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("config.toml");
    let connects = |raw: Option<&str>| -> Result<bool, Box<dyn std::error::Error>> {
        if let Some(raw) = raw {
            std::fs::write(&path, raw)?;
        }
        let loaded = crate::AppConfig::load_checked(&path)?;
        Ok(loaded.config.remote.connect_devices)
    };
    assert!(connects(None)?, "a new setup");
    for (raw, expected) in [
        ("", false),
        ("[remote]\nenabled = true\n", false),
        ("[remote]\nport = \"x\"\n", false),
        ("[remote]\nconnect_devices = true\n", true),
        ("[remote]\nconnect_devices = false\n", false),
    ] {
        assert_eq!(connects(Some(raw))?, expected, "{raw:?}");
    }
    std::fs::write(&path, "no settings [")?;
    let reset = crate::AppConfig::load_or_default(&path).config;
    assert!(!reset.remote.connect_devices, "an unusable file");
    let mut config = crate::AppConfig::default();
    config.remote.connect_devices = false;
    assert!(
        !connects(Some(&toml::to_string(&config)?))?,
        "an unchecked box"
    );

    std::fs::remove_file(&path)?;
    assert!(crate::turn_remote_access(&path, true)?.connect_devices);
    assert!(connects(None)?, "a new setup in the terminal");
    Ok(())
}

#[test]
fn pinned_project_helpers_deduplicate_and_remove() {
    let mut cfg = RemoteAccessConfig::default();
    let p1 = PathBuf::from("/nonexistent/creso-alpha");
    let p2 = PathBuf::from("/nonexistent/creso-beta");

    assert!(!cfg.add_pinned_project(&PathBuf::new()));
    assert!(cfg.add_pinned_project(&p1));
    assert!(!cfg.add_pinned_project(&p1));
    assert!(cfg.add_pinned_project(&p2));
    assert!(cfg.is_project_pinned(&p1));
    assert!(cfg.is_project_pinned(&p2));
    assert_eq!(cfg.pinned_projects, vec![p1.clone(), p2.clone()]);

    assert!(cfg.remove_pinned_project(&p1));
    assert!(!cfg.remove_pinned_project(&p1));
    assert!(!cfg.is_project_pinned(&p1));
    assert_eq!(cfg.pinned_projects, vec![p2]);
}

#[test]
fn sanitize_drops_empty_and_duplicate_pinned_projects() {
    let mut cfg = RemoteAccessConfig {
        pinned_projects: vec![
            PathBuf::new(),
            PathBuf::from("/nonexistent/a"),
            PathBuf::from("/nonexistent/b"),
            PathBuf::from("/nonexistent/a"),
        ],
        ..RemoteAccessConfig::default()
    };
    cfg.sanitize();
    assert_eq!(
        cfg.pinned_projects,
        vec![
            PathBuf::from("/nonexistent/a"),
            PathBuf::from("/nonexistent/b"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn sanitize_and_lookups_keep_stored_paths_without_resolving_them()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let real = dir.path().join("real");
    let link = dir.path().join("link");
    std::fs::create_dir(&real)?;
    std::os::unix::fs::symlink(&real, &link)?;

    let mut cfg = RemoteAccessConfig {
        pinned_projects: vec![link.clone(), link.clone()],
        ..RemoteAccessConfig::default()
    };
    cfg.sanitize();
    // Config load/save does not touch the disk: the symlink stays as written.
    assert_eq!(cfg.pinned_projects, vec![link.clone()]);
    assert!(cfg.is_project_pinned(&link));
    assert!(!cfg.is_project_pinned(&real));

    // Pinning resolves the new path once, so the stored entry is canonical.
    let mut pinned = RemoteAccessConfig::default();
    assert!(pinned.add_pinned_project(&link));
    let canonical = real.canonicalize()?;
    assert_eq!(pinned.pinned_projects, vec![canonical.clone()]);
    assert!(!pinned.add_pinned_project(&link));
    assert!(pinned.remove_pinned_project(&canonical));
    Ok(())
}

#[test]
fn smart_connect_uses_no_relay_where_the_user_chose_the_way() {
    let on = RemoteAccessConfig {
        smart_connect: Some(true),
        smart_connect_relay: String::from(" https://relay.example.com "),
        ..RemoteAccessConfig::default()
    };
    let cases = [
        ("on", on.clone(), Some("https://relay.example.com")),
        (
            "no relay of their own",
            RemoteAccessConfig {
                smart_connect_relay: String::from(" "),
                ..on.clone()
            },
            Some(SMART_RELAY),
        ),
        (
            "never chosen",
            RemoteAccessConfig {
                smart_connect: None,
                ..on.clone()
            },
            None,
        ),
        (
            "localhost only",
            RemoteAccessConfig {
                bind_mode: RemoteBindMode::Localhost,
                ..on.clone()
            },
            None,
        ),
        (
            "public URL",
            RemoteAccessConfig {
                public_url: String::from("https://creso.example.com"),
                ..on
            },
            None,
        ),
    ];
    for (name, config, relay) in cases {
        assert_eq!(config.smart_relay(), relay, "{name}");
    }
}
