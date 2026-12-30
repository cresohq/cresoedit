use std::error::Error;

use super::*;
use crate::release::Asset;

type TestResult = Result<(), Box<dyn Error>>;

fn asset(name: &str) -> Asset {
    Asset {
        name: name.to_owned(),
        url: format!("https://github.com/{name}"),
        size: 10,
    }
}

fn release(names: &[&str]) -> Release {
    Release {
        version: Version::new(5, 0, 0),
        page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v5.0.0"),
        assets: names.iter().map(|name| asset(name)).collect(),
    }
}

#[test]
fn takes_the_archive_of_the_platform_with_its_checksum() {
    let full = release(&[
        "cresoedit-5.0.0-linux-x86_64.tar.gz",
        "cresocli-5.0.0-linux-aarch64.tar.gz",
        "cresocli-5.0.0-linux-x86_64.tar.gz",
        "cresocli-5.0.0-linux-x86_64.tar.gz.sha256",
    ]);
    let package = package_for(&full, "linux-x86_64", false);
    assert_eq!(
        package.as_ref().map(|package| package.asset.name.as_str()),
        Some("cresocli-5.0.0-linux-x86_64.tar.gz")
    );
    assert_eq!(
        package.map(|package| package.checksum_url),
        Some(String::from(
            "https://github.com/cresocli-5.0.0-linux-x86_64.tar.gz.sha256"
        ))
    );
    // Without a checksum, or for another platform, there is nothing to install.
    assert_eq!(package_for(&full, "linux-aarch64", false), None);
    assert_eq!(package_for(&full, "macos-arm64", false), None);
}

#[test]
fn the_archive_for_windows_needs_a_signature_and_a_key() {
    let name = "cresocli-5.0.0-windows-x86_64.zip";
    let (checksum, signature) = (format!("{name}.sha256"), format!("{name}.minisig"));
    let signed = release(&[name, &checksum, &signature]);
    let find = |release: &Release, key| package_for(release, "windows-x86_64", key);
    let package = find(&signed, true);
    assert_eq!(
        package.and_then(|package| package.signature_url),
        Some(format!("https://github.com/{signature}"))
    );
    assert_eq!(find(&signed, false), None);
    assert_eq!(find(&release(&[name, &checksum]), true), None);
}

