// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Popups shown beyond a window on Wayland.
//!
//! A Wayland client knows nothing of the screen, so the compositor places
//! popups (`PlatformPopupHost::places_popups`). Each is an `xdg_popup`
//! without a grab, so the keyboard stays with the window, whose parent is the
//! window's `xdg_surface` (or the popup it was opened from). Its positioner
//! asks for the frame GPUI laid it out at: for a popup `anchored` placed, as
//! the point of what it is attached to and the side it opens on, which the
//! compositor may flip, slide or resize into view
//! (`gpui::AnchoredPlacement`); any other popup exactly where it is. Nothing
//! is drawn before the first configure; each configure tells GPUI where the
//! popup went, which moves its content there in the frame it asks for. One
//! that leaves the popup where it was drawn for asks for no frame.
//!
//! Its input region is what can be hit in it, and its pointer input is the
//! window's, moved by where its content is in the window. The window losing
//! the keyboard (to another window of this application or another client),
//! or the compositor dismissing a popup, hands the popups the press they
//! could not see.

use std::cell::RefCell;

use gpui::{
    Anchor, AnchoredPlacement, Bounds, DevicePixels, Pixels, PlatformPopupHost,
    PlatformWindow as _, PopupFrame, Scene, Size, WindowVisibility, point, px, size,
};
use gpui_renderer_wgpu::{WgpuRenderer, WgpuSurfaceConfig, wgpu};
use gpui_util::ResultExt as _;
use gpui_util::collections::FxHashMap;
use wayland_backend::client::ObjectId;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, protocol::wl_surface};
use wayland_protocols::{
    wp::viewporter::client::wp_viewport,
    xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface},
};

use crate::{
    fast::{
        composition::wayland::{raw_window, route_popup, unroute_popup},
        present_changes,
    },
    linux::{
        WaylandClientStatePtr,
        wayland::window::{WaylandWindow, WaylandWindowStatePtr},
    },
};

/// The most renderers of hidden popups a window keeps for its next ones.
const SPARE_RENDERERS: usize = 4;

/// Popup buffers are whole steps of this many device pixels wide.
///
/// Mesa's Intel driver ends a compressed buffer with the last tile in use, but its rows are four
/// tiles (512 bytes) apart. A narrower last row makes a small buffer shorter than its row length
/// times its height, and wlroots then ends the connection, and the app with it. 128 pixels of
/// 4 bytes, and of more, fill the rows.
const BUFFER_WIDTH_STEP: i32 = 128;

thread_local! {
    /// The popups of each window, by its `wl_surface`.
    static HOSTS: RefCell<FxHashMap<ObjectId, Host>> = RefCell::default();
}

struct Host {
    window: WaylandWindowStatePtr,
    client: WaylandClientStatePtr,
    shown: FxHashMap<u64, Popup>,
    /// Where the compositor placed popups, until GPUI asks.
    placements: FxHashMap<u64, (Bounds<Pixels>, Bounds<Pixels>)>,
    spare: Vec<WgpuRenderer>,
}

struct Popup {
    surface: wl_surface::WlSurface,
    viewport: Option<wp_viewport::WpViewport>,
    xdg_surface: xdg_surface::XdgSurface,
    xdg_popup: xdg_popup::XdgPopup,
    renderer: Option<WgpuRenderer>,
    parent: Option<u64>,
    /// The frame last presented, in window coordinates.
    presented: PopupFrame,
    /// What the positioner last asked for.
    asked: Request,
    /// Where the compositor placed it, in window coordinates, once it did.
    placed: Option<Bounds<Pixels>>,
    /// The placement the last `xdg_popup.configure` gave, until its
    /// `xdg_surface.configure`.
    pending: Option<Bounds<Pixels>>,
    next_token: u32,
}

/// What a popup's protocol objects carry, to find it again.
#[derive(Clone)]
pub(crate) struct PopupKey {
    window: ObjectId,
    popup: u64,
}

impl PlatformPopupHost for WaylandWindow {
    fn popup_room(&self, _: gpui::Point<Pixels>) -> Option<Bounds<Pixels>> {
        None
    }

    fn places_popups(&self) -> bool {
        true
    }

    fn present_popup(&self, popup: &PopupFrame, scene: &Scene) {
        present(self, popup, scene).log_err();
    }

    fn hide_popup(&self, popup: u64) {
        let key = self.borrow().surface.id();
        let client = self.borrow().client.clone();
        HOSTS.with_borrow_mut(|hosts| {
            if let Some(host) = hosts.get_mut(&key) {
                hide(host, &client, popup);
            }
        });
    }

