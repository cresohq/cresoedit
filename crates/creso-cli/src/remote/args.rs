//! Parses what follows `cresocli remote`.

use std::ffi::OsString;

use crate::args::ArgError;

/// A `cresocli remote` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RemoteCommand {
    /// Print the commands.
    Help,
    /// Turn the Companion on and pair a phone.
    On,
    Off,
    Status,
    /// Remove a device, by its ID or name.
    Revoke(String),
}

pub(crate) fn parse<I, S>(rest: I) -> Result<RemoteCommand, ArgError>
where
    I: Iterator<Item = S>,
    S: Into<OsString>,
{
    let words = rest.map(|raw| raw.into().into_string().map_err(|_| ArgError::InvalidUtf8));
    let mut words = words.collect::<Result<Vec<_>, _>>()?.into_iter();
    let Some(word) = words.next() else {
        return Ok(RemoteCommand::On);
    };
    let command = match word.as_str() {
        "-h" | "--help" | "help" => return Ok(RemoteCommand::Help),
        "off" => RemoteCommand::Off,
        "status" => RemoteCommand::Status,
        "revoke" => match words.next() {
            Some(flag) if matches!(&*flag, "-h" | "--help") => return Ok(RemoteCommand::Help),
            Some(flag) if flag.starts_with('-') => return Err(ArgError::UnknownFlag(flag)),
            Some(device) => RemoteCommand::Revoke(device),
            None => return Err(ArgError::MissingValue("<device>")),
        },
        flag if flag.starts_with('-') => return Err(ArgError::UnknownFlag(word)),
        _ => return Err(ArgError::UnknownRemoteCommand(word)),
    };
    match words.next() {
        None => Ok(command),
        Some(flag) if matches!(&*flag, "-h" | "--help") => Ok(RemoteCommand::Help),
        Some(flag) if flag.starts_with('-') => Err(ArgError::UnknownFlag(flag)),
        Some(word) => Err(ArgError::UnexpectedArgument(word)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_understood_and_mistakes_named() {
        let revoke = |device: &str| Ok(RemoteCommand::Revoke(device.into()));
        for (line, expected) in [
            (&[][..], Ok(RemoteCommand::On)),
            (&["off"], Ok(RemoteCommand::Off)),
            (&["status"], Ok(RemoteCommand::Status)),
            (&["revoke", "My Phone"], revoke("My Phone")),
            (&["--help"], Ok(RemoteCommand::Help)),
            (&["off", "--help"], Ok(RemoteCommand::Help)),
            (&["revoke"], Err(ArgError::MissingValue("<device>"))),
            (&["on"], Err(ArgError::UnknownRemoteCommand("on".into()))),
            (&["--off"], Err(ArgError::UnknownFlag("--off".into()))),
            (
                &["revoke", "My", "Phone"],
                Err(ArgError::UnexpectedArgument("Phone".into())),
            ),
        ] {
            assert_eq!(parse(line.iter()), expected, "{line:?}");
        }
    }
}
