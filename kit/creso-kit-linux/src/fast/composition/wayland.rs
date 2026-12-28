// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The input and raw handles of the surfaces popups are drawn in on Wayland
//! (`fast::popup_host::wayland`).

use std::{cell::RefMut, ffi::c_void};

use anyhow::Context as _;
use std::collections::HashMap;
use wayland_backend::client::ObjectId;
use wayland_client::{Proxy, protocol::wl_surface};

use crate::linux::wayland::window::{RawWindow, WaylandWindowStatePtr};
use crate::linux::{WaylandClientState, WaylandClientStatePtr, get_window};
use gpui::{Pixels, Point};

/// The popup surfaces that deliver pointer input to their window,
/// by `wl_surface`. Kept by the Wayland client.
#[derive(Default)]
pub(crate) struct InputSurfaces {
    surfaces: HashMap<ObjectId, InputSurface>,
    focused: Option<ObjectId>,
}
struct InputSurface {
    window: WaylandWindowStatePtr,
    /// Where a popup's surface is in the window's coordinates.
    origin: Point<Pixels>,
}

/// Routes the pointer input of popup surface `surface_id`, whose content
/// starts at `origin` in `window`'s coordinates, to `window`
/// (`fast::popup_host::wayland`).
pub(crate) fn route_popup(
    client: &WaylandClientStatePtr,
    surface_id: ObjectId,
    window: &WaylandWindowStatePtr,
    origin: Point<Pixels>,
) {
    client
        .get_client()
        .borrow_mut()
        .fast_composition_input_surfaces
        .surfaces
        .insert(
            surface_id,
            InputSurface {
                window: window.clone(),
                origin,
            },
        );
}

/// Stops routing the pointer input of popup surface `surface_id`.
pub(crate) fn unroute_popup(client: &WaylandClientStatePtr, surface_id: &ObjectId) {
    client.unregister_composition_input_surface(surface_id);
}

/// Resolves the window receiving pointer input on `surface_id`, which may be
/// one of its popups.
pub(crate) fn get_input_window(
    state: &mut RefMut<WaylandClientState>,
    surface_id: &ObjectId,
) -> Option<WaylandWindowStatePtr> {
    get_window(state, surface_id).or_else(|| {
        state
            .fast_composition_input_surfaces
            .surfaces
            .get(surface_id)
            .map(|surface| surface.window.clone())
    })
}

/// Translates coordinates in a popup's surface into its window's.
pub(crate) fn pointer_position(
    state: &mut WaylandClientState,
    surface: Option<&ObjectId>,
    position: Point<Pixels>,
) -> Point<Pixels> {
    let input = &mut state.fast_composition_input_surfaces;
    if let Some(surface) = surface {
        input.focused = Some(surface.clone());
    }
    let Some(surface) = input.focused.as_ref().and_then(|id| input.surfaces.get(id)) else {
        return position;
    };
    position + surface.origin
}

/// Forgets the input surfaces of a window that closed.
pub(crate) fn forget_input_surfaces(
    state: &mut WaylandClientState,
    closed_window: &WaylandWindowStatePtr,
) {
    crate::fast::popup_host::wayland::window_closed(closed_window);
    state
        .fast_composition_input_surfaces
        .surfaces
        .retain(|_, surface| !surface.window.ptr_eq(closed_window));
}

impl WaylandClientStatePtr {
    fn unregister_composition_input_surface(&self, surface_id: &ObjectId) {
        self.get_client()
            .borrow_mut()
            .fast_composition_input_surfaces
            .surfaces
            .remove(surface_id);
    }
}

pub(crate) fn raw_window(surface: &wl_surface::WlSurface) -> anyhow::Result<RawWindow> {
    Ok(RawWindow {
        window: surface.id().as_ptr().cast::<c_void>(),
        display: surface
            .backend()
            .upgrade()
            .context("Wayland connection closed")?
            .display_ptr()
            .cast::<c_void>(),
    })
}