    fn take_popup_placement(&self, popup: u64) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let key = self.borrow().surface.id();
        HOSTS.with_borrow_mut(|hosts| hosts.get_mut(&key)?.placements.remove(&popup))
    }
}

/// Hides `popup` and, first, the popups opened from it: a popup goes before
/// its parent.
fn hide(host: &mut Host, client: &WaylandClientStatePtr, popup: u64) {
    let children: Vec<u64> = host
        .shown
        .iter()
        .filter(|(_, shown)| shown.parent == Some(popup))
        .map(|(id, _)| *id)
        .collect();
    for child in children {
        hide(host, client, child);
    }
    host.placements.remove(&popup);
    let Some(mut popup) = host.shown.remove(&popup) else {
        return;
    };
    unroute_popup(client, &popup.surface.id());
    if let Some(mut renderer) = popup.renderer.take() {
        // Released before the surface it presents to.
        renderer.unconfigure_surface();
        if host.spare.len() < SPARE_RENDERERS && !renderer.device_lost() {
            host.spare.push(renderer);
        } else {
            renderer.destroy();
        }
    }
    popup.xdg_popup.destroy();
    popup.xdg_surface.destroy();
    if let Some(viewport) = popup.viewport.take() {
        viewport.destroy();
    }
    popup.surface.destroy();
}

fn present(window: &WaylandWindow, frame: &PopupFrame, scene: &Scene) -> anyhow::Result<()> {
    let key = window.borrow().surface.id();
    let scale = window.scale_factor();
    let client = window.borrow().client.clone();
    let mut taken = HOSTS.with_borrow_mut(|hosts| {
        let host = hosts.entry(key.clone()).or_insert_with(|| Host {
            window: window.0.clone(),
            client: client.clone(),
            shown: FxHashMap::default(),
            placements: FxHashMap::default(),
            spare: Vec::new(),
        });
        host.shown.remove(&frame.id())
    });
    let popup = match taken.take() {
        Some(mut popup) => {
            redraw(window, &client, &mut popup, frame, scene, scale).log_err();
            popup
        }
        None => open(window, &key, frame)?,
    };
    HOSTS.with_borrow_mut(|hosts| {
        if let Some(host) = hosts.get_mut(&key) {
            host.shown.insert(frame.id(), popup);
        }
    });
    Ok(())
}

/// Makes the popup's surface and role and commits it without a buffer:
/// it is drawn once the compositor configured it.
fn open(window: &WaylandWindow, key: &ObjectId, frame: &PopupFrame) -> anyhow::Result<Popup> {
    let state = window.borrow();
    let globals = &state.globals;
    let (parent_xdg, parent_origin) = parent_of(window, key, frame);
    let surface = globals.compositor.create_surface(&globals.qh, ());
    let viewport = globals
        .viewporter
        .as_ref()
        .map(|viewporter| viewporter.get_viewport(&surface, &globals.qh, ()));
    let popup_key = PopupKey {
        window: key.clone(),
        popup: frame.id(),
    };
    let xdg_surface = globals
        .wm_base
        .get_xdg_surface(&surface, &globals.qh, popup_key.clone());
    let request = request(frame);
    let positioner = positioner(globals, &request, parent_origin);
    let xdg_popup = xdg_surface.get_popup(Some(&parent_xdg), &positioner, &globals.qh, popup_key);
    positioner.destroy();
    // Once the surface has its role, before its first commit.
    set_geometry(&xdg_surface, &request);
    surface.commit();
    Ok(Popup {
        surface,
        viewport,
        xdg_surface,
        xdg_popup,
        renderer: None,
        parent: frame.parent(),
        presented: frame.clone(),
        asked: request,
        placed: None,
        pending: None,
        next_token: 0,
    })
}

/// The `xdg_surface` a popup opens from, and where its window geometry is
/// in the window's coordinates.
fn parent_of(
    window: &WaylandWindow,
    key: &ObjectId,
    frame: &PopupFrame,
) -> (xdg_surface::XdgSurface, gpui::Point<Pixels>) {
    let parent = frame.parent().and_then(|parent| {
        HOSTS.with_borrow(|hosts| {
            let popup = hosts.get(key)?.shown.get(&parent)?;
            let origin = popup.placed.unwrap_or(popup.asked.geometry).origin;
            Some((popup.xdg_surface.clone(), origin))
        })
    });
    match parent {
        Some((xdg_surface, origin)) => (xdg_surface, origin),
        None => (window.0.xdg_surface(), window.0.window_geometry().origin),
    }
}

