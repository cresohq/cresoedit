//! Signs the Windows setup program for releases, in the format `creso-update` verifies.
//!
//! ```text
//! cargo run -p creso-update --example sign_setup -- sign <secret.key> <setup.exe>
//! cargo run -p creso-update --example sign_setup -- verify <public.key> <setup.exe>
//! cargo run -p creso-update --example sign_setup -- keygen <folder>   (throwaway test keys)
//! ```
//!
//! `sign` writes `<setup.exe>.minisig` with the trusted comment the app checks
//! (`cresoedit-update file:<name>`). The key is a minisign secret key file; an encrypted one is
//! opened with the password in `CRESO_SIGNING_PASSWORD`. `keygen` writes an unencrypted pair for
//! tests only: a release key comes from `minisign -G`, protected by a password, and stays off
//! this repository. `verify` checks a signature with the app's own code.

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
        _ => Err(
            "usage: sign <secret.key> <file> | verify <public.key> <file> | keygen <folder>".into(),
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
    let mut signature = file.as_os_str().to_owned();
    signature.push(creso_update::SIGNATURE_SUFFIX);
    let signature = fs::read_to_string(PathBuf::from(signature))?;
    creso_update::verify_file(file, &signature, &public.to_base64(), &file_name(file)?)?;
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
