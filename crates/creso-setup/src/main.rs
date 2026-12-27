//! `cresoedit-setup.exe`: installs CresoEdit for the current user, and as `uninstall.exe` in the
//! install folder removes it again. See the crate documentation of `creso_setup`.

use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::{Action, Args, Command, Outcome, default_answer, parse};
use creso_setup::{
    FileRegistry, InstallOptions, Installed, Locations, Manifest, Payload, Registry, SETUP_VERSION,
    SetupError, Shell, SystemShell, UpdateOutcome, failure, finish_update, install, uninstall,
    update, write_outcome,
};

mod cli;

/// How long update mode waits for CresoEdit to exit, in one-second steps.
const UPDATE_WAIT_SECONDS: u32 = 60;

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let command = match parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            return ExitCode::from(2);
        }
    };
    let args = match command {
        Command::Print(text) => {
            let _ = writeln!(out, "{}", text.trim_end());
            return ExitCode::SUCCESS;
        }
        Command::Run(args) => args,
    };
    // Warnings from the library (files left behind, a partial rollback) go to the console.
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .with_level(false)
        .with_max_level(tracing::Level::WARN)
        .init();
    // The uninstaller deletes itself only once nothing else is left to do, after the pause too:
    // a console still waiting for Enter keeps the file open.
    let mut self_delete = None;
    let outcome = run(&args, &mut out, &mut self_delete).unwrap_or_else(|err| {
        let _ = writeln!(io::stderr(), "{err}");
        Outcome::Failed
    });
    if args.waits_for_enter(outcome) {
        let _ = write!(out, "Press Enter to close.");
        let _ = out.flush();
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
    if let Some(file) = self_delete {
        delete_after_exit(&file);
    }
    if outcome == Outcome::Failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn locations(args: &Args) -> Result<Locations, SetupError> {
    args.sandbox.as_deref().map_or_else(
        || {
            Locations::for_user().ok_or_else(|| SetupError::Io {
                action: "Could not find",
                path: PathBuf::from("%LOCALAPPDATA% or %APPDATA%"),
                source: io::Error::from(io::ErrorKind::NotFound),
            })
        },
        |root| Ok(Locations::sandbox(root)),
    )
}

fn registry(locations: &Locations) -> Result<Box<dyn Registry>, SetupError> {
    match &locations.registry_file {
        Some(file) => Ok(Box::new(FileRegistry::open(file)?)),
        None => user_registry(),
    }
}

#[cfg(windows)]
#[expect(clippy::unnecessary_wraps, reason = "the other systems' version fails")]
fn user_registry() -> Result<Box<dyn Registry>, SetupError> {
    Ok(Box::new(creso_setup::UserRegistry))
}

#[cfg(not(windows))]
fn user_registry() -> Result<Box<dyn Registry>, SetupError> {
    Err(SetupError::Registry(
        "CresoEdit Setup runs on Windows only".into(),
    ))
}

/// Runs the command. An uninstall puts the running uninstaller into `self_delete`; the caller
/// schedules its deletion right before the process ends.
fn run(
    args: &Args,
    out: &mut impl io::Write,
    self_delete: &mut Option<PathBuf>,
) -> Result<Outcome, SetupError> {
    if args.update.enabled {
        return run_update(args).map(|()| Outcome::Done);
    }
    let locations = locations(args)?;
    let mut registry = registry(&locations)?;
    let exe = std::env::current_exe().map_err(|err| SetupError::Io {
        action: "Could not find",
        path: PathBuf::from("the setup program"),
        source: err,
    })?;
    if args.action == Action::Uninstall {
        let done = uninstall(&locations, registry.as_mut(), &SystemShell, Some(&exe))?;
        if done.failed.is_empty() {
            say(
                args,
                out,
                &format!(
                    "CresoEdit {} was removed. Your settings and data stay.",
                    done.version
                ),
            );
        }
        for file in &done.kept {
            say(args, out, &format!("Kept {}", file.display()));
        }
        self_delete.clone_from(&done.delete_after_exit);
        if let Some(first) = done.failed.first() {
            for file in &done.failed {
                let _ = writeln!(io::stderr(), "Could not delete {}", file.display());
            }
            // The record, the uninstaller, and the Installed apps entry stay for another try.
            return Err(SetupError::InUse(first.clone()));
        }
        return Ok(Outcome::Done);
    }
    let mut payload = Payload::open(&exe)?;
    let previous = Manifest::read(&locations.install_dir).ok().flatten();
    let mut options = InstallOptions {
        locations,
        version: SETUP_VERSION.to_owned(),
        explorer: args.explorer,
        path: args.path,
        allow_downgrade: args.allow_downgrade,
    };
    if !args.quiet {
        let before = previous.as_ref();
        if options.explorer.is_none() {
            let default = default_answer(before, |old| old.explorer);
            options.explorer = ask(
                out,
                "Add \"Open with CresoEdit\" to the Explorer menu?",
                default,
            );
        }
        if options.path.is_none() {
            let default = default_answer(before, |old| old.path);
            options.path = ask(out, "Add CresoEdit to your PATH for terminals?", default);
        }
    }
    let done = install(&mut payload, &options, registry.as_mut(), &SystemShell)?;
    Ok(finish(args, out, &done, &options.locations, &SystemShell))
}

/// Prints what the install did and starts CresoEdit if `args` say so. A start that fails is only
/// a warning: the install itself worked.
fn finish(
    args: &Args,
    out: &mut impl io::Write,
    done: &Installed,
    locations: &Locations,
    shell: &dyn Shell,
) -> Outcome {
    let verb = done.previous.as_ref().map_or_else(
        || format!("{} installed", done.version),
        |previous| format!("upgraded from {previous} to {}", done.version),
    );
    say(
        args,
        out,
        &format!("CresoEdit {verb} in {}.", locations.install_dir.display()),
    );
    for name in &done.kept {
        say(args, out, &format!("Kept your file {name}"));
    }
    // A warning, so `--quiet` prints it too.
    for file in &done.left_behind {
        let _ = writeln!(
            io::stderr(),
            "Could not remove {} from the previous version; delete it by hand.",
            file.display()
        );
    }
    let outcome = if done.kept.is_empty() && done.left_behind.is_empty() {
        Outcome::Done
    } else {
        Outcome::Warned
    };
    if args.starts_app(outcome)
        && let Err(err) = shell.open_shortcut(&locations.shortcut())
    {
        let _ = writeln!(
            io::stderr(),
            "Could not start CresoEdit: {err}. Start it from the Start menu."
        );
        return Outcome::Warned;
    }
    outcome
}

/// `--update`: waits for CresoEdit to exit, upgrades, reports to `--result`, and restarts it.
/// CresoEdit has quit already, so every failure, also before the install starts, is reported
/// and the installed version is started again.
fn run_update(args: &Args) -> Result<(), SetupError> {
    let locations = locations(args);
    let install_dir = locations
        .as_ref()
        .ok()
        .map(|locations| locations.install_dir.clone());
    let outcome = match locations.and_then(update_install) {
        Ok(outcome) => outcome,
        Err(err) => failure(SETUP_VERSION, &err),
    };
    let mut report = |outcome: &UpdateOutcome| {
        if let Some(file) = &args.update.result
            && let Err(err) = write_outcome(file, outcome)
        {
            tracing::warn!("{err}");
        }
    };
    let outcome = if let Some(dir) = &install_dir {
        finish_update(outcome, dir, &SystemShell, args.update.restart, &mut report)
    } else {
        report(&outcome);
        outcome
    };
    if outcome.ok {
        Ok(())
    } else {
        Err(SetupError::UpdateFailed(outcome.message))
    }
}

/// The install step of [`run_update`].
fn update_install(locations: Locations) -> Result<UpdateOutcome, SetupError> {
    let mut registry = registry(&locations)?;
    let exe = std::env::current_exe().map_err(|err| SetupError::Io {
        action: "Could not find",
        path: PathBuf::from("the setup program"),
        source: err,
    })?;
    let mut payload = Payload::open(&exe)?;
    let options = InstallOptions {
        locations,
        version: SETUP_VERSION.to_owned(),
        explorer: None,
        path: None,
        allow_downgrade: false,
    };
    let mut waited = 0;
    let mut wait = || {
        waited += 1;
        std::thread::sleep(std::time::Duration::from_secs(1));
        waited <= UPDATE_WAIT_SECONDS
    };
    Ok(update(
        &mut payload,
        &options,
        registry.as_mut(),
        &SystemShell,
        &mut wait,
    ))
}

fn say(args: &Args, out: &mut impl io::Write, line: &str) {
    if !args.quiet {
        let _ = writeln!(out, "{line}");
    }
}

/// A yes/no question; Enter means `default`. `None` without console input: nobody has answered.
fn ask(out: &mut impl io::Write, question: &str, default: bool) -> Option<bool> {
    let hint = if default { "[Y/n]" } else { "[y/N]" };
    let _ = write!(out, "{question} {hint} ");
    let _ = out.flush();
    let mut answer = String::new();
    let read = io::stdin().lock().read_line(&mut answer);
    if !read.is_ok_and(|bytes| bytes > 0) {
        return None;
    }
    Some(match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => true,
        "n" | "no" => false,
        _ => default,
    })
}