/// What a popup is placed from, every time, never from where the compositor
/// placed it before: where GPUI laid it out (without the shift following the
/// last placement), in window coordinates.
#[derive(Clone, PartialEq)]
struct Request {
    /// The box the compositor places, the popup's window geometry: the bounds
    /// `anchored` laid itself out at, or the whole frame.
    geometry: Bounds<Pixels>,
    /// The popup's surface, around it: shadows and room for motion.
    frame: Bounds<Pixels>,
    anchored: Option<AnchoredPlacement>,
}

fn request(frame: &PopupFrame) -> Request {
    let shift = frame
        .anchored()
        .map_or_else(gpui::Point::default, |anchored| anchored.shift);
    let bounds = frame.bounds();
    let laid_out = Bounds::new(bounds.origin - shift, bounds.size);
    let anchored = frame.anchored().map(|anchored| AnchoredPlacement {
        shift: gpui::Point::default(),
        ..*anchored
    });
    let geometry = anchored
        .map(|anchored| anchored.bounds.intersect(&laid_out))
        .filter(|geometry| geometry.size.width > px(0.) && geometry.size.height > px(0.))
        .unwrap_or(laid_out);
    Request {
        geometry,
        frame: laid_out,
        anchored,
    }
}

/// Sets the popup's window geometry to the box the compositor places, in its
/// surface's coordinates.
fn set_geometry(xdg_surface: &xdg_surface::XdgSurface, request: &Request) {
    let local = request.geometry.origin - request.frame.origin;
    xdg_surface.set_window_geometry(
        local.x.as_f32().round() as i32,
        local.y.as_f32().round() as i32,
        (request.geometry.size.width.as_f32().round() as i32).max(1),
        (request.geometry.size.height.as_f32().round() as i32).max(1),
    );
}

/// A positioner that, unconstrained, puts the popup's window geometry where
/// GPUI laid it out: for a popup `anchored` placed, attached as it is, for any
/// other exactly there. Relative to the parent's window geometry at
/// `parent_origin`.
fn positioner(
    globals: &crate::linux::Globals,
    request: &Request,
    parent_origin: gpui::Point<Pixels>,
) -> xdg_positioner::XdgPositioner {
    let positioner = globals.wm_base.create_positioner(&globals.qh, ());
    let geometry = request.geometry;
    positioner.set_size(
        (geometry.size.width.as_f32().round() as i32).max(1),
        (geometry.size.height.as_f32().round() as i32).max(1),
    );
    let (target, target_anchor, gravity, adjustment, offset) = match &request.anchored {
        Some(anchored) => (
            anchored.target,
            anchored.target_anchor,
            gravity(anchored.anchor),
            adjustment(anchored),
            anchored.offset,
        ),
        None => (
            Bounds::new(geometry.origin, size(px(1.), px(1.))),
            Anchor::TopLeft,
            xdg_positioner::Gravity::BottomRight,
            xdg_positioner::ConstraintAdjustment::None,
            gpui::Point::default(),
        ),
    };
    // An anchor rectangle needs a size; it is relative to the parent.
    positioner.set_anchor_rect(
        (target.origin.x - parent_origin.x).as_f32().round() as i32,
        (target.origin.y - parent_origin.y).as_f32().round() as i32,
        (target.size.width.as_f32().round() as i32).max(1),
        (target.size.height.as_f32().round() as i32).max(1),
    );
    positioner.set_anchor(anchor(target_anchor));
    positioner.set_gravity(gravity);
    positioner.set_constraint_adjustment(adjustment);
    positioner.set_offset(
        offset.x.as_f32().round() as i32,
        offset.y.as_f32().round() as i32,
    );
    if positioner.version() >= 3 {
        positioner.set_reactive();
    }
    positioner
}

fn anchor(anchor: Anchor) -> xdg_positioner::Anchor {
    match anchor {
        Anchor::TopLeft => xdg_positioner::Anchor::TopLeft,
        Anchor::TopRight => xdg_positioner::Anchor::TopRight,
        Anchor::BottomLeft => xdg_positioner::Anchor::BottomLeft,
        Anchor::BottomRight => xdg_positioner::Anchor::BottomRight,
        Anchor::TopCenter => xdg_positioner::Anchor::Top,
        Anchor::BottomCenter => xdg_positioner::Anchor::Bottom,
        Anchor::LeftCenter => xdg_positioner::Anchor::Left,
        Anchor::RightCenter => xdg_positioner::Anchor::Right,
    }
}

