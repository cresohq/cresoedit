//! `cresocli remote`: follow and answer the chats from the phone without the editor.
//!
//! The chat manager serves the phones and keeps the devices. This program turns it on in the
//! settings, says so to the manager, and shows the code a new phone needs. An open app follows
//! the settings by itself.

pub(crate) mod args;
mod devices;
mod line;
mod qr;
#[cfg(test)]
mod tests;

use std::io::{self, IsTerminal as _, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::{
    ChatSettings as ToldSettings, PhoneCommand, PhonePairing, PhoneStatus,
};
use creso_core::clock::unix_secs;
use creso_core::{AppConfig, ConfigNotice, CoreError, RemoteAccessConfig, RemoteBindMode};
use creso_remote::{
    FirewallPortStatus, LinuxFirewallHint, PairedDeviceInfo, RemoteServerStatus,
    build_pairing_qr_text, build_pairing_url, detect_linux_firewall_hint,
};

use self::args::RemoteCommand;
use self::line::{Connect, Happened, Line, told};
use crate::client::GOES_ON_ALONE;
use crate::link;
use crate::place::known_projects;
use crate::sanitize::sanitize_line;
use crate::signals;

/// How long the server may take to start. An open app reads the changed settings first.
const STARTS_WITHIN: Duration = Duration::from_secs(10);
/// A port that was just given up may be taken for a moment.
const TRIES_AGAIN: Duration = Duration::from_secs(4);
/// The device is there a moment after its code is used up.
const APPEARS_WITHIN: Duration = Duration::from_secs(2);
/// The settings file may be half written, or an edit of the user not finished.
const READABLE_WITHIN: Duration = Duration::from_secs(5);
const READS_AGAIN: Duration = Duration::from_millis(250);

/// Why a command did not go on.
#[derive(Debug, PartialEq, Eq)]
enum Stop {
    /// The manager is gone or was replaced; the next one has to hear everything again.
    Again,
    /// The user wants to leave.
    Interrupted,
    Failed(String),
}

impl From<io::Error> for Stop {
    fn from(err: io::Error) -> Self {
        Self::Failed(format!("failed to write output: {err}"))
    }
}

/// Everything around the connection that a command shows and reads.
struct Desk<'a> {
    /// What the settings file says now.
    remote: RemoteAccessConfig,
    /// Reads the settings file again.
    read_settings: Box<dyn FnMut() -> Result<RemoteAccessConfig, String>>,
    projects: Vec<PathBuf>,
    out: &'a mut dyn Write,
    /// Columns and rows, when a QR code can be shown. Asked for each code, because the window
    /// may change.
    screen: fn() -> Option<(u16, u16)>,
    find_firewall: fn(u16) -> Option<LinuxFirewallHint>,
    /// The code this program asked for. Another terminal may have asked for the next one.
    own_code: Option<String>,
    /// Whether the manager serves the phones without this program. Without that, the program
    /// stays until the user ends it.
    goes_on_alone: bool,
    /// Nothing is left to do but to stay.
    is_paired: bool,
    /// How long the server may be gone before the program gives up staying.
    starts_within: Duration,
    /// How long the settings file may be unreadable.
    readable_within: Duration,
}

pub(crate) fn run(command: &RemoteCommand, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    if *command == RemoteCommand::Help {
        let stays = if GOES_ON_ALONE {
            "It stays on after this program ends, until `cresocli remote off`."
        } else {
            "Phones reach your chats while this program, a chat, or CresoEdit is open."
        };
        return match writeln!(out, "{HELP}\n\n{stays}\n\n{HELP_SETTINGS}") {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    match start(command, out, err) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            let _ = writeln!(err, "error: {why}");
            ExitCode::FAILURE
        }
    }
}

fn unusable(path: &Path, err: &CoreError) -> String {
    format!(
        "cannot use {}: {} (the file was not changed)",
        path.display(),
        ConfigNotice::reason(err)
    )
}

fn read_config() -> Result<AppConfig, String> {
    let path = AppConfig::default_config_path();
    let loaded = AppConfig::load_checked(&path).map_err(|err| unusable(&path, &err))?;
    Ok(loaded.config)
}

