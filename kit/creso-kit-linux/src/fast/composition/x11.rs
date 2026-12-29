// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The windows popups are drawn in on X11 (`fast::popup_host::x11`):
//! transparent override-redirect windows, which a compositing manager blends
//! over what is below them. Their input is delivered to the window they
//! belong to.
//!
//! They are children of the root, so they are stacked above the root's child holding
//! the window: the window itself, or the frame a reparenting window manager
//! put it in. They are restacked when one is shown, when the window manager
//! restacks that top-level window and when the window is activated, not on
//! every frame.

use std::{cell::RefCell, num::NonZeroU32, ptr::NonNull, rc::Rc};

use anyhow::Context as _;
use gpui::{Bounds, DevicePixels, Point, Size};
use gpui_renderer_wgpu::{WgpuRenderer, WgpuSurfaceConfig, wgpu};
use gpui_util::ResultExt as _;
use gpui_util::collections::FxHashMap;
use raw_window_handle as rwh;
use x11rb::{
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        shape::{self, ConnectionExt as _},
        xinput::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
    },
    xcb_ffi::XCBConnection,
};

use super::x11_raw_window::RawWindow;
use crate::linux::{
    X11WindowStatePtr, XINPUT_ALL_DEVICE_GROUPS, check_reply, get_reply, xcb_flush,
};

/// An X11 window's composition state, held by `X11WindowState`.
pub(crate) struct Composition(Rc<RefCell<X11Composition>>);

impl Composition {
    pub(crate) fn new(
        xcb: &Rc<XCBConnection>,
        x_window: xproto::Window,
        depth: u8,
        visual_id: u32,
    ) -> Self {
        Self(Rc::new(RefCell::new(X11Composition {
            xcb: xcb.clone(),
            x_window,
            depth,
            visual_id,
            overlay: Overlay::Unknown,
        })))
    }

    /// Destroys the window's popups and frees what they were made with;
    /// called when the window is dropped, before its renderer and X window
    /// are destroyed.
    pub(crate) fn destroy(&self) {
        self.0.borrow_mut().destroy();
    }

    /// What a popup window of the window is made with: the window's ARGB
    /// visual, when a compositing manager blends such windows.
    pub(crate) fn popup_visual(&self) -> Option<PopupVisual> {
        let mut composition = self.0.borrow_mut();
        if !composition.overlay_supported() {
            return None;
        }
        let Overlay::Supported { root, colormap } = composition.overlay else {
            return None;
        };
        Some(PopupVisual {
            root,
            colormap,
            depth: composition.depth,
            visual_id: composition.visual_id,
        })
    }
}

/// The visual and colormap popup windows are made with
/// (`fast::popup_host::x11`), and the root window they are children of.
#[derive(Clone, Copy)]
pub(crate) struct PopupVisual {
    pub(crate) root: xproto::Window,
    pub(crate) colormap: xproto::Colormap,
    pub(crate) depth: u8,
    pub(crate) visual_id: u32,
}

struct X11Composition {
    xcb: Rc<XCBConnection>,
    x_window: xproto::Window,
    depth: u8,
    visual_id: u32,
    overlay: Overlay,
}

fn x11_rectangle(bounds: Bounds<DevicePixels>) -> xproto::Rectangle {
    xproto::Rectangle {
        x: bounds.origin.x.0.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        y: bounds.origin.y.0.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        width: bounds.size.width.0.clamp(0, u16::MAX as i32) as u16,
        height: bounds.size.height.0.clamp(0, u16::MAX as i32) as u16,
    }
}

impl X11Composition {
    fn destroy(&mut self) {
        // Its popups go first: they are made with its colormap.
        crate::fast::popup_host::x11::destroyed(&self.xcb, self.x_window);
        STACKS.with_borrow_mut(|stacks| stacks.remove(&self.x_window));
        if let Overlay::Supported { colormap, .. } =
            std::mem::replace(&mut self.overlay, Overlay::Unknown)
        {
            check_reply(
                || "X11 FreeColormap for the overlay window failed.",
                self.xcb.free_colormap(colormap),
            )
            .log_err();
            xcb_flush(&self.xcb);
        }
    }