/// The direction a popup extends from the point it is attached at, its
/// own `anchor` being there.
fn gravity(anchor: Anchor) -> xdg_positioner::Gravity {
    match anchor {
        Anchor::TopLeft => xdg_positioner::Gravity::BottomRight,
        Anchor::TopRight => xdg_positioner::Gravity::BottomLeft,
        Anchor::BottomLeft => xdg_positioner::Gravity::TopRight,
        Anchor::BottomRight => xdg_positioner::Gravity::TopLeft,
        Anchor::TopCenter => xdg_positioner::Gravity::Bottom,
        Anchor::BottomCenter => xdg_positioner::Gravity::Top,
        Anchor::LeftCenter => xdg_positioner::Gravity::Right,
        Anchor::RightCenter => xdg_positioner::Gravity::Left,
    }
}

fn adjustment(anchored: &AnchoredPlacement) -> xdg_positioner::ConstraintAdjustment {
    use xdg_positioner::ConstraintAdjustment as Adjust;
    // Moved, never resized: GPUI draws a popup at the size it laid it out at.
    let mut adjustment = Adjust::FlipX | Adjust::FlipY;
    if anchored.slide {
        adjustment |= Adjust::SlideX | Adjust::SlideY;
    }
    adjustment
}

/// Draws a configured popup again, asking the compositor to place it again
/// first if GPUI moved or resized it.
fn redraw(
    window: &WaylandWindow,
    client: &WaylandClientStatePtr,
    popup: &mut Popup,
    frame: &PopupFrame,
    scene: &Scene,
    scale: f32,
) -> anyhow::Result<()> {
    popup.presented = frame.clone();
    if popup.placed.is_none() {
        // Not configured yet: nothing may be drawn.
        return Ok(());
    }
    // Laid out anew (moved, resized, attached elsewhere): placed again, from
    // the layout.
    let asked = request(frame);
    if asked != popup.asked {
        popup.asked = asked;
        if popup.xdg_popup.version() >= 3 {
            let key = window.borrow().surface.id();
            let (_, parent_origin) = parent_of(window, &key, frame);
            let positioner = positioner(&window.borrow().globals, &popup.asked, parent_origin);
            popup.next_token += 1;
            popup.xdg_popup.reposition(&positioner, popup.next_token);
            positioner.destroy();
        }
    }
    let bounds = frame.bounds();
    let device = size(
        DevicePixels(((bounds.size.width.as_f32() * scale).round() as i32).max(1)),
        DevicePixels(((bounds.size.height.as_f32() * scale).round() as i32).max(1)),
    );
    let buffer = if popup.viewport.is_some() {
        buffer_size(device)
    } else {
        // Nothing could hide the rest of a wider buffer.
        device
    };
    let config = WgpuSurfaceConfig {
        size: buffer,
        transparent: true,
        preferred_present_mode: Some(wgpu::PresentMode::Mailbox),
    };
    if popup
        .renderer
        .as_ref()
        .is_some_and(WgpuRenderer::device_lost)
        && let Some(mut lost) = popup.renderer.take()
    {
        lost.destroy();
    }
    let window_lost = |window: &WaylandWindow| {
        let state = window.borrow();
        state
            .renderer
            .as_ref()
            .is_some_and(WgpuRenderer::device_lost)
    };
    if window_lost(window) {
        // The window gets a new device and is then drawn again with its popups.
        return Ok(());
    }
    let renderer = match popup.renderer.take() {
        Some(mut renderer) => {
            renderer.update_drawable_size(buffer);
            renderer
        }
        None => {
            let raw = raw_window(&popup.surface)?;
            let key = window.borrow().surface.id();
            let spare = HOSTS.with_borrow_mut(|hosts| hosts.get_mut(&key)?.spare.pop());
            match spare.filter(|spare| !spare.device_lost()) {
                Some(mut spare) => {
                    spare.replace_surface_sharing_context(&raw, config)?;
                    spare
                }
                None => {
                    let state = window.borrow();
                    let renderer = state
                        .renderer
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("the window has no renderer"))?;
                    renderer.new_sharing_atlas(&raw, config)?
                }
            }
        }
    };
    let renderer = popup.renderer.insert(renderer);
    match &popup.viewport {
        Some(viewport) => {
            // Only the popup's own part of its buffer, which is no larger than a texture can be.
            let largest = f64::from(renderer.max_texture_size());
            viewport.set_source(
                0.,
                0.,
                f64::from(device.width.0).min(largest),
                f64::from(device.height.0).min(largest),
            );
            viewport.set_destination(
                (bounds.size.width.as_f32().round() as i32).max(1),
                (bounds.size.height.as_f32().round() as i32).max(1),
            );
        }
        None => popup.surface.set_buffer_scale(scale.ceil().max(1.) as i32),
    }
    let globals = &window.borrow().globals;
    let region = globals.compositor.create_region(&globals.qh, ());
    for input in frame.input_regions() {
        let x = (input.origin.x - bounds.origin.x).as_f32().floor() as i32;
        let y = (input.origin.y - bounds.origin.y).as_f32().floor() as i32;
        let right = (input.right() - bounds.origin.x).as_f32().ceil() as i32;
        let bottom = (input.bottom() - bounds.origin.y).as_f32().ceil() as i32;
        region.add(x, y, right - x, bottom - y);
    }
    popup.surface.set_input_region(Some(&region));
    region.destroy();
    route_popup(client, popup.surface.id(), &window.0, bounds.origin);
    // With every buffer: a compositor may drop the geometry the first,
    // buffer-less commit carried, which lies outside an empty surface.
    set_geometry(&popup.xdg_surface, &popup.asked);
    // Nothing asks for the popup's frame again, so a failed one is tried once more at once.
    let mut draw =
        || present_changes::draw(renderer, &popup.surface, WindowVisibility::Visible, scene);
    let drawn = draw() || draw();
    if !drawn && let Some(viewport) = &popup.viewport {
        // The surface keeps its last buffer. A part that reaches beyond it would end the
        // connection with the next commit, so show all of it.
        viewport.set_source(-1., -1., -1., -1.);
    }
    Ok(())
}