fn start(command: &RemoteCommand, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), String> {
    let path = AppConfig::default_config_path();
    let unusable = |err: CoreError| unusable(&path, &err);
    // The file first: an open app follows it, and the next manager reads it.
    let changed = match command {
        RemoteCommand::On => Some(creso_core::turn_remote_access(&path, true)),
        RemoteCommand::Off => Some(creso_core::turn_remote_access(&path, false)),
        _ => None,
    };
    changed.transpose().map_err(unusable)?;
    let config = read_config()?;
    let projects = if *command == RemoteCommand::On {
        let folder = std::env::current_dir()
            .map_err(|err| format!("failed to determine current directory: {err}"))?;
        known_projects(&folder)
    } else {
        Vec::new()
    };

    let (tx, rx) = mpsc::channel();
    let signal = tx.clone();
    signals::listen(move || {
        let _ = signal.send(Happened::Signal);
    })
    .map_err(|err| format!("failed to start: {err}"))?;
    let connect: Connect = Box::new(move |attempt| {
        let tx = tx.clone();
        link::connect(attempt, move |message| {
            tx.send(Happened::Link(Box::new(message))).is_ok()
        })
    });
    let profiles = AgentProfilesConfig::load_read_only_default();
    let settings = ToldSettings {
        // Shown nowhere here, and they use the limit of the account.
        prompt_suggestions: false,
        ..ToldSettings::of(&config)
    };
    let told = told(profiles, settings);
    let mut notice = |text: &str| {
        let _ = writeln!(err, "{text}");
    };
    let mut line = Line::new(rx, connect, told, &mut notice);
    let mut desk = Desk {
        remote: config.remote,
        read_settings: Box::new(|| read_config().map(|config| config.remote)),
        projects,
        out,
        screen,
        find_firewall: detect_linux_firewall_hint,
        own_code: None,
        goes_on_alone: GOES_ON_ALONE,
        is_paired: false,
        starts_within: STARTS_WITHIN,
        readable_within: READABLE_WITHIN,
    };
    desk.carry_out(command, &mut line)
}

/// The size of the terminal, when it can show a QR code.
fn screen() -> Option<(u16, u16)> {
    // The console of Windows does not name itself.
    let is_simple =
        std::env::var_os("TERM").map_or(cfg!(unix), |term| term.is_empty() || term == "dumb");
    if is_simple || !io::stdout().is_terminal() {
        return None;
    }
    // The classic console shows colors only after it was asked to.
    #[cfg(windows)]
    if !crossterm::ansi_support::supports_ansi() {
        return None;
    }
    // A terminal that does not tell its size gets the text.
    crossterm::terminal::size().ok()
}

/// Whether the device used a code. Others may come along by themselves meanwhile.
fn is_paired_here(device: &PairedDeviceInfo, known: &[String]) -> bool {
    device.via.is_none() && !known.contains(&device.id)
}