    /// Whether popups can go into overlay windows, deciding it the first time
    /// it is asked.
    fn overlay_supported(&mut self) -> bool {
        if matches!(self.overlay, Overlay::Unknown) {
            self.overlay = match self.detect_overlay_support() {
                Ok(Some((root, colormap))) => Overlay::Supported { root, colormap },
                Ok(None) => Overlay::Unsupported,
                Err(error) => {
                    log::warn!("X11 composition overlay window unavailable: {error:#}");
                    Overlay::Unsupported
                }
            };
        }
        matches!(self.overlay, Overlay::Supported { .. })
    }

    /// The root window and a colormap for an overlay window, if the window has
    /// an ARGB visual and a compositing manager blends such windows.
    fn detect_overlay_support(&self) -> anyhow::Result<Option<(xproto::Window, xproto::Colormap)>> {
        if self.depth != 32 {
            return Ok(None);
        }
        let root = get_reply(
            || "X11 GetGeometry for the composition window failed.",
            self.xcb.get_geometry(self.x_window),
        )?
        .root;
        let screen = self
            .xcb
            .setup()
            .roots
            .iter()
            .position(|screen| screen.root == root)
            .context("composition window is on an unknown screen")?;
        // XWayland always runs under a compositor, which may not claim the
        // X11 compositing manager selection.
        let composited = self
            .xcb
            .extension_information("XWAYLAND")
            .context("X11 QueryExtension for XWAYLAND failed")?
            .is_some()
            || {
                let atom = get_reply(
                    || "X11 InternAtom for the compositing manager selection failed.",
                    self.xcb
                        .intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()),
                )?
                .atom;
                get_reply(
                    || "X11 GetSelectionOwner for the compositing manager failed.",
                    self.xcb.get_selection_owner(atom),
                )?
                .owner
                    != x11rb::NONE
            };
        if !composited {
            return Ok(None);
        }
        let colormap = self.xcb.generate_id()?;
        check_reply(
            || "X11 CreateColormap for the overlay window failed.",
            self.xcb
                .create_colormap(xproto::ColormapAlloc::NONE, colormap, root, self.visual_id),
        )?;
        Ok(Some((root, colormap)))
    }
}

thread_local! {
    /// The popup windows, by X window, and the window each one's input goes to.
    static INPUT_WINDOWS: RefCell<FxHashMap<xproto::Window, InputWindow>> =
        RefCell::default();
}

struct InputWindow {
    window: X11WindowStatePtr,
    /// Where a popup window is in the window's coordinates.
    origin: Point<gpui::Pixels>,
}

/// Routes the pointer input of popup window `x_window`, at `origin` in
/// `window`'s coordinates, to `window` (`fast::popup_host::x11`).
pub(crate) fn route_popup(
    x_window: xproto::Window,
    window: &X11WindowStatePtr,
    origin: Point<gpui::Pixels>,
) {
    INPUT_WINDOWS.with(|windows| {
        windows.borrow_mut().insert(
            x_window,
            InputWindow {
                window: window.clone(),
                origin,
            },
        )
    });
}

/// The window that popup window `x_window` belongs to.
pub(crate) fn input_window(x_window: xproto::Window) -> Option<X11WindowStatePtr> {
    INPUT_WINDOWS.with(|windows| {
        windows
            .borrow()
            .get(&x_window)
            .map(|input| input.window.clone())
    })
}

pub(crate) fn pointer_window_id(x_window: xproto::Window) -> xproto::Window {
    input_window(x_window).map_or(x_window, |window| window.x_window)
}

/// `position` in window `x_window`, in the coordinates of the window it belongs to.
pub(crate) fn pointer_position(
    x_window: xproto::Window,
    position: Point<gpui::Pixels>,
) -> Point<gpui::Pixels> {
    INPUT_WINDOWS.with(|windows| {
        windows
            .borrow()
            .get(&x_window)
            .map_or(position, |input| position + input.origin)
    })
}

/// Whether a window can show popups in windows of their own.
enum Overlay {
    Unknown,
    Unsupported,
    Supported {
        root: xproto::Window,
        colormap: xproto::Colormap,
    },
}