/// How often the cleanup tries to delete the uninstaller, about a second apart. Setup itself
/// exits right after scheduling it; the tries only cover a slow exit.
const SELF_DELETE_TRIES: u32 = 60;

/// The `cmd.exe` arguments that delete `file` once the process holding it has exited, then its
/// folder if that is empty (`rmdir` without `/s` removes only an empty folder). `None` for paths
/// `cmd` cannot take safely: it expands `%` even inside quotes.
#[cfg_attr(
    all(not(windows), not(test)),
    expect(
        dead_code,
        reason = "the self-deleting uninstaller exists on Windows only"
    )
)]
fn self_delete_line(ping: &str, file: &str, dir: &str) -> Option<String> {
    if [ping, file, dir]
        .iter()
        .any(|text| text.contains(['%', '"']))
    {
        return None;
    }
    Some(format!(
        "/d /s /c \"for /l %i in (1,1,{SELF_DELETE_TRIES}) do @(\"{ping}\" -n 2 127.0.0.1 >nul \
         & del /f /q \"{file}\" 2>nul & if not exist \"{file}\" (rmdir \"{dir}\" 2>nul & exit))\""
    ))
}

/// Deletes the running uninstaller and its then empty folder once it has exited.
#[cfg(windows)]
fn delete_after_exit(file: &Path) {
    use std::os::windows::process::CommandExt as _;
    /// `CREATE_NO_WINDOW | DETACHED_PROCESS`.
    const FLAGS: u32 = 0x0800_0000 | 0x0000_0008;
    let text = file.display().to_string();
    let Some(dir) = file.parent().map(|dir| dir.display().to_string()) else {
        return;
    };
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let ping = system.join(r"System32\PING.EXE").display().to_string();
    let Some(line) = self_delete_line(&ping, &text, &dir) else {
        tracing::warn!("leaving {text}: its path cannot be passed to cmd safely");
        return;
    };
    let spawned = std::process::Command::new(system.join(r"System32\cmd.exe"))
        .raw_arg(line)
        .current_dir(&system)
        .creation_flags(FLAGS)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(err) = spawned {
        tracing::warn!("could not schedule deleting {text}: {err}");
    }
}

