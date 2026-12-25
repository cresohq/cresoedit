use std::error::Error;

use crate::AppConfig;

use super::KeepAwakeMode::{self, Agents, AgentsAndRemote, Off};

#[test]
fn the_setting_is_saved_and_shared() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let config = AppConfig {
        keep_awake: Agents,
        ..AppConfig::default()
    };
    config.save_to(&path)?;
    assert_eq!(AppConfig::load(&path)?.keep_awake, Agents);
    assert!(
        config
            .render_shareable_toml()?
            .contains("keep_awake = \"agents\"")
    );
    let default = AppConfig::default().render_toml()?;
    assert!(default.contains("keep_awake = \"agents_and_remote\""));
    Ok(())
}

#[test]
fn off_never_keeps_awake_and_follows_nothing() {
    for (working, companion) in [(false, false), (true, false), (false, true), (true, true)] {
        assert!(!Off.keeps_awake(working, companion));
        assert!(!Off.follows_work(companion));
    }
}

#[test]
fn agents_ignores_the_companion() {
    for companion in [false, true] {
        assert!(Agents.keeps_awake(true, companion));
        assert!(!Agents.keeps_awake(false, companion));
        assert!(Agents.follows_work(companion));
    }
}

#[test]
fn the_default_also_stays_awake_for_the_companion() {
    assert_eq!(KeepAwakeMode::default(), AgentsAndRemote);
    assert!(AgentsAndRemote.keeps_awake(false, true));
    assert!(AgentsAndRemote.keeps_awake(true, false));
    assert!(!AgentsAndRemote.keeps_awake(false, false));
}

#[test]
fn work_is_only_followed_while_it_decides() {
    assert!(AgentsAndRemote.follows_work(false));
    assert!(!AgentsAndRemote.follows_work(true));
}
