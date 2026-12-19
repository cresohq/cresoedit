use std::error::Error;
use std::fs;
use std::path::Path;

use proptest::prelude::*;

use super::{ConfigFileSync, DiskCheck, WriteOutcome, merge_three_way};
use crate::config::{AppConfig, ConfigNotice};

type TestResult = Result<(), Box<dyn Error>>;

fn config_with(tab_size: usize, font_size: f32) -> AppConfig {
    AppConfig {
        font_size,
        tab_size,
        ..AppConfig::default()
    }
}

/// Rewrites `path` like another program: replaces `from` with `to` in place.
fn edit_externally(path: &Path, from: &str, to: &str) -> TestResult {
    let raw = fs::read_to_string(path)?;
    assert!(raw.contains(from), "{from} not in config.toml");
    // Some file systems keep the modification time for writes within one tick.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(path, raw.replace(from, to))?;
    Ok(())
}

#[test]
fn merge_keeps_both_sides_changes() {
    let base = AppConfig::default();
    let ours = AppConfig {
        font_size: 18.0,
        ..base.clone()
    };
    let theirs = AppConfig {
        tab_size: 2,
        ..base.clone()
    };
    let merged = merge_three_way(&base, &ours, &theirs);
    assert_eq!(merged, config_with(2, 18.0));
}

#[test]
fn merge_prefers_ours_on_conflict() {
    let base = AppConfig::default();
    let merged = merge_three_way(
        &base,
        &config_with(8, base.font_size),
        &config_with(2, 20.0),
    );
    assert_eq!(merged, config_with(8, 20.0));
}

#[test]
fn merge_combines_nested_tables_key_by_key() {
    let base = AppConfig::default();
    let mut ours = base.clone();
    ours.git.inline_blame = !base.git.inline_blame;
    ours.keybindings
        .insert("quick_open".to_owned(), vec!["cmd-t".to_owned()]);
    let mut theirs = base.clone();
    theirs.git.allow_force_push = !base.git.allow_force_push;
    theirs.keybindings.insert(
        "zoom_in".to_owned(),
        vec!["cmd-=".to_owned(), "cmd-+".to_owned()],
    );

    let merged = merge_three_way(&base, &ours, &theirs);
    assert_eq!(merged.git.inline_blame, ours.git.inline_blame);
    assert_eq!(merged.git.allow_force_push, theirs.git.allow_force_push);
    assert_eq!(merged.keybindings.len(), 2);
    assert_eq!(
        merged.keybindings.get("zoom_in"),
        theirs.keybindings.get("zoom_in")
    );
}

#[test]
fn merge_takes_a_removal_from_theirs() {
    let mut base = AppConfig::default();
    base.keybindings
        .insert("quick_open".to_owned(), vec!["cmd-t".to_owned()]);
    let ours = AppConfig {
        tab_size: 8,
        ..base.clone()
    };
    let mut theirs = base.clone();
    theirs.keybindings.clear();
    let merged = merge_three_way(&base, &ours, &theirs);
    assert!(merged.keybindings.is_empty());
    assert_eq!(merged.tab_size, 8);
}

proptest! {
    #[test]
    fn merge_matches_each_side_where_only_it_changed(
        ours_tab in prop::option::of(1usize..16),
        theirs_font in prop::option::of(10u8..28),
        ours_wrap in any::<bool>(),
        theirs_wrap in any::<bool>(),
    ) {
        let base = AppConfig::default();
        let mut ours = base.clone();
        let mut theirs = base.clone();
        if let Some(tab) = ours_tab {
            ours.tab_size = tab;
        }
        if let Some(font) = theirs_font {
            theirs.font_size = f32::from(font);
        }
        ours.soft_wrap = ours_wrap;
        theirs.soft_wrap = theirs_wrap;

        let merged = merge_three_way(&base, &ours, &theirs);
        prop_assert_eq!(merged.tab_size, ours.tab_size);
        prop_assert_eq!(merged.font_size.to_bits(), theirs.font_size.to_bits());
        let wrap = if ours_wrap == base.soft_wrap { theirs_wrap } else { ours_wrap };
        prop_assert_eq!(merged.soft_wrap, wrap);
        prop_assert_eq!(merge_three_way(&base, &base, &theirs), theirs);
        prop_assert_eq!(merge_three_way(&base, &ours, &base), ours);
    }
}

#[test]
fn own_writes_are_not_reported_as_changes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);

    assert_eq!(sync.write(&config_with(4, 14.0))?, WriteOutcome::Saved);
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    assert_eq!(sync.write(&config_with(6, 14.0))?, WriteOutcome::Saved);
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    assert_eq!(AppConfig::load(&path)?.tab_size, 6);
    Ok(())
}

#[test]
fn external_edit_is_reported_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;

    edit_externally(&path, "tab_size = 4", "tab_size = 2")?;
    let DiskCheck::Changed(change) = sync.check_disk() else {
        return Err("external edit not reported".into());
    };
    assert_eq!(change.previous.tab_size, 4);
    assert_eq!(change.loaded.config.tab_size, 2);
    assert_eq!(change.loaded.notice, None);
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    Ok(())
}