/// A transparent override-redirect window kept over a window's area, drawn by
/// a renderer sharing the window's sprite atlas.
pub(crate) struct OverlayWindow {
    pub(crate) x_window: xproto::Window,
    pub(crate) renderer: WgpuRenderer,
    origin: Point<DevicePixels>,
    size: Size<DevicePixels>,
    input: Option<Vec<Bounds<DevicePixels>>>,
    mapped: bool,
}

impl OverlayWindow {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        xcb: &Rc<XCBConnection>,
        window_renderer: &WgpuRenderer,
        spare_renderer: Option<WgpuRenderer>,
        parent: xproto::Window,
        root: xproto::Window,
        colormap: xproto::Colormap,
        depth: u8,
        visual_id: u32,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<Self> {
        let x_window = xcb.generate_id()?;
        check_reply(
            || "X11 CreateWindow for the overlay window failed.",
            xcb.create_window(
                depth,
                x_window,
                root,
                0,
                0,
                size.width.0.max(1) as u16,
                size.height.0.max(1) as u16,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                visual_id,
                &xproto::CreateWindowAux::new()
                    .background_pixel(0)
                    .border_pixel(0)
                    .colormap(colormap)
                    .override_redirect(1),
            ),
        )?;
        let mut overlay = Self {
            x_window,
            renderer: match Self::create_renderer(
                xcb,
                window_renderer,
                spare_renderer,
                root,
                x_window,
                visual_id,
                size,
            ) {
                Ok(renderer) => renderer,
                Err(error) => {
                    check_reply(
                        || "X11 DestroyWindow for the overlay window failed.",
                        xcb.destroy_window(x_window),
                    )
                    .log_err();
                    return Err(error);
                }
            },
            origin: Point::default(),
            size,
            input: None,
            mapped: false,
        };
        overlay.set_popup_hints(xcb, parent)?;
        // An empty input shape until the first frame sets it from content.
        overlay.set_input(xcb, Vec::new())?;
        check_reply(
            || "X11 XiSelectEvents for the overlay window failed.",
            xcb.xinput_xi_select_events(
                x_window,
                &[xinput::EventMask {
                    deviceid: XINPUT_ALL_DEVICE_GROUPS,
                    mask: vec![
                        xinput::XIEventMask::MOTION
                            | xinput::XIEventMask::BUTTON_PRESS
                            | xinput::XIEventMask::BUTTON_RELEASE
                            | xinput::XIEventMask::ENTER
                            | xinput::XIEventMask::LEAVE,
                    ],
                }],
            ),
        )?;
        Ok(overlay)
    }