impl Desk<'_> {
    fn carry_out(&mut self, command: &RemoteCommand, line: &mut Line<'_>) -> Result<(), String> {
        loop {
            let done = match command {
                RemoteCommand::On => self.turn_on(line),
                RemoteCommand::Off => self.turn_off(line),
                RemoteCommand::Status => self.show_status(line),
                RemoteCommand::Revoke(device) => self.revoke(device, line),
                RemoteCommand::Help => return Ok(()),
            };
            // Everything a command says may be said twice, but only with the settings of now.
            let done = match done {
                Err(Stop::Again) => self.read_again(line).and(Err(Stop::Again)),
                done => done,
            };
            match done {
                Err(Stop::Again) => {
                    if *command == RemoteCommand::On && !self.remote.enabled {
                        self.say_last(OFF_ELSEWHERE);
                        return Ok(());
                    }
                }
                Ok(()) => {
                    line.finish(None);
                    return Ok(());
                }
                Err(Stop::Interrupted) => {
                    line.finish(None);
                    return Err(String::from(match command {
                        RemoteCommand::On => {
                            "interrupted. The Remote Companion is turned on in the settings; \
                             `cresocli remote off` turns it off."
                        }
                        _ => "interrupted",
                    }));
                }
                Err(Stop::Failed(why)) => {
                    line.finish(None);
                    return Err(sanitize_line(&why));
                }
            }
        }
    }

    /// Reads the settings of now. It never goes on with those from before: the user may have
    /// restricted something meanwhile.
    fn read_again(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        let end = Instant::now() + self.readable_within;
        loop {
            match (self.read_settings)() {
                Ok(remote) => {
                    self.remote = remote;
                    return Ok(());
                }
                Err(why) if Instant::now() >= end => return Err(Stop::Failed(why)),
                Err(_) => {}
            }
            // Waits, but not when the user wants to leave.
            match line.wait(READS_AGAIN, |_| false) {
                Ok(_) | Err(Stop::Again) => {}
                Err(other) => return Err(other),
            }
        }
    }

    // Turning it on and pairing

    fn turn_on(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        line.ask(PhoneCommand::Follow {
            remote: Box::new(self.remote.clone()),
            projects: self.projects.clone(),
        })?;
        let ended = |status: &PhoneStatus| {
            status.is_serving() || matches!(status.server, RemoteServerStatus::Failed(_))
        };
        line.wait(STARTS_WITHIN, ended)?;
        if !line.status().is_serving() {
            let is_failing = ended(line.status());
            if !is_failing || !line.wait(TRIES_AGAIN, PhoneStatus::is_serving)? {
                return Err(Stop::Failed(self.why_not_serving(&line.status().server)));
            }
        }
        if self.is_paired {
            return self.stay(line);
        }
        let address = address(line.status());
        writeln!(self.out, "The Remote Companion is on: {address}")?;
        self.warn_about_network()?;
        if self.remote.connect_devices {
            writeln!(self.out, "{CONNECTS}")?;
        }
        match self.pair(line) {
            // Leaving is how waiting for a phone ends, and it is on already.
            Err(Stop::Interrupted) => {
                let now = line.status().pairing.as_ref().map(|now| &now.code);
                let is_own = now == self.own_code.as_ref();
                line.finish(is_own.then_some(PhoneCommand::CancelPairing));
                self.say_last(if self.goes_on_alone { STAYS } else { ENDS });
                return Ok(());
            }
            paired => paired?,
        }
        if self.goes_on_alone {
            self.say_last(STAYS);
            return Ok(());
        }
        self.is_paired = true;
        self.say_last(HOLDS);
        self.stay(line)
    }

    /// Keeps the manager and its phones until the user leaves or somebody turns it off.
    fn stay(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        const LOOKS_AGAIN: Duration = Duration::from_secs(3600);
        loop {
            // A change of the port, for example, turns it off for a moment.
            let is_gone = line
                .wait(LOOKS_AGAIN, |status| !status.is_serving())
                .and_then(|stopped| {
                    Ok(stopped && !line.wait(self.starts_within, PhoneStatus::is_serving)?)
                });
            match is_gone {
                Ok(false) => {}
                Ok(true) if line.status().server == RemoteServerStatus::Stopped => {
                    self.say_last(OFF_ELSEWHERE);
                    return Ok(());
                }
                Ok(true) => {
                    return Err(Stop::Failed(self.why_not_serving(&line.status().server)));
                }
                Err(Stop::Interrupted) => {
                    self.say_last(ENDS);
                    return Ok(());
                }
                Err(other) => return Err(other),
            }
        }
    }

    /// The terminal may be gone by now.
    fn say_last(&mut self, text: &str) {
        let _ = writeln!(self.out, "\n{text}").and_then(|()| self.out.flush());
    }

    fn why_not_serving(&self, server: &RemoteServerStatus) -> String {
        let port = self.remote.port;
        match server {
            RemoteServerStatus::Failed(why) => format!(
                "the Remote Companion is turned on but could not start: {why}. If another program \
                 uses port {port}, choose another `port` under [remote] in config.toml."
            ),
            RemoteServerStatus::Standby => format!(
                "the Remote Companion is turned on, but another CresoEdit serves port {port}. \
                 Close it, then run this again."
            ),
            RemoteServerStatus::Stopped | RemoteServerStatus::Running { .. } => String::from(
                "the Remote Companion is turned on in the settings but did not start. If CresoEdit \
                 is open, look at Settings → Remote there.",
            ),
        }
    }

    /// What keeps a phone from reaching this computer.
    fn warn_about_network(&mut self) -> io::Result<()> {
        if self.remote.bind_mode == RemoteBindMode::Localhost {
            if self.remote.normalized_public_url().is_none() {
                writeln!(
                    self.out,
                    "Only this computer reaches that address. For a phone, set `public_url` under\n\
                     [remote] in config.toml to the address of your proxy or tunnel, or\n\
                     `bind_mode = \"lan\"`."
                )?;
            }
            return Ok(());
        }
        if let Some(hint) = (self.find_firewall)(self.remote.port) {
            let name = hint.firewall.display_name();
            let what = match hint.status {
                FirewallPortStatus::Blocked => format!("blocks port {}", hint.port),
                FirewallPortStatus::ActiveUnverified => {
                    format!("is active and may block port {}", hint.port)
                }
            };
            writeln!(
                self.out,
                "The firewall ({name}) {what}. This opens it:\n  {}",
                hint.command
            )?;
        }
        Ok(())
    }

    /// Shows a code until a phone used it, it ran out, or somebody turned it off.
    fn pair(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        let ids = |status: &PhoneStatus| -> Vec<String> {
            let devices = status.devices.iter();
            devices.map(|device| device.id.clone()).collect()
        };
        let known = ids(line.status());
        let is_new = |status: &PhoneStatus| {
            let mut devices = status.devices.iter();
            devices.any(|device| is_paired_here(device, &known))
        };
        line.ask(PhoneCommand::StartPairing)?;
        self.own_code = line.status().pairing.as_ref().map(|now| now.code.clone());
        let mut shown: Option<PhonePairing> = None;
        loop {
            let status = line.status();
            if let Some(device) = status.devices.iter().find(|d| is_paired_here(d, &known)) {
                writeln!(self.out, "Paired with “{}”.", sanitize_line(&device.label))?;
                return Ok(());
            }
            if !status.is_serving() {
                writeln!(self.out, "{OFF_ELSEWHERE}")?;
                return Err(Stop::Failed(String::from("no phone was paired")));
            }
            let code = |pairing: &Option<PhonePairing>| pairing.as_ref().map(|p| p.code.clone());
            let now = status.pairing.clone();
            match (&now, &shown) {
                // Somebody asked for another code, and only the last one works.
                (Some(pairing), _) if code(&now) != code(&shown) => {
                    let address = address(status);
                    let mut pairing = pairing.clone();
                    if creso_remote::SMART_CONNECT && self.remote.smart_relay().is_some() {
                        // It follows when the server has its identity.
                        line.wait(APPEARS_WITHIN, |status| {
                            let now = status.pairing.as_ref();
                            now.is_none_or(|now| now.invitation.is_some())
                        })?;
                        let now = line.status().pairing.as_ref();
                        pairing.invitation = now.and_then(|now| now.invitation.clone());
                    }
                    self.show_code(&address, &pairing)?;
                    shown = now;
                }
                (None, _) => {
                    if line.wait(APPEARS_WITHIN, |status| {
                        is_new(status) || status.pairing.is_some()
                    })? {
                        continue;
                    }
                    let is_over = shown.is_none_or(|pairing| pairing.remaining_secs() == 0);
                    writeln!(
                        self.out,
                        "{} Run `cresocli remote` again for a new one.",
                        if is_over {
                            "The code ran out."
                        } else {
                            "The code does not work any more: it was canceled elsewhere."
                        }
                    )?;
                    return Ok(());
                }
                _ => {}
            }
            let left = shown.as_ref().map_or(0, PhonePairing::remaining_secs);
            let before = code(&shown);
            line.wait(Duration::from_secs(left) + APPEARS_WITHIN, |status| {
                is_new(status) || code(&status.pairing) != before || !status.is_serving()
            })?;
            // The manager tells when a code ran out. Without that, it is over as well.
            if line.status().pairing.is_some()
                && shown
                    .as_ref()
                    .is_some_and(|pairing| pairing.remaining_secs() == 0)
                && code(&line.status().pairing) == before
            {
                writeln!(
                    self.out,
                    "The code ran out. Run `cresocli remote` again for a new one."
                )?;
                return Ok(());
            }
        }
    }

    fn show_code(&mut self, address: &str, pairing: &PhonePairing) -> io::Result<()> {
        let code = &pairing.code;
        let link = build_pairing_url(address, code);
        writeln!(
            self.out,
            "\nPair a phone: scan the code in the CresoEdit app, or type the address and the code\n\
             there. Get the app: https://edit.creso.dev/phone/\n\n  Address  {address}\n  Code     {code}\n  Link     {link}\n"
        )?;
        // Only Smart Connect has one.
        if let Some(invitation) = &pairing.invitation {
            writeln!(
                self.out,
                "For another network, paste this invitation instead:\n\n{invitation}\n"
            )?;
        }
        let whole = build_pairing_qr_text(&link, pairing.invitation.as_deref());
        // The invitation needs a large window. Without it, the code still works in this network.
        let drawn = (self.screen)()
            .and_then(|screen| qr::draw(&whole, screen).or_else(|| qr::draw(&link, screen)));
        if let Some(code) = drawn {
            writeln!(self.out, "{code}")?;
        }
        writeln!(
            self.out,
            "The code works once, for 2 minutes. Waiting for a phone; Ctrl+C stops waiting."
        )?;
        self.out.flush()
    }

    // The other commands

    fn turn_off(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        line.ask(PhoneCommand::Follow {
            remote: Box::new(self.remote.clone()),
            projects: Vec::new(),
        })?;
        let is_off = |status: &PhoneStatus| status.server == RemoteServerStatus::Stopped;
        if !line.wait(STARTS_WITHIN, is_off)? {
            return Err(Stop::Failed(String::from(
                "the Remote Companion is turned off in the settings but still runs. If CresoEdit \
                 is open, look at Settings → Remote there.",
            )));
        }
        writeln!(
            self.out,
            "The Remote Companion is off, and its port is closed. Paired devices stay paired\n\
             for the next time."
        )?;
        Ok(())
    }

    fn show_status(&mut self, line: &mut Line<'_>) -> Result<(), Stop> {
        line.ask(PhoneCommand::Look)?;
        if self.remote.enabled {
            // It may be starting.
            line.wait(APPEARS_WITHIN, |status| {
                status.server != RemoteServerStatus::Stopped
            })?;
        }
        let status = line.status();
        match &status.server {
            RemoteServerStatus::Running {
                access_url,
                connected_clients,
                ..
            } => {
                writeln!(self.out, "Remote Companion: on")?;
                writeln!(self.out, "Address: {}", sanitize_line(access_url))?;
                writeln!(self.out, "Connected now: {connected_clients}")?;
                writeln!(
                    self.out,
                    "Without CresoEdit: {}",
                    if !self.goes_on_alone {
                        "reachable only while a cresocli is open"
                    } else if self.remote.stay_reachable {
                        "stays reachable until `cresocli remote off`"
                    } else {
                        "reachable only while an agent works (`cresocli remote` changes that)"
                    }
                )?;
            }
            RemoteServerStatus::Stopped if self.remote.enabled => writeln!(
                self.out,
                "Remote Companion: turned on in the settings, but it does not run.\n\
                 `cresocli remote` starts it, and so does opening CresoEdit."
            )?,
            RemoteServerStatus::Stopped => writeln!(
                self.out,
                "Remote Companion: off (`cresocli remote` turns it on)"
            )?,
            server => writeln!(
                self.out,
                "Remote Companion: not running; {}",
                sanitize_line(&self.why_not_serving(server))
            )?,
        }
        devices::write_list(&status.devices, unix_secs(), self.out)?;
        Ok(())
    }

    fn revoke(&mut self, wanted: &str, line: &mut Line<'_>) -> Result<(), Stop> {
        line.ask(PhoneCommand::Look)?;
        if line.status().server == RemoteServerStatus::Standby {
            return Err(Stop::Failed(String::from(
                "another CresoEdit serves the phones and keeps the list. Remove the device there, \
                 or close it and run this again.",
            )));
        }
        let device = devices::find(&line.status().devices, wanted).map_err(Stop::Failed)?;
        let (device_id, label) = (device.id.clone(), sanitize_line(&device.label));
        let id = device_id.clone();
        line.ask(PhoneCommand::Revoke { device_id })?;
        let is_gone = |status: &PhoneStatus| status.devices.iter().all(|device| device.id != id);
        if !line.wait(APPEARS_WITHIN, is_gone)? {
            return Err(Stop::Failed(format!("“{label}” could not be removed")));
        }
        writeln!(
            self.out,
            "Removed “{label}”. It has no access any more until you pair it again."
        )?;
        Ok(())
    }
}

