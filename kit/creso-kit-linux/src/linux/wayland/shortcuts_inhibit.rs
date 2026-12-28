// CresoEdit patch: keyboard shortcuts inhibit (`zwp_keyboard_shortcuts_inhibit_manager_v1`).
//
// While the application enables it (`crate::linux::keyboard_shortcuts_inhibit`), the window with
// keyboard focus asks the compositor to send it every key combination, including the ones the
// desktop binds itself (Super+…). A window requests its inhibitor when it gains keyboard focus;
// the compositor applies it only while that window keeps the focus. It is destroyed when the
// window closes or the application disables the feature. Nothing is requested while it is off.

use std::cell::RefCell;

use calloop::LoopHandle;
use wayland_backend::client::ObjectId;
use wayland_client::protocol::{wl_seat, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwp_keyboard_shortcuts_inhibitor_v1::{self, ZwpKeyboardShortcutsInhibitorV1},
};

use super::WaylandClientStatePtr;
use super::shortcuts_inhibit_state::{InhibitChange, InhibitState};

/// The connection the application's switch applies to.
struct Registration {
    client: WaylandClientStatePtr,
    loop_handle: LoopHandle<'static, ()>,
    supported: bool,
}

thread_local! {
    static REGISTRATION: RefCell<Option<Registration>> = const { RefCell::new(None) };
}

/// Makes `client` the connection that [`enabled_changed`] and [`support`] refer to.
pub(crate) fn register(
    client: WaylandClientStatePtr,
    loop_handle: LoopHandle<'static, ()>,
    supported: bool,
) {
    REGISTRATION.set(Some(Registration {
        client,
        loop_handle,
        supported,
    }));
}

/// Whether the live Wayland connection offers the protocol, or `None` without one.
pub(crate) fn support() -> Option<bool> {
    REGISTRATION.with_borrow(|registration| {
        let registration = registration.as_ref()?;
        registration.client.try_get_client()?;
        Some(registration.supported)
    })
}

/// Applies the application's switch on the next idle turn of the event loop, so a call from
/// inside a Wayland event handler does not borrow the client twice.
pub(crate) fn enabled_changed() {
    REGISTRATION.with_borrow(|registration| {
        let Some(registration) = registration else {
            return;
        };
        let client = registration.client.clone();
        registration.loop_handle.insert_idle(move |_| {
            let Some(client) = client.try_get_client() else {
                return;
            };
            let enabled = crate::linux::keyboard_shortcuts_inhibit::enabled();
            match client.try_borrow_mut() {
                Ok(mut state) => state.set_shortcuts_inhibit_enabled(enabled),
                Err(_) => log::warn!("keyboard shortcuts inhibit: Wayland client busy"),
            }
        });
    });
}

/// The inhibitors of one Wayland connection, one per surface that was focused while the
/// feature was on (see `shortcuts_inhibit_state`).
pub(crate) struct ShortcutsInhibitor {
    manager: Option<ZwpKeyboardShortcutsInhibitManagerV1>,
    state: InhibitState<ObjectId>,
    focused: Option<wl_surface::WlSurface>,
    inhibitors: Vec<(ObjectId, ZwpKeyboardShortcutsInhibitorV1)>,
}

impl ShortcutsInhibitor {
    pub(crate) fn new(manager: Option<ZwpKeyboardShortcutsInhibitManagerV1>) -> Self {
        let supported = manager.is_some();
        Self {
            manager,
            state: InhibitState::new(
                crate::linux::keyboard_shortcuts_inhibit::enabled(),
                supported,
            ),
            focused: None,
            inhibitors: Vec::new(),
        }
    }

    pub(crate) fn set_enabled<D>(
        &mut self,
        enabled: bool,
        seat: &wl_seat::WlSeat,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> + 'static,
    {
        let change = self.state.set_enabled(enabled);
        self.apply(change, seat, qh);
    }

    pub(crate) fn focus_entered<D>(
        &mut self,
        surface: &wl_surface::WlSurface,
        seat: &wl_seat::WlSeat,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> + 'static,
    {
        self.focused = Some(surface.clone());
        let change = self.state.focus_entered(surface.id());
        self.apply(change, seat, qh);
    }

    pub(crate) fn focus_left(&mut self, surface_id: &ObjectId) {
        self.forget_focus(surface_id);
        self.state.focus_left(surface_id);
    }

    /// Destroys the inhibitor of a surface that is about to be destroyed.
    pub(crate) fn surface_destroyed(&mut self, surface_id: &ObjectId) {
        self.forget_focus(surface_id);
        let change = self.state.surface_destroyed(surface_id);
        self.release(&change.release);
    }

    fn forget_focus(&mut self, surface_id: &ObjectId) {
        if self
            .focused
            .as_ref()
            .is_some_and(|surface| surface.id() == *surface_id)
        {
            self.focused = None;
        }
    }

    fn release(&mut self, surface_ids: &[ObjectId]) {
        self.inhibitors.retain(|(surface_id, inhibitor)| {
            let keep = !surface_ids.contains(surface_id);
            if !keep {
                inhibitor.destroy();
            }
            keep
        });
    }

    fn apply<D>(
        &mut self,
        change: InhibitChange<ObjectId>,
        seat: &wl_seat::WlSeat,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> + 'static,
    {
        self.release(&change.release);
        let Some(surface_id) = change.request else {
            return;
        };
        let (Some(manager), Some(surface)) = (&self.manager, &self.focused) else {
            return;
        };
        if surface.id() == surface_id {
            let inhibitor = manager.inhibit_shortcuts(surface, seat, qh, ());
            self.inhibitors.push((surface_id, inhibitor));
        }
    }
}

delegate_noop!(WaylandClientStatePtr: ignore ZwpKeyboardShortcutsInhibitManagerV1);

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active => {
                log::debug!("compositor shortcuts inhibited");
            }
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive => {
                log::debug!("compositor shortcuts restored");
            }
            _ => {}
        }
    }
}
