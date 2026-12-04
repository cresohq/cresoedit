
use super::{
    DarkQrRun, compress_dark_qr_runs, format_device_activity, parse_remote_port, qr_layout_metrics,
};

#[test]
fn device_activity_formats_relative_timestamps() {
    let now = 1_700_000_000;
    assert_eq!(
        format_device_activity(now - 90_000, now - 10, now),
        "Last active just now · Added 1 day ago"
    );
    assert_eq!(
        format_device_activity(now - 7_200, now - 300, now),
        "Last active 5m ago · Added 2h ago"
    );
}

#[test]
fn qr_row_compression_extracts_dark_runs_with_exact_offsets() {
    assert_eq!(
        compress_dark_qr_runs(&[true, true, false, true, false, false, true]),
        vec![
            DarkQrRun { start_x: 0, len: 2 },
            DarkQrRun { start_x: 3, len: 1 },
            DarkQrRun { start_x: 6, len: 1 },
        ]
    );
}

#[test]
fn qr_layout_uses_integer_module_pixels_and_full_quiet_zone() {
    let (module_px, side_px) = qr_layout_metrics(33);
    assert_eq!(module_px.fract(), 0.0);
    assert!((3.0..=6.0).contains(&module_px));
    assert_eq!(side_px, module_px * 41.0);
}

#[test]
fn remote_port_validation_rejects_privileged_and_non_numeric() {
    assert_eq!(parse_remote_port("4789"), Ok(4789));
    assert!(parse_remote_port("80").is_err());
    assert!(parse_remote_port("abc").is_err());
}
