//! Local LAN address resolution, pairing URL formatting, and QR code matrix generation.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use qrcode::{Color, EcLevel, QrCode};

use crate::RemoteError;

/// Renderable boolean QR code grid (`true` = dark module, `false` = light module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    /// Width/height in modules (square grid).
    pub size: usize,
    /// Row-major grid of dark (`true`) and light (`false`) modules.
    pub modules: Vec<Vec<bool>>,
}

impl QrMatrix {
    /// Encodes `payload` into a square QR code matrix.
    ///
    /// # Errors
    ///
    /// Returns [`RemoteError::Qr`] if the payload cannot be encoded.
    pub fn encode(payload: &str) -> Result<Self, RemoteError> {
        let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)
            .map_err(|err| RemoteError::Qr(err.to_string()))?;
        let size = code.width();
        let mut modules = Vec::with_capacity(size);
        for y in 0..size {
            let mut row = Vec::with_capacity(size);
            for x in 0..size {
                row.push(code[(x, y)] == Color::Dark);
            }
            modules.push(row);
        }
        Ok(Self { size, modules })
    }
}

/// Best-effort detection of this host's primary LAN IPv4 address using a non-transmitting UDP
/// route lookup. Returns `None` if no non-loopback IPv4 interface is routed.
#[must_use]
pub fn detect_lan_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // UDP connect sets the kernel route without sending any packets on the wire.
    socket.connect(("1.1.1.1", 80)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Computes the recommended base URL for pairing by hand and by QR code.
///
/// Priority:
/// 1. Explicit `public_url` (e.g. `https://creso.example.com` behind nginx or Tailscale Serve)
/// 2. If `bind_addr` is `0.0.0.0` (LAN mode), uses detected LAN IPv4 (`http://<lan-ip>:<port>`)
/// 3. Otherwise uses `http://<bind_addr>:<port>`
#[must_use]
pub fn resolve_access_url(
    bind_addr: &str,
    port: u16,
    public_url: Option<&str>,
    detected_lan_ip: Option<Ipv4Addr>,
) -> String {
    if let Some(raw) = public_url.map(str::trim).filter(|s| !s.is_empty()) {
        return raw.trim_end_matches('/').to_owned();
    }

    let trimmed_bind = bind_addr.trim();
    if trimmed_bind == "0.0.0.0" || trimmed_bind == "::" {
        if let Some(ip) = detected_lan_ip {
            return format!("http://{ip}:{port}");
        }
        return format!("http://127.0.0.1:{port}");
    }

    if trimmed_bind.contains(':') && !trimmed_bind.starts_with('[') {
        format!("http://[{trimmed_bind}]:{port}")
    } else {
        format!("http://{trimmed_bind}:{port}")
    }
}

/// Builds a pairing URL containing a short-lived one-time pairing code.
#[must_use]
pub fn build_pairing_url(access_url: &str, pairing_code: &str) -> String {
    let base = access_url.trim_end_matches('/');
    format!("{base}/?pair={pairing_code}")
}

/// What a QR code for pairing has: the link, which every version of the phone app reads, and behind it the
/// invitation of Smart Connect for those that know it. No browser sends that part anywhere.
#[must_use]
pub fn build_pairing_qr_text(pairing_url: &str, invitation: Option<&str>) -> String {
    invitation.map_or_else(
        || pairing_url.to_owned(),
        |invitation| format!("{pairing_url}#{invitation}"),
    )
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{QrMatrix, build_pairing_url, resolve_access_url};

    #[test]
    fn public_url_takes_precedence_and_strips_trailing_slash() {
        let url = resolve_access_url(
            "127.0.0.1",
            4789,
            Some("https://creso.home.arpa/"),
            Some(Ipv4Addr::new(192, 168, 1, 20)),
        );
        assert_eq!(url, "https://creso.home.arpa");
    }

    #[test]
    fn lan_bind_uses_detected_lan_ipv4() {
        let url = resolve_access_url(
            "0.0.0.0",
            4789,
            None,
            Some(Ipv4Addr::new(192, 168, 178, 42)),
        );
        assert_eq!(url, "http://192.168.178.42:4789");
    }

    #[test]
    fn localhost_bind_stays_local_without_public_url() {
        let url = resolve_access_url(
            "127.0.0.1",
            4789,
            Some("   "),
            Some(Ipv4Addr::new(192, 168, 178, 42)),
        );
        assert_eq!(url, "http://127.0.0.1:4789");
    }

    #[test]
    fn pairing_url_and_qr_matrix_generate_cleanly() -> Result<(), Box<dyn std::error::Error>> {
        let url = build_pairing_url("https://creso.home.arpa/", "ABCD-1234-EFGH");
        assert_eq!(url, "https://creso.home.arpa/?pair=ABCD-1234-EFGH");

        let qr = QrMatrix::encode(&url)?;
        assert!(qr.size >= 21);
        assert_eq!(qr.modules.len(), qr.size);
        assert!(qr.modules.iter().all(|row| row.len() == qr.size));

        // Verify all three 7x7 QR finder patterns (top-left, top-right, bottom-left).
        let origins = [(0, 0), (qr.size - 7, 0), (0, qr.size - 7)];
        for (ox, oy) in origins {
            for dy in 0..7 {
                for dx in 0..7 {
                    let on_outer = dx == 0 || dx == 6 || dy == 0 || dy == 6;
                    let in_center = (2..=4).contains(&dx) && (2..=4).contains(&dy);
                    let expected_dark = on_outer || in_center;
                    let actual = qr
                        .modules
                        .get(oy + dy)
                        .and_then(|row| row.get(ox + dx))
                        .copied();
                    assert_eq!(
                        actual,
                        Some(expected_dark),
                        "finder mismatch at ({}, {}) for origin ({ox}, {oy})",
                        ox + dx,
                        oy + dy
                    );
                }
            }
        }
        Ok(())
    }
}