    /// Marks the window as a dropdown menu of `parent` that takes no input
    /// focus, as X11 popup menus are. Compositors that manage override-redirect
    /// windows otherwise focus it, which deactivates `parent` and closes GPUI's
    /// menus and popovers, or raise `parent` above it when `parent` floats.
    fn set_popup_hints(&self, xcb: &XCBConnection, parent: xproto::Window) -> anyhow::Result<()> {
        use x11rb::wrapper::ConnectionExt as _;

        self.set_window_type(xcb, "_NET_WM_WINDOW_TYPE_DROPDOWN_MENU")?;
        // WM_HINTS with only the input hint set, to false.
        const INPUT_HINT: u32 = 1;
        check_reply(
            || "X11 ChangeProperty WM_HINTS for the overlay window failed.",
            xcb.change_property32(
                xproto::PropMode::REPLACE,
                self.x_window,
                xproto::AtomEnum::WM_HINTS,
                xproto::AtomEnum::WM_HINTS,
                &[INPUT_HINT, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
        )?;
        check_reply(
            || "X11 ChangeProperty WM_TRANSIENT_FOR for the overlay window failed.",
            xcb.change_property32(
                xproto::PropMode::REPLACE,
                self.x_window,
                xproto::AtomEnum::WM_TRANSIENT_FOR,
                xproto::AtomEnum::WINDOW,
                &[parent],
            ),
        )
    }

    /// Sets the window's `_NET_WM_WINDOW_TYPE` to `window_type`.
    pub(crate) fn set_window_type(
        &self,
        xcb: &XCBConnection,
        window_type: &str,
    ) -> anyhow::Result<()> {
        use x11rb::wrapper::ConnectionExt as _;

        let atom = |name: &str| -> anyhow::Result<xproto::Atom> {
            Ok(get_reply(
                || format!("X11 InternAtom {name} for the overlay window failed."),
                xcb.intern_atom(false, name.as_bytes()),
            )?
            .atom)
        };
        check_reply(
            || "X11 ChangeProperty _NET_WM_WINDOW_TYPE for the overlay window failed.",
            xcb.change_property32(
                xproto::PropMode::REPLACE,
                self.x_window,
                atom("_NET_WM_WINDOW_TYPE")?,
                xproto::AtomEnum::ATOM,
                &[atom(window_type)?],
            ),
        )
    }

    fn create_renderer(
        xcb: &Rc<XCBConnection>,
        window_renderer: &WgpuRenderer,
        spare_renderer: Option<WgpuRenderer>,
        root: xproto::Window,
        x_window: xproto::Window,
        visual_id: u32,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<WgpuRenderer> {
        // The screen, for the display handle below.
        let screen = xcb
            .setup()
            .roots
            .iter()
            .position(|screen| screen.root == root)
            .context("overlay window is on an unknown screen")?;
        let raw_window = OverlayRawWindow {
            connection: xcb.clone(),
            screen,
            x_window,
            visual_id,
        };
        let config = WgpuSurfaceConfig {
            size,
            transparent: true,
            preferred_present_mode: Some(wgpu::PresentMode::Mailbox),
        };
        match spare_renderer {
            Some(mut renderer) => {
                renderer.replace_surface_sharing_context(&raw_window, config)?;
                Ok(renderer)
            }
            None => window_renderer.new_sharing_atlas(&raw_window, config),
        }
    }

    pub(crate) fn set_geometry(
        &mut self,
        xcb: &XCBConnection,
        origin: Point<DevicePixels>,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<()> {
        if (origin, size) == (self.origin, self.size) && self.mapped {
            return Ok(());
        }
        check_reply(
            || "X11 ConfigureWindow for the overlay window failed.",
            xcb.configure_window(
                self.x_window,
                &xproto::ConfigureWindowAux::new()
                    .x(origin.x.0)
                    .y(origin.y.0)
                    .width(size.width.0.max(1) as u32)
                    .height(size.height.0.max(1) as u32),
            ),
        )?;
        if size != self.size {
            self.renderer.update_drawable_size(size);
        }
        self.origin = origin;
        self.size = size;
        Ok(())
    }

    pub(crate) fn set_input(
        &mut self,
        xcb: &XCBConnection,
        input: Vec<Bounds<DevicePixels>>,
    ) -> anyhow::Result<()> {
        if self.input.as_ref() == Some(&input) {
            return Ok(());
        }
        check_reply(
            || "X11 ShapeRectangles input for the overlay window failed.",
            xcb.shape_rectangles(
                shape::SO::SET,
                shape::SK::INPUT,
                xproto::ClipOrdering::UNSORTED,
                self.x_window,
                0,
                0,
                &input.iter().copied().map(x11_rectangle).collect::<Vec<_>>(),
            ),
        )?;
        self.input = Some(input);
        Ok(())
    }

    /// Maps the window the first time it is called, stacked above the windows
    /// kept above window `owner`.
    pub(crate) fn map(&mut self, xcb: &XCBConnection, owner: xproto::Window) -> anyhow::Result<()> {
        if self.mapped {
            return Ok(());
        }
        stack(xcb, owner, self.x_window);
        check_reply(
            || "X11 MapWindow for the overlay window failed.",
            xcb.map_window(self.x_window),
        )?;
        xcb_flush(xcb);
        self.mapped = true;
        Ok(())
    }

    /// Destroys the window, returning its renderer with its surface released.
    pub(crate) fn destroy(mut self, xcb: &XCBConnection) -> WgpuRenderer {
        INPUT_WINDOWS.with(|windows| windows.borrow_mut().remove(&self.x_window));
        unstack(self.x_window);
        // Release the wgpu surface before the window it presents to.
        self.renderer.unconfigure_surface();
        check_reply(
            || "X11 DestroyWindow for the overlay window failed.",
            xcb.destroy_window(self.x_window),
        )
        .log_err();
        self.renderer
    }
}

/// What [`restore`] could make again.
pub(crate) enum Restored {
    /// The surface: the frame can be drawn.
    Surface,
    /// The device. The atlas is empty, so the scene has to be built again first.
    Device,
    /// Nothing yet, the next frame tries again.
    Nothing,
}

/// Makes the surface of `window` again after its device was lost or it gave its images back
/// while it was hidden.
pub(crate) fn restore(renderer: &mut WgpuRenderer, window: &RawWindow) -> Restored {
    if renderer.device_lost() {
        if renderer.recover(window) {
            return Restored::Device;
        }
    } else if renderer.restore_hidden(window) {
        return Restored::Surface;
    }
    Restored::Nothing
}

/// The overlay window's handle for creating its renderer's surface.
struct OverlayRawWindow {
    connection: Rc<XCBConnection>,
    screen: usize,
    x_window: xproto::Window,
    visual_id: u32,
}

impl rwh::HasWindowHandle for OverlayRawWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let _ = &self.connection;
        let window = NonZeroU32::new(self.x_window).ok_or(rwh::HandleError::Unavailable)?;
        let mut handle = rwh::XcbWindowHandle::new(window);
        handle.visual_id = NonZeroU32::new(self.visual_id);
        // SAFETY: The overlay window outlives its renderer, which is destroyed first.
        Ok(unsafe { rwh::WindowHandle::borrow_raw(handle.into()) })
    }
}

/// The same handle as the window's own, because the renderer's instance may have
/// none (`fast::vulkan_instance` in `creso-kit-wgpu`).
impl rwh::HasDisplayHandle for OverlayRawWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        let connection =
            as_raw_xcb_connection::AsRawXcbConnection::as_raw_xcb_connection(&*self.connection);
        let connection = NonNull::new(connection as *mut _).ok_or(rwh::HandleError::Unavailable)?;
        let handle = rwh::XcbDisplayHandle::new(Some(connection), self.screen as i32);
        // SAFETY: `self` keeps the connection open.
        Ok(unsafe { rwh::DisplayHandle::borrow_raw(handle.into()) })
    }
}

