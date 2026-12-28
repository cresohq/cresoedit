//! Native QR code drawing for Remote Companion pairing.

use creso_kit::{Bounds, Div, ParentElement, Styled, canvas, div, fill, point, px, rgb, size};
use creso_remote::QrMatrix;

/// Standard ISO/IEC 18004 QR quiet zone width in modules on every side.
const QR_QUIET_MODULES: usize = 4;

/// Target rendered QR card side length in logical pixels (including quiet zone).
const QR_TARGET_SIDE_PX: f32 = 216.0;

/// Horizontal run of consecutive dark QR modules inside one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DarkQrRun {
    pub(super) start_x: usize,
    pub(super) len: usize,
}

pub(super) fn qr_layout_metrics(qr_size: usize) -> (f32, f32) {
    let total_modules = qr_size.saturating_add(QR_QUIET_MODULES.saturating_mul(2));
    let total_units = f32::from(u16::try_from(total_modules).unwrap_or(u16::MAX)).max(1.0);
    // Exact integer module size avoids subpixel misalignment across rows.
    let module_px = (QR_TARGET_SIDE_PX / total_units).floor().clamp(3.0, 6.0);
    let side_px = module_px * total_units;
    (module_px, side_px)
}

pub(super) fn render_qr_matrix(qr: &QrMatrix) -> Div {
    let (module_px, side_px) = qr_layout_metrics(qr.size);
    let rows: Vec<Vec<DarkQrRun>> = qr
        .modules
        .iter()
        .map(|row| compress_dark_qr_runs(row))
        .collect();

    div()
        .w(px(side_px))
        .h(px(side_px))
        .flex_shrink_0()
        .rounded_sm()
        .overflow_hidden()
        .bg(rgb(0x00ff_ffff))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    window.paint_quad(fill(bounds, rgb(0x00ff_ffff)));
                    for (y, runs) in rows.iter().enumerate() {
                        let y_units = f32::from(
                            u16::try_from(y.saturating_add(QR_QUIET_MODULES)).unwrap_or(u16::MAX),
                        );
                        let top = bounds.origin.y + px(y_units * module_px);
                        for run in runs {
                            let x_units = f32::from(
                                u16::try_from(run.start_x.saturating_add(QR_QUIET_MODULES))
                                    .unwrap_or(u16::MAX),
                            );
                            let len_units = f32::from(u16::try_from(run.len).unwrap_or(u16::MAX));
                            let quad = Bounds::new(
                                point(bounds.origin.x + px(x_units * module_px), top),
                                size(px(len_units * module_px), px(module_px)),
                            );
                            window.paint_quad(fill(quad, rgb(0x0000_0000)));
                        }
                    }
                },
            )
            .w(px(side_px))
            .h(px(side_px)),
        )
}

pub(super) fn compress_dark_qr_runs(row: &[bool]) -> Vec<DarkQrRun> {
    let mut runs: Vec<DarkQrRun> = Vec::new();
    let mut x = 0_usize;
    while x < row.len() {
        if row.get(x).copied() == Some(true) {
            let start_x = x;
            while row.get(x).copied() == Some(true) {
                x = x.saturating_add(1);
            }
            runs.push(DarkQrRun {
                start_x,
                len: x.saturating_sub(start_x),
            });
        } else {
            x = x.saturating_add(1);
        }
    }
    runs
}