/// The size of the buffer for a popup of `content` size: as wide as [`BUFFER_WIDTH_STEP`] asks for.
fn buffer_size(content: Size<DevicePixels>) -> Size<DevicePixels> {
    let steps = (content.width.0.max(1) - 1) / BUFFER_WIDTH_STEP + 1;
    size(
        DevicePixels(steps.saturating_mul(BUFFER_WIDTH_STEP)),
        content.height,
    )
}

impl Dispatch<xdg_popup::XdgPopup, PopupKey> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        key: &PopupKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => {
                HOSTS.with_borrow_mut(|hosts| {
                    let Some(host) = hosts.get(&key.window) else {
                        return;
                    };
                    let parent_origin = host
                        .shown
                        .get(&key.popup)
                        .and_then(|popup| popup.parent)
                        .and_then(|parent| host.shown.get(&parent))
                        .map(|parent| parent.placed.unwrap_or(parent.asked.geometry).origin)
                        .unwrap_or_else(|| host.window.window_geometry().origin);
                    if let Some(popup) = hosts
                        .get_mut(&key.window)
                        .and_then(|host| host.shown.get_mut(&key.popup))
                    {
                        popup.pending = Some(Bounds::new(
                            point(
                                parent_origin.x + px(x as f32),
                                parent_origin.y + px(y as f32),
                            ),
                            size(px(width as f32), px(height as f32)),
                        ));
                    }
                });
            }
            // Dismissed by the compositor: as a press outside it.
            xdg_popup::Event::PopupDone => {
                let window =
                    HOSTS.with_borrow(|hosts| Some(hosts.get(&key.window)?.window.clone()));
                if let Some(window) = window {
                    window.handle_input(PopupFrame::outside_press());
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, PopupKey> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        key: &PopupKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_surface::Event::Configure { serial } = event else {
            return;
        };
        xdg_surface.ack_configure(serial);
        let window = HOSTS.with_borrow_mut(|hosts| {
            let host = hosts.get_mut(&key.window)?;
            let popup = host.shown.get_mut(&key.popup)?;
            let placed = popup.pending.take()?;
            popup.placed = Some(placed);
            // Against what was asked, so GPUI's content follows the latest
            // placement only.
            host.placements
                .insert(key.popup, (popup.asked.geometry, placed));
            if popup.renderer.is_some()
                && shows_placement(
                    popup.presented.anchored().map(|anchored| anchored.shift),
                    popup.asked.geometry,
                    placed,
                )
            {
                // The answer to a reposition takes effect with a commit.
                popup.surface.commit();
                return None;
            }
            Some(host.window.clone())
        });
        // Drawn, at the place it got, in the frame this asks for.
        if let Some(window) = window {
            window.request_redraw();
        }
    }
}