thread_local! {
    /// The windows kept above each window, by its X window.
    static STACKS: RefCell<FxHashMap<xproto::Window, Stack>> = RefCell::default();
}

/// The override-redirect windows kept above a window: its popups.
///
/// They are children of the root, so they can only be stacked relative to
/// another child of the root: the window's top-level window, which is the
/// window itself or, under a reparenting window manager, its frame. The window
/// manager restacks that window when the window is raised or activated, which
/// the windows are then restacked above.
#[derive(Default)]
struct Stack {
    /// The root's child holding the window, found when first needed and again
    /// after the window or it is reparented.
    top_level: Option<xproto::Window>,
    /// The window below the top-level window and its geometry, from its last
    /// `ConfigureNotify`.
    configured: Option<(xproto::Window, [i32; 4])>,
    /// Bottom to top: the popups in the order they were shown, so a submenu is
    /// above its menu.
    windows: Vec<xproto::Window>,
}

impl Stack {
    /// Restacks `self.windows[from..]`, each above the one before it, the
    /// first of them above the top-level window. When that fails, the
    /// top-level window is looked up again and it is tried once more.
    fn restack(&mut self, xcb: &XCBConnection, owner: xproto::Window, from: usize) {
        if from >= self.windows.len() {
            return;
        }
        if self.try_restack(xcb, owner, from).is_ok() {
            return;
        }
        self.top_level = None;
        self.configured = None;
        if let Err(error) = self.try_restack(xcb, owner, from) {
            log::warn!("X11 restacking the windows above a window failed: {error:#}");
        }
    }

