use std::path::PathBuf;

use super::{DEFAULT_REMOTE_PORT, RemoteAccessConfig, RemoteBindMode};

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
