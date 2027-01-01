//! The paired devices in text.

use std::io::{self, Write};

use creso_remote::PairedDeviceInfo;

use crate::sanitize::sanitize_line;

/// The device the user means by its ID or its name.
pub(super) fn find<'a>(
    devices: &'a [PairedDeviceInfo],
    wanted: &str,
) -> Result<&'a PairedDeviceInfo, String> {
    let wanted = wanted.trim();
    if let Some(device) = devices.iter().find(|device| device.id == wanted) {
        return Ok(device);
    }
    let name = wanted.to_lowercase();
    let named: Vec<_> = devices
        .iter()
        .filter(|device| device.label.trim().to_lowercase() == name)
        .collect();
    match *named {
        [device] => Ok(device),
        [] => Err(format!(
            "no paired device is called “{}”. `cresocli remote status` lists them.",
            sanitize_line(wanted)
        )),
        _ => {
            let ids: Vec<&str> = named.iter().map(|device| device.id.as_str()).collect();
            Err(format!(
                "several devices are called “{}”. Use the ID of one: {}",
                sanitize_line(wanted),
                ids.join(", ")
            ))
        }
    }
}

pub(super) fn write_list(
    devices: &[PairedDeviceInfo],
    now: u64,
    out: &mut dyn Write,
) -> io::Result<()> {
    if devices.is_empty() {
        return writeln!(out, "Paired devices: none");
    }
    writeln!(out, "Paired devices:")?;
    for device in devices {
        writeln!(
            out,
            "  {}  (ID {})\n      last active {}, paired {}",
            sanitize_line(&device.label),
            sanitize_line(&device.id),
            ago(device.last_seen_at_secs, now),
            ago(device.created_at_secs, now)
        )?;
        if let Some(via) = &device.via {
            writeln!(
                out,
                "      connected automatically through {}",
                sanitize_line(via)
            )?;
        }
    }
    writeln!(out, "`cresocli remote revoke <device>` removes one.")
}

fn ago(at: u64, now: u64) -> String {
    let minutes = now.saturating_sub(at) / 60;
    let (count, unit) = match minutes {
        0 => return String::from("just now"),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, label: &str) -> PairedDeviceInfo {
        PairedDeviceInfo {
            id: id.into(),
            label: label.into(),
            created_at_secs: 1_000,
            last_seen_at_secs: 1_000 + 3 * 86_400,
            via: None,
            is_smart: false,
        }
    }

    #[test]
    fn a_device_is_found_by_its_id_or_its_only_name() {
        let devices = [
            device("a1", "Pixel"),
            device("b2", "iPad"),
            device("c3", "ipad"),
            device("ipad", "Old"),
        ];
        for (wanted, found) in [
            ("a1", Ok("a1")),
            (" pixel ", Ok("a1")),
            // An ID counts before a name.
            ("ipad", Ok("ipad")),
            ("iPad", Err("b2, c3")),
            ("Nokia", Err("no paired device")),
            ("a", Err("no paired device")),
        ] {
            match (find(&devices, wanted), found) {
                (Ok(device), Ok(id)) => assert_eq!(device.id, id, "{wanted}"),
                (Err(why), Err(part)) => assert!(why.contains(part), "{wanted}: {why}"),
                (got, _) => assert!(got.is_err() && found.is_err(), "{wanted}: {got:?}"),
            }
        }
    }

    #[test]
    fn the_list_names_ids_and_times_and_no_name_controls_the_terminal() -> io::Result<()> {
        let mut out = Vec::new();
        let now = 1_000 + 3 * 86_400 + 60;
        write_list(&[device("a1", "Pi\x1b[2Jxel")], now, &mut out)?;
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("(ID a1)") && !text.contains('\x1b'), "{text}");
        assert!(
            text.contains("last active 1 minute ago, paired 3 days ago"),
            "{text}"
        );
        Ok(())
    }
}
