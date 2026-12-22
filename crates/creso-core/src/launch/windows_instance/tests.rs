use std::error::Error;
use std::sync::mpsc;
use std::time::Instant;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

fn request(paths: &[&str]) -> LaunchRequest {
    LaunchRequest {
        paths: paths.iter().map(PathBuf::from).collect(),
        activation: LaunchActivation::default(),
    }
}

/// The pipe of the instance [`claim`] made of this process, which may run as administrator (as on
/// GitHub's runners).
fn pipe_name(dir: &Path) -> io::Result<String> {
    fs::read_to_string(instance_folder(dir, is_elevated()).join(PIPE_FILE))
        .map(|name| name.trim().to_owned())
}

/// Files and folders with spaces and characters outside ASCII, as a launch from the Explorer
/// hands them over.
const PATHS: &[&str] = &[
    r"C:\Users\Jörg Müller\Mein Projekt",
    r"C:\Users\Jörg Müller\Mein Projekt\notes with spaces.md",
    r"D:\Проекты\日本語 フォルダ\main.rs",
    r"C:\emoji 🦀 folder\read me.txt",
    r"\\server\share\Ordner mit Leerzeichen\ß.txt",
];

#[test]
fn requests_keep_spaces_and_unicode() {
    let request = request(PATHS);
    assert_eq!(decode(&encode(&request)), Some(request));
    assert_eq!(
        decode(&encode(&LaunchRequest::default())),
        Some(LaunchRequest::default())
    );
}

#[test]
fn paths_that_are_not_valid_unicode_survive() {
    // An unpaired surrogate is a valid Windows file name but no valid UTF-8.
    let name = OsString::from_wide(&[u16::from(b'C'), u16::from(b':'), u16::from(b'\\'), 0xd800]);
    let request = LaunchRequest {
        paths: vec![PathBuf::from(name)],
        activation: LaunchActivation::default(),
    };
    assert_eq!(decode(&encode(&request)), Some(request));
}

#[test]
fn malformed_requests_are_rejected() {
    let valid = encode(&request(&[r"C:\a b\c.txt"]));
    let mut odd = valid.clone();
    odd.push(b'x');
    let without_nul = valid.get(..valid.len() - 2).unwrap_or_default().to_vec();
    let relative = encode(&request(&[r"relative\file.txt"]));
    let mut other_version = valid;
    if let Some(byte) = other_version.get_mut(HEADER.len() - 2) {
        *byte = b'9';
    }
    for bytes in [odd, without_nul, relative, other_version, Vec::new()] {
        assert_eq!(decode(&bytes), None, "{bytes:?}");
    }
}

#[test]
fn only_local_instance_pipes_are_contacted() -> TestResult {
    assert!(is_instance_pipe(&new_pipe_name()?));
    for name in [
        "",
        r"\\.\pipe\cresoedit-",
        r"\\.\pipe\other-1-ab",
        r"\\server\pipe\cresoedit-1-ab",
        r"\\.\pipe\cresoedit-1\..\other",
        r"C:\cresoedit-1-ab",
    ] {
        assert!(!is_instance_pipe(name), "{name}");
    }
    Ok(())
}

#[test]
fn a_second_launch_hands_files_and_folders_to_the_first() -> TestResult {
    let dir = tempfile::tempdir()?;
    let instance_dir = dir.path().join("run dir ü");
    let Claim::Primary(listener) = claim(&instance_dir, &LaunchRequest::default())? else {
        return Err("the first launch did not become the instance".into());
    };
    let (sender, received) = mpsc::channel();
    listener.serve(move |request| {
        let _ = sender.send(request);
    })?;

    for paths in [PATHS, &[r"C:\Users\Jörg Müller\Mein Projekt"][..], &[][..]] {
        let launch = request(paths);
        assert!(matches!(claim(&instance_dir, &launch)?, Claim::Forwarded));
        assert_eq!(received.recv_timeout(IO_TIMEOUT)?, launch);
    }
    Ok(())
}