/// Where phones reach the server.
fn address(status: &PhoneStatus) -> String {
    match &status.server {
        RemoteServerStatus::Running { access_url, .. } => sanitize_line(access_url),
        _ => String::new(),
    }
}

const STAYS: &str =
    "Paired phones reach your chats from now on, also after you close this terminal,
until you run `cresocli remote off`.";
const CONNECTS: &str =
    "Devices you pair from now on are connected with each other: a phone you pair with several
computers connects those computers, and another phone reaches them all with one scan. To pair
only with this computer, set `connect_devices = false` under [remote] in config.toml first.";
const OFF_ELSEWHERE: &str = "The Remote Companion was turned off elsewhere.";
/// Where the manager ends with the last program.
const HOLDS: &str =
    "Paired phones reach your chats as long as this window is open. Ctrl+C ends it.";
const ENDS: &str = "Phones reach your chats while CresoEdit or a cresocli is open, until you run
`cresocli remote off`.";

const HELP: &str = "Usage: cresocli remote [COMMAND]

Follow and answer your chats from your phone, without the CresoEdit app. Without a command, turn
the Remote Companion on and show a code to pair a phone.

Commands:
  off                    Turn it off and close its port
  status                 Show whether it is on, its address, and the paired devices
  revoke <device>        Remove a device, by its ID or name";

const HELP_SETTINGS: &str =
    "The port, the network it listens on, a public address, and approvals from the phone are under
[remote] in config.toml, shared with the app.";