#[cfg(not(windows))]
fn delete_after_exit(file: &Path) {
    let _ = std::fs::remove_file(file);
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    use creso_setup::{Installed, Integrations, Locations, SetupError, Shell};

    use super::cli::{Command, Outcome, parse};
    use super::{finish, self_delete_line};

    /// Records the shortcuts it was asked to open; with `fail` it refuses.
    #[derive(Default)]
    struct Opener {
        opened: RefCell<Vec<PathBuf>>,
        fail: bool,
    }

    impl Shell for Opener {
        fn create_shortcut(&self, _: &Path, _: &Path, _: &Path) -> Result<(), SetupError> {
            Ok(())
        }
        fn shortcut_target(&self, _: &Path) -> Option<PathBuf> {
            None
        }
        fn in_use(&self, _: &Path) -> bool {
            false
        }
        fn start(&self, _: &Path) -> std::io::Result<()> {
            Ok(())
        }
        fn open_shortcut(&self, link: &Path) -> std::io::Result<()> {
            self.opened.borrow_mut().push(link.to_path_buf());
            if self.fail {
                return Err(std::io::Error::other("refused by the test"));
            }
            Ok(())
        }
    }

    #[test]
    fn a_finished_install_opens_the_shortcut_and_a_failed_start_is_a_warning() -> Result<(), String>
    {
        let locations = Locations::sandbox(Path::new("root"));
        let mut done = Installed {
            version: "4.1.1".into(),
            previous: None,
            integrations: Integrations::default(),
            kept: Vec::new(),
            left_behind: Vec::new(),
        };
        let run = |line: &str, done: &Installed, shell: &Opener| {
            let Command::Run(args) = parse(line.split_whitespace().map(str::to_owned))? else {
                return Err("expected a run".to_owned());
            };
            Ok(finish(&args, &mut Vec::new(), done, &locations, shell))
        };
        let shell = Opener::default();
        assert_eq!(run("install", &done, &shell)?, Outcome::Done);
        assert_eq!(shell.opened.take(), [locations.shortcut()]);
        assert_eq!(run("--quiet", &done, &shell)?, Outcome::Done);
        assert_eq!(shell.opened.take(), Vec::<PathBuf>::new());
        let broken = Opener {
            fail: true,
            ..Opener::default()
        };
        assert_eq!(run("install", &done, &broken)?, Outcome::Warned);
        done.kept.push("notes.txt".into());
        assert_eq!(run("install", &done, &shell)?, Outcome::Warned);
        assert_eq!(shell.opened.take(), [locations.shortcut()]);
        Ok(())
    }

    #[test]
    fn the_uninstaller_is_deleted_by_retrying_until_it_has_exited() {
        let line = self_delete_line(
            r"C:\Windows\System32\PING.EXE",
            r"C:\Apps\Creso Edit Ü\uninstall.exe",
            r"C:\Apps\Creso Edit Ü",
        );
        let line = line.unwrap_or_default();
        assert!(
            line.starts_with("/d /s /c \"for /l %i in (1,1,60) do"),
            "{line}"
        );
        assert!(line.contains(r#"del /f /q "C:\Apps\Creso Edit Ü\uninstall.exe""#));
        assert!(line.contains(
            r#"if not exist "C:\Apps\Creso Edit Ü\uninstall.exe" (rmdir "C:\Apps\Creso Edit Ü""#
        ));
        // `cmd` expands `%` inside quotes, and a quote would end the argument.
        assert_eq!(self_delete_line("ping", r"C:\100%\u.exe", r"C:\100%"), None);
        assert_eq!(self_delete_line("ping", r#"C:\a"b\u.exe"#, r"C:\a"), None);
    }
}