/// Whether the frame a popup shows was already drawn for the place the
/// compositor gave it, `asked` for by the layout: then GPUI has nothing to
/// move. A popup nothing anchored does not follow its placement.
fn shows_placement(
    anchored_shift: Option<gpui::Point<Pixels>>,
    asked: Bounds<Pixels>,
    placed: Bounds<Pixels>,
) -> bool {
    anchored_shift.is_none_or(|shift| shift == placed.origin - asked.origin)
}

/// Forwarded to by `WaylandWindowStatePtr::set_focused`: a window that lost
/// the keyboard hands its popups the press they could not see.
pub(crate) fn activated(window: &WaylandWindowStatePtr, active: bool) {
    if active {
        return;
    }
    let shown = HOSTS.with_borrow(|hosts| {
        hosts
            .values()
            .any(|host| host.window.ptr_eq(window) && !host.shown.is_empty())
    });
    if shown {
        window.handle_input(PopupFrame::outside_press());
    }
}

/// Forwarded to by `fast::composition::wayland` as a window closes: its
/// popups go with it.
/// Call it before the window's own surface is destroyed and without the client or the window
/// borrowed.
pub(crate) fn window_closed(window: &WaylandWindowStatePtr) {
    let key = HOSTS.with_borrow(|hosts| {
        hosts
            .iter()
            .find(|(_, host)| host.window.ptr_eq(window))
            .map(|(key, _)| key.clone())
    });
    let Some(key) = key else {
        return;
    };
    let Some(mut host) = HOSTS.with_borrow_mut(|hosts| hosts.remove(&key)) else {
        return;
    };
    let client = host.client.clone();
    let ids: Vec<u64> = host.shown.keys().copied().collect();
    for id in ids {
        hide(&mut host, &client, id);
    }
    for mut renderer in host.spare.drain(..) {
        renderer.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes of the pixels in a buffer as Mesa's Intel driver lays it out: tiles of 128 bytes and
    /// 32 rows, rows of tiles in fours, and nothing after the last tile in use. And the bytes
    /// wlroots wants a buffer to have.
    fn intel_bytes(size: Size<DevicePixels>) -> (i32, i32) {
        let (tiles, rows) = ((size.width.0 * 4 + 127) / 128, (size.height.0 + 31) / 32);
        let row = (tiles + 3) / 4 * 4;
        (((rows - 1) * row + tiles) * 4096, row * 128 * size.height.0)
    }

    #[test]
    fn a_popup_buffer_is_as_long_as_its_rows_say() {
        let pixels = |width, height| size(DevicePixels(width), DevicePixels(height));
        // As measured with Mesa 26.3.1: what the first plane had and what Sway asked for.
        assert_eq!(intel_bytes(pixels(148, 95)), (86016, 97280));
        assert_eq!(intel_bytes(pixels(263, 95)), (135168, 145920));
        for width in 1..=1200 {
            for height in [1, 31, 32, 33, 95, 96, 400] {
                let content = pixels(width, height);
                let buffer = buffer_size(content);
                let (has, asked) = intel_bytes(buffer);
                assert!(has >= asked, "{content:?} is drawn in {buffer:?}");
                assert!(
                    buffer.width >= content.width
                        && buffer.width.0 < content.width.0 + BUFFER_WIDTH_STEP
                        && buffer.height == content.height,
                    "{content:?} is drawn in {buffer:?}"
                );
            }
        }
    }

    #[test]
    fn a_popup_is_drawn_again_only_when_placed_elsewhere_than_drawn() {
        let at = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), size(px(200.), px(100.)));
        let shift = |x: f32, y: f32| Some(point(px(x), px(y)));
        // Where it was asked for, and drawn there.
        assert!(shows_placement(shift(0., 0.), at(10., 20.), at(10., 20.)));
        // Moved along with what it is attached to, still flipped above it.
        assert!(shows_placement(
            shift(0., -120.),
            at(10., 40.),
            at(10., -80.)
        ));
        // Flipped just now, and back.
        assert!(!shows_placement(shift(0., 0.), at(10., 40.), at(10., -80.)));
        assert!(!shows_placement(
            shift(0., -120.),
            at(10., 20.),
            at(10., 20.)
        ));
        // Nothing anchored it: its content stays where it was laid out.
        assert!(shows_placement(None, at(10.4, 20.), at(10., 20.)));
    }
}
