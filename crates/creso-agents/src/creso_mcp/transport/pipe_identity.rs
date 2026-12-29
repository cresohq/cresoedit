//! Names and access rules of the Windows named pipe endpoint, kept free of OS calls for tests.
//!
//! The pipe name carries the server's process id and a 128-bit random nonce:
//! `\\.\pipe\creso-mcp-<pid>-<seq>-<nonce>`. The bridge only sends its token after the pipe's
//! server process id matches the one in the name, and the pipe's DACL grants access to the
//! current user's SID alone (`creso_core::windows_user`).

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
}
