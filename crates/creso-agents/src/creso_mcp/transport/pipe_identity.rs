//! Names and access rules of the Windows named pipe endpoint, kept free of OS calls for tests.
//!
//! The pipe name carries the server's process id and a 128-bit random nonce:
//! `\\.\pipe\creso-mcp-<pid>-<seq>-<nonce>`. The bridge only sends its token after the pipe's
//! server process id matches the one in the name, and the pipe's DACL grants access to the
//! current user's SID alone.

/// Prefix of every CresoEdit MCP pipe name.
pub(super) const PIPE_PREFIX: &str = r"\\.\pipe\creso-mcp-";

/// Hex digits of the random nonce in a pipe name (128 bits).
pub(super) const NONCE_HEX_LEN: usize = 32;

/// Builds the pipe name for server process `pid`, listener number `seq`, and a hex `nonce`.
pub(super) fn pipe_name(pid: u32, seq: u64, nonce: &str) -> String {
    format!("{PIPE_PREFIX}{pid}-{seq}-{nonce}")
}

/// The server process id encoded in a CresoEdit pipe name, or `None` for any other name.
pub(super) fn pipe_server_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(PIPE_PREFIX)?;
    let mut parts = rest.split('-');
    let pid = parts.next()?.parse::<u32>().ok()?;
    parts.next()?.parse::<u64>().ok()?;
    let nonce = parts.next()?;
    let valid_nonce =
        nonce.len() == NONCE_HEX_LEN && nonce.bytes().all(|byte| byte.is_ascii_hexdigit());
    (valid_nonce && parts.next().is_none()).then_some(pid)
}

/// Security descriptor (SDDL) of the pipe: a protected DACL that grants full access to `sid`
/// only. No inherited entries, no Everyone or Anonymous read access, no other users.
pub(super) fn user_only_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// Reads the user SID from the output of `whoami /user /fo csv /nh`
/// (`"machine\user","S-1-5-21-…"`).
pub(super) fn parse_whoami_sid(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let field = line.rsplit(',').next()?.trim().trim_matches('"');
    is_sid(field).then(|| field.to_owned())
}

/// Whether `value` is a string SID such as `S-1-5-21-1-2-3-1001` (digits between single dashes).
fn is_sid(value: &str) -> bool {
    value.strip_prefix("S-1-").is_some_and(|rest| {
        let mut parts = rest.split('-');
        parts.clone().count() >= 2
            && parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "0123456789abcdef0123456789ABCDEF";

    #[test]
    fn pipe_name_round_trips_the_server_pid() {
        let name = pipe_name(4242, 7, NONCE);
        assert_eq!(name, format!(r"\\.\pipe\creso-mcp-4242-7-{NONCE}"));
        assert_eq!(pipe_server_pid(&name), Some(4242));
    }

    #[test]
    fn pipe_server_pid_rejects_foreign_or_malformed_names() {
        for name in [
            String::from(r"\\.\pipe\other-4242-7-0123"),
            String::from("/tmp/creso-mcp-1000/mcp-4242-1.sock"),
            format!(r"\\.\pipe\creso-mcp-x-7-{NONCE}"),
            format!(r"\\.\pipe\creso-mcp-4242-x-{NONCE}"),
            String::from(r"\\.\pipe\creso-mcp-4242-7-0123"),
            format!(r"\\.\pipe\creso-mcp-4242-7-{NONCE}-extra"),
            String::from(r"\\.\pipe\creso-mcp-4242-7-zz23456789abcdef0123456789abcdef"),
            format!(r"\\server\pipe\creso-mcp-4242-7-{NONCE}"),
        ] {
            assert_eq!(pipe_server_pid(&name), None, "{name}");
        }
    }

    #[test]
    fn sddl_grants_only_the_given_user() {
        assert_eq!(
            user_only_sddl("S-1-5-21-10-20-30-1001"),
            "D:P(A;;GA;;;S-1-5-21-10-20-30-1001)"
        );
    }

    #[test]
    fn whoami_output_yields_the_sid() {
        let output = "\r\n\"desktop-1\\benne\",\"S-1-5-21-111-222-333-1001\"\r\n";
        assert_eq!(
            parse_whoami_sid(output).as_deref(),
            Some("S-1-5-21-111-222-333-1001")
        );
    }

    #[test]
    fn whoami_output_without_a_valid_sid_is_rejected() {
        for output in [
            "",
            "\"desktop-1\\benne\"",
            "\"desktop-1\\benne\",\"S-1-\"",
            "\"desktop-1\\benne\",\"S-1-5--21\"",
            "\"desktop-1\\benne\",\"S-1-5-21-\"",
            "\"desktop-1\\benne\",\"S-1-5-21-1);(A;;GA;;;WD\"",
            "\"desktop-1\\benne\",\"X-1-5-21-1\"",
        ] {
            assert_eq!(parse_whoami_sid(output), None, "{output}");
        }
    }
}