#[test]
fn a_stale_or_tampered_pipe_name_gets_no_answer() -> TestResult {
    let dir = tempfile::tempdir()?;
    let name_file = dir.path().join(PIPE_FILE);
    for name in [
        r"\\.\pipe\cresoedit-1-00000000000000000000",
        r"\\server\pipe\cresoedit-1-ab",
    ] {
        fs::write(&name_file, name)?;
        let started = Instant::now();
        let result = forward(&name_file, &encode(&request(PATHS)));
        assert!(result.is_err(), "{name}");
        assert!(started.elapsed() < Duration::from_secs(20), "{name}");
    }
    Ok(())
}

#[test]
fn the_next_launch_becomes_the_instance_once_the_first_is_gone() -> TestResult {
    let dir = tempfile::tempdir()?;
    let first = claim(dir.path(), &LaunchRequest::default())?;
    assert!(matches!(first, Claim::Primary(_)));
    drop(first);
    assert!(matches!(
        claim(dir.path(), &LaunchRequest::default())?,
        Claim::Primary(_)
    ));
    Ok(())
}

#[test]
fn a_client_that_never_sends_does_not_block_later_launches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let Claim::Primary(listener) = claim(dir.path(), &LaunchRequest::default())? else {
        return Err("the first launch did not become the instance".into());
    };
    let (sender, received) = mpsc::channel();
    listener.serve(move |request| {
        let _ = sender.send(request);
    })?;

    let name = pipe_name(dir.path())?;
    let _silent = Stream::connect_by_path(name.as_str())?;
    let launch = request(&[r"C:\Users\Jörg Müller\after the silent one.txt"]);
    assert!(matches!(claim(dir.path(), &launch)?, Claim::Forwarded));
    assert_eq!(received.recv_timeout(IO_TIMEOUT)?, launch);
    Ok(())
}

#[test]
fn a_client_that_never_sends_is_dropped_after_the_timeout() -> TestResult {
    let dir = tempfile::tempdir()?;
    let Claim::Primary(listener) = claim(dir.path(), &LaunchRequest::default())? else {
        return Err("the first launch did not become the instance".into());
    };
    listener.serve(|_| {})?;
    let name = pipe_name(dir.path())?;
    let mut silent = Stream::connect_by_path(name.as_str())?;
    let (sender, closed) = mpsc::channel();
    thread::spawn(move || {
        let mut byte = [0_u8; 1];
        let _ = sender.send(silent.read(&mut byte));
    });
    // The instance gives up on it instead of keeping a thread waiting forever.
    let result = closed.recv_timeout(IO_TIMEOUT * 3)?;
    assert!(matches!(result, Ok(0) | Err(_)), "{result:?}");
    Ok(())
}

#[test]
fn a_forwarding_launch_lets_the_instance_come_to_the_front() -> TestResult {
    let dir = tempfile::tempdir()?;
    let Claim::Primary(listener) = claim(dir.path(), &LaunchRequest::default())? else {
        return Err("the first launch did not become the instance".into());
    };
    listener.serve(|_| {})?;
    let name = pipe_name(dir.path())?;
    let stream = Stream::connect_by_path(name.as_str())?;
    // The instance runs in this test process: that is the process allowed to come forward.
    assert_eq!(let_instance_come_forward(&stream), Some(std::process::id()));
    Ok(())
}

#[test]
fn an_elevated_process_has_an_instance_of_its_own() -> TestResult {
    let dir = tempfile::tempdir()?;
    assert_eq!(instance_folder(dir.path(), false), dir.path());
    assert_eq!(
        instance_folder(dir.path(), true),
        dir.path().join("elevated")
    );
    // The test process is the instance of its own elevation level.
    let Claim::Primary(_listener) = claim(dir.path(), &LaunchRequest::default())? else {
        return Err("the first launch did not become the instance".into());
    };
    let used = instance_folder(dir.path(), is_elevated());
    assert!(used.join(PIPE_FILE).is_file());
    Ok(())
}
