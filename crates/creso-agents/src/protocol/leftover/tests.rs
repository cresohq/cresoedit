use super::*;

#[test]
fn reads_group_and_session_after_the_command_name() {
    let stat = "4242 (node) S 2003 4100 1046973 0 -1 4194560 120";
    assert_eq!(parse_stat_group_session(stat), Some((4100, 1_046_973)));
    let tricky = "77 (a) b (c) R 1 77 70 0";
    assert_eq!(parse_stat_group_session(tricky), Some((77, 70)));
    assert_eq!(parse_stat_group_session("garbage"), None);
    assert_eq!(parse_stat_group_session("1 (x) S 1"), None);
}

#[cfg(unix)]
mod processes {
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use super::*;
    use crate::test_support::{KillOnDrop, process_is_running, wait_until_gone};

    /// A group leader that started a helper of its own, like an agent: returns both.
    fn spawn_agent_with_helper() -> Result<(Child, u32), Box<dyn std::error::Error>> {
        let mut agent = Command::new("/bin/sh")
            .args(["-c", "sleep 600 & echo $!; exec sleep 600"])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let stdout = agent.stdout.take().ok_or("no stdout")?;
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line)?;
        Ok((agent, line.trim().parse()?))
    }

    #[test]
    fn quitting_kills_helpers_of_a_parked_agent() -> Result<(), Box<dyn std::error::Error>> {
        let (mut agent, helper) = spawn_agent_with_helper()?;
        let _cleanup = KillOnDrop(helper);
        let group = agent.id();
        // Parking kills and reaps only the agent.
        agent.kill()?;
        agent.wait()?;
        assert!(process_is_running(helper));

        let mut leftovers = LeftoverGroups::default();
        leftovers.remember([group, group]);
        assert_eq!(leftovers.len(), 1);
        leftovers.kill_all();
        assert!(
            wait_until_gone(helper, Duration::from_secs(10)),
            "the helper survived quitting"
        );
        assert_eq!(leftovers.len(), 0);
        Ok(())
    }

    #[test]
    fn empty_groups_are_forgotten() -> Result<(), Box<dyn std::error::Error>> {
        let mut ended = Command::new("/bin/sleep")
            .arg("600")
            .process_group(0)
            .spawn()?;
        let group = ended.id();
        ended.kill()?;
        ended.wait()?;
        let mut leftovers = LeftoverGroups::default();
        leftovers.remember([group]);
        assert_eq!(leftovers.len(), 0);
        Ok(())
    }

    #[test]
    fn a_group_whose_leader_id_is_running_again_is_left_alone()
    -> Result<(), Box<dyn std::error::Error>> {
        // Stands in for an unrelated process that got the reaped leader's id.
        let mut leader = Command::new("/bin/sleep")
            .arg("600")
            .process_group(0)
            .spawn()?;
        let _cleanup = KillOnDrop(leader.id());
        let mut leftovers = LeftoverGroups::default();
        leftovers.remember([leader.id()]);
        leftovers.kill_all();
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            leader.try_wait()?.is_none(),
            "an unrelated group was killed"
        );
        leader.kill()?;
        leader.wait()?;
        Ok(())
    }
}