#[test]
fn nothing_unsigned_is_downloaded_for_windows() -> TestResult {
    let dir = tempfile::tempdir()?;
    let unsigned = Package {
        asset: asset("cresocli-5.0.0-windows-x86_64.zip"),
        checksum_url: String::new(),
        signature_url: None,
    };
    let result = replace_program(
        &unsigned,
        &Version::new(5, 0, 0),
        &dir.path().join("cresocli.exe"),
        |_, _| Err(UpdateError::RateLimited),
    );
    assert!(
        matches!(result, Err(UpdateError::Signature(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn unpacks_the_program_from_the_archive_for_windows() -> TestResult {
    use std::io::Write as _;

    let dir = tempfile::tempdir()?;
    let write = |names: &[&str]| -> Result<PathBuf, Box<dyn Error>> {
        let path = dir.path().join("archive");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path)?);
        for name in names {
            archive.start_file(*name, zip::write::SimpleFileOptions::default())?;
            archive.write_all(name.as_bytes())?;
        }
        archive.finish()?;
        Ok(path)
    };
    let without = write(&["cresocli/LICENSE.txt"])?;
    let result = unpack_zip(&without, dir.path());
    assert!(matches!(result, Err(UpdateError::Archive(_))), "{result:?}");
    let archive = write(&["cresocli/LICENSE.txt", PROGRAM_IN_ZIP])?;
    let program = unpack_zip(&archive, dir.path())?;
    assert_eq!(program, dir.path().join("cresocli.exe"));
    assert_eq!(fs::read_to_string(program)?, PROGRAM_IN_ZIP);
    Ok(())
}

#[test]
fn the_archive_name_is_the_one_the_release_script_writes() {
    let script = include_str!("../../../../scripts/package-cli.sh");
    assert!(script.contains("NAME=\"cresocli-${VERSION}-${PLATFORM}.${FORMAT}\""));
    for platform in [
        "linux-x86_64",
        "linux-aarch64",
        "macos-arm64",
        "windows-x86_64",
    ] {
        assert!(
            script.contains(&format!("PLATFORM=\"{platform}\"")),
            "{platform}"
        );
    }
}

#[test]
fn knows_who_updates_an_installation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let cargo = root.join("cargo");
    let detect = |path: &Path| CliInstall::detect(path, Some(&cargo));

    fs::create_dir_all(root.join("target/debug/.fingerprint"))?;
    assert_eq!(
        detect(&root.join("target/debug/cresocli")),
        CliInstall::Development
    );
    assert_eq!(detect(&cargo.join("bin/cresocli")), CliInstall::Cargo);
    assert_eq!(
        detect(Path::new(
            "/home/linuxbrew/.linuxbrew/Cellar/cresocli/5.0.0/bin/cresocli"
        )),
        CliInstall::Homebrew
    );
    for path in [
        "/usr/bin/no-such-cresocli",
        "/nix/store/x-cresocli/bin/cresocli",
    ] {
        assert_eq!(detect(Path::new(path)), CliInstall::System, "{path}");
    }
    for path in [
        root.join(".local/bin/cresocli"),
        PathBuf::from("/usr/local/bin/no-such-cresocli"),
    ] {
        assert_eq!(detect(&path), CliInstall::Standalone(path.clone()));
    }
    Ok(())
}

#[cfg(unix)]
pub(super) mod replacing {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    /// Writes an archive like the release's, whose `cresocli` reports `version`.
    pub(in crate::cli) fn write_archive(dest: &Path, version: &str) -> Result<(), UpdateError> {
        let source = tempfile::tempdir()?;
        let folder = source.path().join("cresocli");
        fs::create_dir(&folder)?;
        fs::write(
            folder.join("cresocli"),
            format!("#!/bin/sh\necho 'cresocli {version}'\n"),
        )?;
        fs::write(folder.join("LICENSE.txt"), "GPL")?;
        let packed = Command::new("tar")
            .arg("-czf")
            .arg(dest)
            .arg("-C")
            .arg(source.path())
            .arg("cresocli")
            .status()?;
        assert!(packed.success());
        Ok(())
    }

    fn package() -> Package {
        Package {
            asset: asset("cresocli-5.0.0-linux-x86_64.tar.gz"),
            checksum_url: String::new(),
            signature_url: None,
        }
    }

    /// The result, the program's text afterwards, and the number of files in its folder.
    type Outcome = (Result<(), UpdateError>, String, usize);

    /// Updates an old program with `fetch`.
    fn update(
        fetch: impl FnOnce(&Path) -> Result<(), UpdateError>,
    ) -> Result<Outcome, Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("cresocli");
        fs::write(&program, "old")?;
        let result = replace_program(
            &package(),
            &Version::new(5, 0, 0),
            &program,
            |_, archive| fetch(archive),
        );
        if result.is_ok() {
            let mode = fs::metadata(&program)?.permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        let files = fs::read_dir(dir.path())?.count();
        Ok((result, fs::read_to_string(&program)?, files))
    }

    #[test]
    fn replaces_the_program_and_leaves_nothing_behind() -> TestResult {
        let (result, text, files) = update(|archive| write_archive(archive, "5.0.0"))?;
        result?;
        assert!(text.contains("cresocli 5.0.0"), "{text}");
        assert_eq!(files, 1);
        Ok(())
    }

    #[test]
    fn a_failed_update_keeps_the_old_program() -> TestResult {
        let wrong_version = update(|archive| write_archive(archive, "4.0.0"))?;
        assert!(matches!(wrong_version.0, Err(UpdateError::Archive(_))));
        let no_archive = update(|archive| Ok(fs::write(archive, "not an archive")?))?;
        assert!(matches!(no_archive.0, Err(UpdateError::Archive(_))));
        let mismatch = update(|_| Err(UpdateError::ChecksumMismatch))?;
        assert!(matches!(mismatch.0, Err(UpdateError::ChecksumMismatch)));
        for (_, text, files) in [wrong_version, no_archive, mismatch] {
            assert_eq!(text, "old");
            assert_eq!(files, 1);
        }
        Ok(())
    }

    #[test]
    fn a_link_leads_to_the_program_it_names() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let program = root.join("cresocli-5");
        fs::write(&program, "old")?;
        symlink(&program, root.join("cresocli"))?;
        assert_eq!(
            CliInstall::detect(&root.join("cresocli"), None),
            CliInstall::Standalone(program)
        );
        Ok(())
    }
}