    fn try_restack(
        &mut self,
        xcb: &XCBConnection,
        owner: xproto::Window,
        from: usize,
    ) -> anyhow::Result<()> {
        let top_level = match self.top_level {
            Some(top_level) => top_level,
            None => *self.top_level.insert(top_level(xcb, owner)?),
        };
        // Sent together and checked after, so a restack takes one round trip.
        let cookies = (from..self.windows.len())
            .map(|index| {
                let below = index
                    .checked_sub(1)
                    .map_or(top_level, |below| self.windows[below]);
                xcb.configure_window(
                    self.windows[index],
                    &xproto::ConfigureWindowAux::new()
                        .sibling(below)
                        .stack_mode(xproto::StackMode::ABOVE),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        for cookie in cookies {
            cookie
                .check()
                .context("X11 ConfigureWindow stacking failed")?;
        }
        Ok(())
    }
}

/// The root's child holding `window`. When that is not `window` itself, its
/// `ConfigureNotify` and `ReparentNotify` are selected, so
/// [`observe_stacking`] sees the window manager restack it; `window`'s are
/// already selected.
fn top_level(xcb: &XCBConnection, window: xproto::Window) -> anyhow::Result<xproto::Window> {
    let mut top_level = window;
    loop {
        let tree = get_reply(
            || "X11 QueryTree for a window's top-level window failed.",
            xcb.query_tree(top_level),
        )?;
        if tree.parent == tree.root || tree.parent == x11rb::NONE {
            break;
        }
        top_level = tree.parent;
    }
    if top_level != window {
        check_reply(
            || "X11 ChangeWindowAttributes for a window's frame failed.",
            xcb.change_window_attributes(
                top_level,
                &xproto::ChangeWindowAttributesAux::new()
                    .event_mask(xproto::EventMask::STRUCTURE_NOTIFY),
            ),
        )?;
    }
    Ok(top_level)
}

/// Puts `window`, about to be mapped, above the windows kept above window
/// `owner`.
fn stack(xcb: &XCBConnection, owner: xproto::Window, window: xproto::Window) {
    STACKS.with_borrow_mut(|stacks| {
        let stack = stacks.entry(owner).or_default();
        stack.windows.retain(|stacked| *stacked != window);
        let index = stack.windows.len();
        stack.windows.push(window);
        stack.restack(xcb, owner, index);
    });
}

/// Takes `window`, being destroyed, out of the windows kept above a window.
fn unstack(window: xproto::Window) {
    STACKS.with_borrow_mut(|stacks| {
        for stack in stacks.values_mut() {
            stack.windows.retain(|stacked| *stacked != window);
        }
    });
}

/// Restacks the windows kept above window `owner` over it, when the window
/// manager may have raised it over them (`fast::popup_host::x11`, as the
/// window is activated).
pub(crate) fn restack(xcb: &XCBConnection, owner: xproto::Window) {
    STACKS.with_borrow_mut(|stacks| {
        if let Some(stack) = stacks.get_mut(&owner) {
            stack.restack(xcb, owner, 0);
        }
    });
}

/// Forwarded to by `X11Client::handle_event` with every event: restacks the
/// windows kept above a window when the window manager restacks its
/// top-level window, and looks that up again when the window or its frame is
/// reparented.
pub(crate) fn observe_stacking(xcb: &XCBConnection, event: &Event) {
    /// Set in the `response_type` of an event sent by a client.
    const SENT_EVENT: u8 = 0x80;

    match event {
        // Only the server's own: a window manager sends the window synthetic
        // ones when it moves the frame.
        Event::ConfigureNotify(event)
            if event.event == event.window && event.response_type & SENT_EVENT == 0 =>
        {
            let geometry = [
                event.x.into(),
                event.y.into(),
                event.width.into(),
                event.height.into(),
            ];
            STACKS.with_borrow_mut(|stacks| {
                for (&owner, stack) in stacks.iter_mut() {
                    if stack.top_level != Some(event.window) {
                        continue;
                    }
                    // A move or resize alone leaves the window below it and
                    // needs no restack; a raise changes it, or (when it was
                    // already right above that window) keeps the geometry.
                    let restacked = stack.configured.is_none_or(|(below, last)| {
                        below != event.above_sibling || last == geometry
                    });
                    stack.configured = Some((event.above_sibling, geometry));
                    if restacked {
                        stack.restack(xcb, owner, 0);
                    }
                }
            });
        }
        Event::ReparentNotify(event) if event.event == event.window => {
            STACKS.with_borrow_mut(|stacks| {
                for (&owner, stack) in stacks.iter_mut() {
                    if owner == event.window || stack.top_level == Some(event.window) {
                        stack.top_level = None;
                        stack.configured = None;
                        stack.restack(xcb, owner, 0);
                    }
                }
            });
        }
        _ => {}
    }
}
