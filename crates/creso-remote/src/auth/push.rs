//! The addresses for notifications, which live and end with the paired device.

use super::AuthManager;
use crate::RemoteError;
use crate::push::PushTarget;

impl AuthManager {
    /// Keeps where notifications of a device go, or forgets it with `None`. Returns `false` when
    /// the device is not paired any more. Nothing changes when it cannot be saved.
    ///
    /// # Errors
    ///
    /// Returns why the devices could not be saved.
    pub(crate) fn set_push(
        &mut self,
        device_id: &str,
        target: Option<PushTarget>,
    ) -> Result<bool, RemoteError> {
        let Some(device) = self.devices.iter_mut().find(|d| d.id == device_id) else {
            return Ok(false);
        };
        if device.push == target {
            return Ok(true);
        }
        let before = std::mem::replace(&mut device.push, target);
        if let Err(err) = self.save() {
            if let Some(device) = self.devices.iter_mut().find(|d| d.id == device_id) {
                device.push = before;
            }
            return Err(err);
        }
        Ok(true)
    }

    /// Where notifications of a device go.
    pub(crate) fn push_target(&self, device_id: &str) -> Option<&PushTarget> {
        let device = self.devices.iter().find(|d| d.id == device_id)?;
        device.push.as_ref()
    }

    /// The devices that want notifications.
    pub(crate) fn push_targets(&self) -> impl Iterator<Item = (&str, &PushTarget)> {
        let devices = self.devices.iter();
        devices.filter_map(|device| Some((device.id.as_str(), device.push.as_ref()?)))
    }
}
