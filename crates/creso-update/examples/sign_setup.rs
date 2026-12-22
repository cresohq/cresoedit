//! Signs the Windows setup program for releases, in the format `creso-update` verifies.
//!
//! ```text
//! cargo run -p creso-update --example sign_setup -- sign <secret.key> <setup.exe>
//! cargo run -p creso-update --example sign_setup -- verify <public.key> <setup.exe>
//! cargo run -p creso-update --example sign_setup -- keygen <folder>   (throwaway test keys)
//! cargo run -p creso-update --example sign_setup -- create-key <folder>   (the release key)
//! cargo run -p creso-update --example sign_setup -- verify-release <setup.exe>
//! cargo run -p creso-update --example sign_setup -- release-key
//! ```
//!
//! `sign` writes `<setup.exe>.minisig` with the trusted comment the app checks
//! (`cresoedit-update file:<name>`). The key is a minisign secret key file; an encrypted one is
//! opened with the password in `CRESO_SIGNING_PASSWORD`. `keygen` writes an unencrypted pair for
//! tests only. `create-key` writes the release key (`windows-release.key` and `.pub`), encrypted
//! with the password in `CRESO_SIGNING_PASSWORD`; `scripts/windows-release-key.sh` calls it and
//! keeps the key off this repository. `verify` checks a signature with the app's own code, and
//! `verify-release` does so with the key the app pins, which `release-key` prints (nothing while
//! no key is pinned).

use std::error::Error;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use minisign::{KeyAlgorithm, KeyPair, PublicKeyBox, SecretKey, SecretKeyBox};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command, key, file] if command == "sign" => sign(Path::new(key), Path::new(file)),
        [command, key, file] if command == "verify" => verify(Path::new(key), Path::new(file)),
        [command, dir] if command == "keygen" => keygen(Path::new(dir)),
        [command, dir] if command == "create-key" => create_key(Path::new(dir)),
        [command, file] if command == "verify-release" => verify_release(Path::new(file)),
        [command] if command == "release-key" => {
            let key = creso_update::WINDOWS_RELEASE_KEY.unwrap_or_default();
            writeln!(std::io::stdout(), "{key}")?;
            Ok(())
        }
        _ => Err(
            "usage: sign <secret.key> <file> | verify <public.key> <file> \
             | verify-release <file> | release-key | keygen <folder> | create-key <folder>"
                .into(),
        ),
    }
}

fn file_name(file: &Path) -> Result<String> {
    Ok(file
        .file_name()
        .ok_or("the file has no name")?
        .to_string_lossy()
        .into_owned())
}

fn sign(key: &Path, file: &Path) -> Result<()> {
    let boxed = SecretKeyBox::from_string(&fs::read_to_string(key)?)?;
    // Never prompted: a password comes only from the environment.
    let secret = match std::env::var("CRESO_SIGNING_PASSWORD") {
        Ok(password) => SecretKey::from_box(boxed, Some(password))?,
        Err(_) => SecretKey::from_unencrypted_box(boxed)?,
    };
    let comment = creso_update::trusted_comment(&file_name(file)?);
    let signature = minisign::sign(None, &secret, File::open(file)?, Some(&comment), None)?;
    let mut target = file.as_os_str().to_owned();
    target.push(creso_update::SIGNATURE_SUFFIX);
    let target = PathBuf::from(target);
    fs::write(&target, signature.to_string())?;
    writeln!(std::io::stdout(), "{}", target.display())?;
    Ok(())
}

fn verify(key: &Path, file: &Path) -> Result<()> {
    let public = PublicKeyBox::from_string(&fs::read_to_string(key)?)?.into_public_key()?;
    verify_with(&public.to_base64(), file)
}

/// Checks `file` with the key the app of this checkout trusts.
fn verify_release(file: &Path) -> Result<()> {
    let key = creso_update::WINDOWS_RELEASE_KEY
        .ok_or("no release key is pinned (WINDOWS_RELEASE_KEY in crates/creso-update)")?;
    verify_with(key, file)
}

fn verify_with(key: &str, file: &Path) -> Result<()> {
    let mut signature = file.as_os_str().to_owned();
    signature.push(creso_update::SIGNATURE_SUFFIX);
    let signature = fs::read_to_string(PathBuf::from(signature))?;
    creso_update::verify_file(file, &signature, key, &file_name(file)?)?;
    writeln!(std::io::stdout(), "Signature OK")?;
    Ok(())
}

fn keygen(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)?;
    let public = pair.pk.to_box()?.to_string();
    fs::write(dir.join("test-release.pub"), &public)?;
    fs::write(
        dir.join("test-release.key"),
        pair.sk
            .to_box(Some("throwaway CresoEdit test key"))?
            .to_string(),
    )?;
    writeln!(std::io::stdout(), "{}", pair.pk.to_base64())?;
    Ok(())
}

/// Writes the release key pair, encrypted with the password. Never overwrites a key: installed
/// copies trust only the first one.
fn create_key(dir: &Path) -> Result<()> {
    let password = std::env::var("CRESO_SIGNING_PASSWORD")
        .ok()
        .filter(|password| !password.is_empty())
        .ok_or("set CRESO_SIGNING_PASSWORD to the password of the new key")?;
    fs::create_dir_all(dir)?;
    let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(password))?;
    let secret = pair.sk.to_box(Some("CresoEdit Windows release key"))?;
    write_new(
        &dir.join("windows-release.key"),
        &secret.to_string(),
        Access::Owner,
    )?;
    let public = pair.pk.to_box()?.to_string();
    write_new(&dir.join("windows-release.pub"), &public, Access::Everyone)?;
    writeln!(std::io::stdout(), "{}", pair.pk.to_base64())?;
    Ok(())
}

/// Who may read a new file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Owner,
    Everyone,
}

fn write_new(path: &Path, text: &str, access: Access) -> Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if access == Access::Owner {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = access;
    let mut file = options
        .open(path)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