#[test]
fn write_keeps_an_external_edit_not_yet_seen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;

    edit_externally(&path, "tab_size = 4", "tab_size = 2")?;
    // The app changes the font size without having read the edit yet.
    let WriteOutcome::Merged(change) = sync.write(&config_with(4, 16.0))? else {
        return Err("merged write not reported".into());
    };
    assert_eq!(change.previous, config_with(4, 16.0).normalized());
    assert_eq!(change.loaded.config.tab_size, 2);
    assert_eq!(change.loaded.config.font_size.to_bits(), 16.0_f32.to_bits());
    let saved = AppConfig::load(&path)?;
    assert_eq!(
        (saved.tab_size, saved.font_size.to_bits()),
        (2, 16.0_f32.to_bits())
    );
    // The merged write is CresoEdit's own: no reload follows.
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    Ok(())
}

#[test]
fn invalid_external_edit_keeps_the_settings_and_reports_once() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;

    edit_externally(&path, "tab_size = 4", "tab_size = = 4")?;
    let DiskCheck::NotApplied(notice) = sync.check_disk() else {
        return Err("invalid file not reported".into());
    };
    assert!(matches!(notice, ConfigNotice::NotApplied { .. }));
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);

    // Fixing the file applies it.
    edit_externally(&path, "tab_size = = 4", "tab_size = 3")?;
    let DiskCheck::Changed(change) = sync.check_disk() else {
        return Err("fixed file not reported".into());
    };
    assert_eq!(change.previous.tab_size, 4);
    assert_eq!(change.loaded.config.tab_size, 3);
    Ok(())
}

#[test]
fn invalid_value_is_applied_with_its_notice() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;

    edit_externally(&path, "tab_size = 4", "tab_size = \"wide\"")?;
    let DiskCheck::Changed(change) = sync.check_disk() else {
        return Err("edit with an invalid value not reported".into());
    };
    assert!(matches!(
        change.loaded.notice,
        Some(ConfigNotice::IgnoredKeys(ref keys)) if keys == &["tab_size".to_owned()]
    ));
    Ok(())
}

#[test]
fn missing_file_is_not_a_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut sync =
        ConfigFileSync::new(dir.path().join("config.toml"), &AppConfig::default(), false);
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    Ok(())
}

#[test]
fn write_after_an_invalid_external_edit_keeps_the_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;

    edit_externally(&path, "tab_size = 4", "tab_size = = 2")?;
    let broken = fs::read_to_string(&path)?;
    // The app saves before the file event was checked: the notice comes from the save.
    let WriteOutcome::HeldBack(Some(ConfigNotice::NotApplied { .. })) =
        sync.write(&config_with(4, 16.0))?
    else {
        return Err("invalid file not held back with a notice".into());
    };
    assert_eq!(fs::read_to_string(&path)?, broken);
    // Reported once: neither the next save nor the file event repeat it.
    assert_eq!(
        sync.write(&config_with(4, 18.0))?,
        WriteOutcome::HeldBack(None)
    );
    assert_eq!(sync.check_disk(), DiskCheck::Unchanged);
    assert_eq!(fs::read_to_string(&path)?, broken);
    Ok(())
}

#[test]
fn fixing_the_file_then_applies_the_pending_write() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;
    edit_externally(&path, "tab_size = 4", "tab_size = = 2")?;
    sync.write(&config_with(4, 16.0))?;

    edit_externally(&path, "tab_size = = 2", "tab_size = 2")?;
    let DiskCheck::Changed(change) = sync.check_disk() else {
        return Err("fixed file not reported".into());
    };
    // The app merges the change with its held-back settings and saves them.
    let merged = merge_three_way(
        &change.previous,
        &config_with(4, 16.0),
        &change.loaded.config,
    );
    assert_eq!(sync.write(&merged)?, WriteOutcome::Saved);
    let saved = AppConfig::load(&path)?;
    assert_eq!(
        (saved.tab_size, saved.font_size.to_bits()),
        (2, 16.0_f32.to_bits())
    );
    Ok(())
}

#[test]
fn unreadable_file_backed_up_at_launch_is_replaced() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(&path, "not = = toml")?;
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), true);
    assert_eq!(sync.write(&config_with(4, 14.0))?, WriteOutcome::Saved);
    assert_eq!(AppConfig::load(&path)?.tab_size, 4);
    Ok(())
}

#[test]
fn save_reports_ignored_values_of_an_unseen_edit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    let mut sync = ConfigFileSync::new(path.clone(), &AppConfig::default(), false);
    sync.write(&config_with(4, 14.0))?;
    edit_externally(&path, "tab_size = 4", "tab_size = \"wide\"")?;
    let WriteOutcome::Merged(change) = sync.write(&config_with(4, 16.0))? else {
        return Err("ignored value not reported by the save".into());
    };
    assert!(matches!(
        change.loaded.notice,
        Some(ConfigNotice::IgnoredKeys(_))
    ));
    Ok(())
}
