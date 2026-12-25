use std::error::Error;
use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::{PowerSource, read_power_source, sleeps};

fn supply(dir: &Path, name: &str, files: &[(&str, &str)]) -> std::io::Result<()> {
    let supply = dir.join(name);
    fs::create_dir(&supply)?;
    for (file, value) in files {
        fs::write(supply.join(file), format!("{value}\n"))?;
    }
    Ok(())
}

#[test]
fn a_desktop_computer_has_no_battery() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    assert_eq!(
        read_power_source(&dir.path().join("missing"))?,
        PowerSource::NoBattery
    );
    supply(
        dir.path(),
        "hidpp_battery_0",
        &[
            ("type", "Battery"),
            ("scope", "Device"),
            ("status", "Discharging"),
        ],
    )?;
    assert_eq!(read_power_source(dir.path())?, PowerSource::NoBattery);
    Ok(())
}

#[test]
fn the_charger_decides_when_there_is_one() -> Result<(), Box<dyn Error>> {
    for (online, status, expected) in [
        ("1", "Charging", PowerSource::External),
        ("1", "Discharging", PowerSource::External),
        ("0", "Discharging", PowerSource::Battery),
        ("0", "Not charging", PowerSource::Battery),
    ] {
        let dir = tempdir()?;
        supply(dir.path(), "AC", &[("type", "Mains"), ("online", online)])?;
        supply(
            dir.path(),
            "BAT0",
            &[("type", "Battery"), ("status", status)],
        )?;
        assert_eq!(
            read_power_source(dir.path())?,
            expected,
            "online {online}, {status}"
        );
    }
    Ok(())
}

#[test]
fn without_a_charger_entry_the_battery_decides() -> Result<(), Box<dyn Error>> {
    for (status, expected) in [
        ("Discharging", PowerSource::Battery),
        ("Full", PowerSource::External),
    ] {
        let dir = tempdir()?;
        supply(
            dir.path(),
            "BAT0",
            &[("type", "Battery"), ("status", status)],
        )?;
        assert_eq!(read_power_source(dir.path())?, expected, "{status}");
    }
    Ok(())
}

#[test]
fn the_lock_is_only_for_a_logind_that_suspends() {
    assert!(sleeps("suspend"));
    assert!(sleeps("suspend-then-hibernate"));
    assert!(!sleeps("ignore"));
    assert!(!sleeps("lock"));
}
