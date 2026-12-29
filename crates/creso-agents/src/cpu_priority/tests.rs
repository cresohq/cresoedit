use super::*;

#[cfg(windows)]
#[test]
fn agents_start_without_a_console_and_below_normal_when_lowered() {
    assert_eq!(CpuPriority::Inherited.creation_flags(), 0x0800_0000);
    assert_eq!(CpuPriority::Lowered.creation_flags(), 0x0800_4000);
}

#[cfg(unix)]
#[test]
fn the_nice_value_is_relative_and_stays_in_range() {
    for (own, agent) in [(-5, 0), (0, 5), (10, 15), (16, 19), (19, 19)] {
        assert_eq!(lowered_nice(own), agent, "started with {own}");
    }
}

/// The nice value a program sees that an agent starts, with the setting `lowered`.
#[cfg(unix)]
fn nice_of_helper(lowered: bool) -> Result<i32, Box<dyn std::error::Error>> {
    use crate::protocol::jsonrpc::{IncomingRpc, JsonRpcProcess};

    set_lowered(lowered);
    let dir = tempfile::tempdir()?;
    // Waits for a line, as an agent does for its first request, and then starts a helper.
    let script = "read -r _; sh -c 'ps -o nice= -p $$ >&2'";
    let (process, incoming) = JsonRpcProcess::spawn(
        std::path::Path::new("/bin/sh"),
        &["-c", script],
        dir.path(),
        &[],
    )?;
    process.notify("start", &serde_json::json!({}))?;
    loop {
        match incoming.recv_blocking()? {
            IncomingRpc::StderrLine(line) => return Ok(line.trim().parse()?),
            IncomingRpc::Exited(code) => return Err(format!("ended with {code:?}").into()),
            _ => {}
        }
    }
}

#[cfg(unix)]
#[test]
fn programs_an_agent_starts_inherit_its_priority() -> Result<(), Box<dyn std::error::Error>> {
    let own = rustix::process::getpriority_process(None)?;
    let normal = nice_of_helper(false);
    let lowered = nice_of_helper(true);
    set_lowered(false);
    assert_eq!(normal?, own);
    assert_eq!(lowered?, lowered_nice(own));
    Ok(())
}

/// The agent runs on either way: a missing process group is no error for the caller.
#[cfg(unix)]
#[test]
fn an_agent_that_is_gone_or_invalid_is_no_failure() {
    assert_eq!(lower_group(0), Err(rustix::io::Errno::INVAL));
    assert_eq!(
        lower_group(i32::MAX.unsigned_abs()),
        Err(rustix::io::Errno::SRCH)
    );
    CpuPriority::Lowered.apply_to_group(i32::MAX.unsigned_abs());
}
