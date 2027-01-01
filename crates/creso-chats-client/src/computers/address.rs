//! The address of a computer, as the user enters it.

use std::fmt;

use serde::{Deserialize, Serialize};
use ureq::http::Uri;

/// The port of the Remote Companion, unless the user changed it.
const USUAL_PORT: u16 = creso_core::remote_settings::DEFAULT_REMOTE_PORT;

/// The names below it never exist (RFC 2606).
const SMART_DOMAIN: &str = ".smart-connect.invalid";

/// Where a computer is reached: `http://` or `https://`, a host, and maybe a port and a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address(String);

/// This is no address of a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("this is no address of a computer")]
pub struct AddressError;

/// What the user entered or pasted: an address, or the whole link that the other computer shows,
/// which has the code as well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingLink {
    pub address: Address,
    pub code: Option<String>,
}

impl PairingLink {
    /// Reads `text`. Without a scheme it is an address in the local network, which has the usual
    /// port unless it names one.
    ///
    /// # Errors
    /// When there is no host in it, or something that does not belong there.
    pub fn read(text: &str) -> Result<Self, AddressError> {
        let text = text.trim();
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
            None => (None, text),
        };
        if !matches!(scheme.as_deref(), None | Some("http" | "https")) {
            return Err(AddressError);
        }
        let (place, query) = rest.split_once(['?', '#']).unwrap_or((rest, ""));
        let (host, path) = place.split_once('/').unwrap_or((place, ""));
        let uri = format!("{}://{host}/", scheme.as_deref().unwrap_or("http"));
        let uri: Uri = uri.parse().map_err(|_| AddressError)?;
        let named = uri.host().is_some_and(|name| !name.is_empty());
        if !named || host.contains('@') || host.ends_with(':') || path.contains(char::is_whitespace)
        {
            return Err(AddressError);
        }
        let port = if scheme.is_none() && uri.port().is_none() {
            format!(":{USUAL_PORT}")
        } else {
            String::new()
        };
        let path = path.trim_end_matches('/');
        let slash = if path.is_empty() { "" } else { "/" };
        let scheme = scheme.as_deref().unwrap_or("http");
        let host = host.to_ascii_lowercase();
        let code = query.split('&').find_map(|part| part.strip_prefix("pair="));
        Ok(Self {
            address: Address(format!("{scheme}://{host}{port}{slash}{path}")),
            code: code.filter(|code| !code.is_empty()).map(str::to_owned),
        })
    }
}

impl Address {
    /// Names a computer of Smart Connect, which has an identity instead of an address. Nothing
    /// resolves it, so a version without Smart Connect cannot send a token anywhere.
    #[cfg(feature = "smart-connect")]
    pub(super) fn of_identity(identity: &str) -> Self {
        let (first, second) = identity.split_at_checked(32).unwrap_or((identity, ""));
        Self(format!("https://{first}.{second}{SMART_DOMAIN}"))
    }

    /// Whether the computer is reached with Smart Connect.
    #[must_use]
    pub fn is_smart(&self) -> bool {
        self.0.ends_with(SMART_DOMAIN)
    }

    /// The host, as a first name for the computer.
    #[must_use]
    pub fn host(&self) -> String {
        if self.is_smart() {
            let identity = self.0.strip_prefix("https://").unwrap_or(&self.0);
            return identity.chars().take(8).collect();
        }
        let rest = self.0.split_once("://").map_or(&*self.0, |(_, rest)| rest);
        let host = rest.split('/').next().unwrap_or(rest);
        let numbers = host
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next());
        let name = numbers.or_else(|| host.split(':').next());
        name.unwrap_or(host).to_owned()
    }

    /// The URL of `route` there, which starts with a slash.
    pub(super) fn url(&self, route: &str) -> String {
        format!("{}{route}", self.0)
    }

    /// The same for a WebSocket.
    pub(super) fn socket_url(&self, route: &str) -> String {
        // `http` becomes `ws`, and `https` becomes `wss`.
        let rest = self.0.strip_prefix("http").unwrap_or(&self.0);
        format!("ws{rest}{route}")
    }

    pub(super) fn is_encrypted(&self) -> bool {
        self.0.starts_with("https://")
    }
}

impl fmt::Display for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for Address {
    type Error = AddressError;

    fn try_from(text: String) -> Result<Self, AddressError> {
        PairingLink::read(&text).map(|link| link.address)
    }
}

impl From<Address> for String {
    fn from(address: Address) -> Self {
        address.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_as_users_write_them() {
        let port = USUAL_PORT;
        let cases = [
            ("192.168.1.20", format!("http://192.168.1.20:{port}"), None),
            (" desk:8080/ ", "http://desk:8080".into(), None),
            ("http://desk", "http://desk".into(), None),
            (
                "HTTPS://Creso.Home.arpa/",
                "https://creso.home.arpa".into(),
                None,
            ),
            (
                "https://home.net/creso/",
                "https://home.net/creso".into(),
                None,
            ),
            ("[fd7a::1]:4789", "http://[fd7a::1]:4789".into(), None),
            (
                "http://10.0.0.2:4789/?pair=ABCD-1234",
                "http://10.0.0.2:4789".into(),
                Some("ABCD-1234"),
            ),
            (
                "http://10.0.0.2:4789/?pair=",
                "http://10.0.0.2:4789".into(),
                None,
            ),
        ];
        for (text, address, code) in cases {
            let read = PairingLink::read(text).map(|link| (link.address.to_string(), link.code));
            assert_eq!(read, Ok((address, code.map(str::to_owned))), "{text}");
        }
        for text in [
            "",
            "  ",
            "http://",
            "ftp://desk",
            "me@desk",
            "a b",
            "desk:",
            "http://desk/a b",
        ] {
            assert_eq!(PairingLink::read(text), Err(AddressError), "{text:?}");
        }
    }

    #[test]
    fn the_socket_is_encrypted_where_the_address_is() -> Result<(), AddressError> {
        let plain = PairingLink::read("desk:1")?.address;
        let encrypted = PairingLink::read("https://desk/c")?.address;
        assert_eq!(plain.socket_url("/ws"), "ws://desk:1/ws");
        assert_eq!(encrypted.socket_url("/ws"), "wss://desk/c/ws");
        assert_eq!(encrypted.url("/api"), "https://desk/c/api");
        assert_eq!(
            (plain.host(), encrypted.host()),
            ("desk".into(), "desk".into())
        );
        assert_eq!(
            PairingLink::read("[fd7a::1]:4789")?.address.host(),
            "fd7a::1"
        );
        Ok(())
    }
}
