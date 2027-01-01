//! Automatic connections between the user's devices.

use super::RemoteBridge;
use crate::auth::{ClientIdentity, ConnectError, DeviceKind, Introducer};
use crate::protocol::{ConnectDto, KnownComputerDto, RemoteServerStatus, TicketResponse};

impl RemoteBridge {
    /// The ID of this computer.
    #[must_use]
    pub fn computer_id(&self) -> Option<String> {
        let auth = self.inner.auth.read().ok()?;
        auth.computer_id().map(str::to_owned)
    }

    /// Mirrors the setting for automatic connections. Turning it off ends open introductions.
    pub fn set_connect_devices(&self, connects: bool) {
        // Tickets may be left from before the program started.
        let differs = self
            .inner
            .auth
            .read()
            .is_ok_and(|auth| auth.connects() != connects || (!connects && auth.has_tickets()));
        if differs && let Ok(mut auth) = self.inner.auth.write() {
            auth.set_connects(connects);
        }
    }

    /// Whether the user wants automatic connections.
    #[must_use]
    pub fn connects_devices(&self) -> bool {
        self.inner.auth.read().is_ok_and(|auth| auth.connects())
    }

    /// Takes over the computers this one can introduce phones to.
    pub fn set_known_computers(&self, computers: Vec<KnownComputerDto>) {
        if let Ok(mut known) = self.inner.known_computers.write() {
            *known = computers;
        }
    }

    /// The identity the device `device_id` paired with.
    #[must_use]
    pub fn device_identity(&self, device_id: &str) -> Option<ClientIdentity> {
        let auth = self.inner.auth.read().ok()?;
        auth.identity(device_id).cloned()
    }

    /// Whether the device `device_id` may bring other devices along.
    pub(crate) fn may_introduce(&self, device_id: &str) -> bool {
        let auth = self.inner.auth.read();
        auth.is_ok_and(|auth| auth.introducer(device_id).is_ok())
    }

    /// What a phone that may bring other devices along can use here.
    pub(crate) fn connect_dto(&self, device_id: &str) -> Option<ConnectDto> {
        self.introducing_phone(device_id).ok()?;
        let known = self.inner.known_computers.read().ok()?;
        Some(ConnectDto {
            computers: known.clone(),
        })
    }

    /// The phone `device_id`, if it may bring other devices along.
    pub(crate) fn introducing_phone(&self, device_id: &str) -> Result<Introducer, ConnectError> {
        let auth = self.inner.auth.read().map_err(|_| ConnectError::Off)?;
        let introducer = auth.introducer(device_id)?;
        (introducer.client.kind == DeviceKind::Phone)
            .then_some(introducer)
            .ok_or(ConnectError::NotAllowed)
    }

    /// A ticket for the client `client_id`, which the device `device_id` brings along.
    pub(crate) fn introduce(
        &self,
        device_id: &str,
        client_id: &str,
        scanned_ago: Option<u64>,
    ) -> Result<TicketResponse, ConnectError> {
        let mut auth = self.inner.auth.write().map_err(|_| ConnectError::Off)?;
        let ticket = auth.introduce(device_id, client_id, scanned_ago)?;
        let host_id = auth.computer_id().map(str::to_owned);
        drop(auth);
        Ok(TicketResponse {
            invitation: self.invitation_with(&ticket.secret, ticket.lasts),
            ticket: ticket.secret,
            host_id: host_id.ok_or(ConnectError::Off)?,
            host_name: self.host_name().to_owned(),
            address: self.reachable_address(),
        })
    }

    /// Where others may reach this computer, unless only a proxy it does not name does.
    fn reachable_address(&self) -> Option<String> {
        let RemoteServerStatus::Running { access_url, .. } = self.server_status() else {
            return None;
        };
        let host = access_url.split_once("://")?.1;
        let is_local = ["127.", "localhost", "[::1]", "0.0.0.0"]
            .iter()
            .any(|local| host.starts_with(local));
        (!is_local).then_some(access_url)
    }
}
