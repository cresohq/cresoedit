//! Per-user Windows registry access. Read raw values so PATH variables stay unexpanded.
use std::io;
use std::os::windows::process::CommandExt as _;
use std::process::Command;

use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_EXPAND_SZ, REG_SZ};
use winreg::types::{FromRegValue, ToRegValue};
use winreg::{RegKey, RegValue};

use super::{Registry, Value};
use crate::SetupError;

/// The current user's registry.
#[derive(Debug, Default)]
pub struct UserRegistry;

const fn root() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn failure(key: &str, err: &io::Error) -> SetupError {
    SetupError::Registry(format!(r"HKCU\{key}: {err}"))
}

fn optional<T>(key: &str, result: io::Result<T>) -> Result<Option<T>, SetupError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(failure(key, &err)),
    }
}

fn encode(value: &Value) -> RegValue<'_> {
    match value {
        Value::Sz(text) => text.to_reg_value(),
        Value::ExpandSz(text) => RegValue {
            vtype: REG_EXPAND_SZ,
            ..text.to_reg_value()
        },
        Value::Dword(number) => number.to_reg_value(),
    }
}

fn decode(raw: &RegValue<'_>) -> io::Result<Value> {
    match raw.vtype {
        REG_SZ | REG_EXPAND_SZ => {
            let (chunks, rest) = raw.bytes.as_chunks::<2>();
            let mut words: Vec<_> = chunks.iter().copied().map(u16::from_le_bytes).collect();
            if !rest.is_empty() {
                return Err(io::Error::other("incomplete UTF-16 registry string"));
            }
            // Some installers store a `PATH` with more than one terminator.
            while words.last() == Some(&0) {
                words.pop();
            }
            let text = String::from_utf16(&words).map_err(io::Error::other)?;
            if text.contains('\0') {
                return Err(io::Error::other("embedded null in registry string"));
            }
            Ok(if raw.vtype == REG_EXPAND_SZ {
                Value::ExpandSz(text)
            } else {
                Value::Sz(text)
            })
        }
        REG_DWORD => u32::from_reg_value(raw).map(Value::Dword),
        _ => Err(io::Error::other("unsupported registry value type")),
    }
}

impl Registry for UserRegistry {
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, SetupError> {
        let result = root().open_subkey(key).and_then(|k| k.get_raw_value(name));
        optional(key, result)?
            .as_ref()
            .map(decode)
            .transpose()
            .map_err(|err| failure(key, &err))
    }

    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), SetupError> {
        root()
            .create_subkey(key)
            .and_then(|(k, _)| k.set_raw_value(name, &encode(value)))
            .map_err(|err| failure(key, &err))
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), SetupError> {
        let result = root()
            .open_subkey_with_flags(key, KEY_SET_VALUE)
            .and_then(|k| k.delete_value(name));
        optional(key, result).map(drop)
    }

    fn key_exists(&self, key: &str) -> Result<bool, SetupError> {
        Ok(optional(key, root().open_subkey(key))?.is_some())
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<(), SetupError> {
        let Some(info) = optional(key, root().open_subkey(key).and_then(|k| k.query_info()))?
        else {
            return Ok(());
        };
        if info.sub_keys == 0 && info.values == 0 {
            optional(key, root().delete_subkey(key))?;
        }
        Ok(())
    }

    fn announce_environment_change(&self) {
        // The app has no console, and one that opens for a moment would be seen.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Keep the existing best-effort notification to Explorer.
        let _ = Command::new(crate::powershell())
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Environment]::SetEnvironmentVariable('CRESOEDIT_SETUP_REFRESH', $null, 'User')",
            ])
            .output();
    }
}

/// Read-only: these tests never write to the user's registry.
#[cfg(test)]
mod tests {
    use super::{UserRegistry, decode, encode};
    use crate::registry::{Registry, Value};

    #[test]
    fn native_values_keep_their_type_and_contents() -> std::io::Result<()> {
        for value in [
            Value::ExpandSz(r"%USERPROFILE%\Ä 文;C:\Tools".into()),
            Value::Sz(String::new()),
            Value::Dword(u32::MAX),
        ] {
            assert_eq!(decode(&encode(&value))?, value);
        }
        let folder = Value::Sz(r"C:\Tools".into());
        let mut twice_terminated = encode(&folder);
        twice_terminated.bytes.to_mut().extend([0, 0]);
        assert_eq!(decode(&twice_terminated)?, folder);
        let number = Value::Dword(42);
        let mut raw = encode(&number);
        raw.vtype = winreg::enums::REG_BINARY;
        assert!(decode(&raw).is_err());
        Ok(())
    }

    #[test]
    fn reading_current_user_values_preserves_unexpanded_text() -> Result<(), crate::SetupError> {
        let registry = UserRegistry;
        // Every Windows profile has its environment key; `TEMP` is set by Windows itself.
        let temp = registry.get("Environment", "TEMP")?;
        assert!(
            matches!(&temp, Some(Value::ExpandSz(text) | Value::Sz(text)) if !text.is_empty()),
            "{temp:?}"
        );
        if let Some(Value::ExpandSz(text)) = &temp {
            assert!(text.contains('%'), "kept unexpanded: {text}");
        }
        assert_eq!(registry.get("Environment", "CresoSetupNoSuchValue")?, None);
        assert!(registry.key_exists("Environment")?);
        assert!(!registry.key_exists(r"Software\CresoSetupNoSuchKey")?);
        assert_eq!(
            registry.get(r"Software\Classes\*\shell\CresoSetupNoSuchKey\command", "")?,
            None
        );
        Ok(())
    }
}
