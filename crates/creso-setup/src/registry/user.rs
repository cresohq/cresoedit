//! The real `HKEY_CURRENT_USER`, reached through Windows PowerShell and .NET's
//! `Microsoft.Win32.Registry` (no native calls). Each request travels as base64 JSON in an
//! environment variable, so no value is ever parsed as a command line, and `*` in a key name
//! (`*\shell\…`) stays literal.

use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::{Registry, Value};
use crate::SetupError;

/// The request handler. Exit code 3 means "no such value".
const SCRIPT: &str = r"
$ErrorActionPreference = 'Stop'
$req = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:CRESO_SETUP_REGISTRY)) | ConvertFrom-Json
$root = [Microsoft.Win32.Registry]::CurrentUser
switch ($req.op) {
  'get' {
    $key = $root.OpenSubKey($req.key)
    if ($null -eq $key -or ($key.GetValueNames() -notcontains $req.name)) { exit 3 }
    $kind = $key.GetValueKind($req.name).ToString()
    $data = $key.GetValue($req.name, $null, 'DoNotExpandEnvironmentNames')
    $json = @{ kind = $kind; data = [string]$data } | ConvertTo-Json -Compress
    [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($json))
  }
  'set' {
    $key = $root.CreateSubKey($req.key)
    $data = if ($req.kind -eq 'DWord') { [int]$req.data } else { [string]$req.data }
    $key.SetValue($req.name, $data, [Microsoft.Win32.RegistryValueKind]$req.kind)
  }
  'delete_value' {
    $key = $root.OpenSubKey($req.key, $true)
    if ($null -ne $key) { $key.DeleteValue($req.name, $false) }
  }
  'exists' { if ($null -eq $root.OpenSubKey($req.key)) { exit 3 } }
  'delete_empty_key' {
    $key = $root.OpenSubKey($req.key)
    if ($null -ne $key -and $key.SubKeyCount -eq 0 -and $key.ValueCount -eq 0) {
      $key.Close()
      $root.DeleteSubKey($req.key, $false)
    }
  }
  'announce' { [Environment]::SetEnvironmentVariable('CRESOEDIT_SETUP_REFRESH', $null, 'User') }
}
";

/// One request to [`SCRIPT`].
#[derive(Serialize)]
struct Request<'a> {
    op: &'a str,
    key: &'a str,
    name: &'a str,
    kind: &'a str,
    data: String,
}

/// What `get` prints (base64 JSON).
#[derive(Deserialize)]
struct Answer {
    kind: String,
    data: String,
}

/// The current user's registry.
#[derive(Debug, Default)]
pub struct UserRegistry;

impl UserRegistry {
    /// Runs one request; `Ok(None)` when the value does not exist.
    fn run(request: &Request<'_>) -> Result<Option<String>, SetupError> {
        let fail =
            |text: String| SetupError::Registry(format!("{} {}: {text}", request.op, request.key));
        let json = serde_json::to_vec(request).map_err(|err| fail(err.to_string()))?;
        let output = Command::new(crate::powershell())
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                SCRIPT,
            ])
            .env("CRESO_SETUP_REGISTRY", STANDARD.encode(&json))
            .stdin(Stdio::null())
            .output()
            .map_err(|err| fail(err.to_string()))?;
        match output.status.code() {
            Some(0) => Ok(Some(
                String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            )),
            Some(3) => Ok(None),
            _ => Err(fail(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            )),
        }
    }
}

impl Registry for UserRegistry {
    fn get(&self, key: &str, name: &str) -> Result<Option<Value>, SetupError> {
        let request = Request {
            op: "get",
            key,
            name,
            kind: "",
            data: String::new(),
        };
        let Some(encoded) = Self::run(&request)? else {
            return Ok(None);
        };
        let bytes = STANDARD
            .decode(encoded.as_bytes())
            .map_err(|err| SetupError::Registry(format!("unreadable answer for {key}: {err}")))?;
        let answer: Answer = serde_json::from_slice(&bytes)
            .map_err(|err| SetupError::Registry(format!("{key}: {err}")))?;
        Ok(match answer.kind.as_str() {
            "String" => Some(Value::Sz(answer.data)),
            "ExpandString" => Some(Value::ExpandSz(answer.data)),
            "DWord" => answer.data.parse().ok().map(Value::Dword),
            // Setup never changes a value of another type: say so instead of treating it as
            // missing, which would overwrite it.
            other => {
                return Err(SetupError::Registry(format!(
                    r"HKCU\{key}\{name} has the type {other}, which setup does not change"
                )));
            }
        })
    }

    fn set(&mut self, key: &str, name: &str, value: &Value) -> Result<(), SetupError> {
        let (kind, data) = match value {
            Value::Sz(text) => ("String", text.clone()),
            Value::ExpandSz(text) => ("ExpandString", text.clone()),
            Value::Dword(number) => ("DWord", number.to_string()),
        };
        Self::run(&Request {
            op: "set",
            key,
            name,
            kind,
            data,
        })
        .map(drop)
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<(), SetupError> {
        let request = Request {
            op: "delete_value",
            key,
            name,
            kind: "",
            data: String::new(),
        };
        Self::run(&request).map(drop)
    }

    fn key_exists(&self, key: &str) -> Result<bool, SetupError> {
        let request = Request {
            op: "exists",
            key,
            name: "",
            kind: "",
            data: String::new(),
        };
        Self::run(&request).map(|found| found.is_some())
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<(), SetupError> {
        let request = Request {
            op: "delete_empty_key",
            key,
            name: "",
            kind: "",
            data: String::new(),
        };
        Self::run(&request).map(drop)
    }

    fn announce_environment_change(&self) {
        let request = Request {
            op: "announce",
            key: "",
            name: "",
            kind: "",
            data: String::new(),
        };
        let _ = Self::run(&request);
    }
}

/// Read-only: these tests never write to the user's registry.
#[cfg(test)]
mod tests {
    use super::UserRegistry;
    use crate::registry::{Registry, Value};

    #[test]
    fn reading_goes_through_powershell_and_back() -> Result<(), crate::SetupError> {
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
