// Modified for creso-kit; see kit/ORIGIN.md.
//! Windows native menu implementation (Win32 popup menus).

use std::{ffi::c_void, sync::OnceLock};

use gpui::{Action, App, Pixels, Point, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_TOPALIGN, TrackPopupMenuEx,
};
use windows::core::{BOOL, PCSTR, PCWSTR};

use super::NativeMenuItem;

/// Show a native popup menu and dispatch the selected item's action.
///
/// The Win32 tracking loop (`TrackPopupMenuEx`) blocks, so — like macOS — it is
/// run from a foreground task to avoid re-entering GPUI while it is borrowed.
pub(super) fn show(
    items: Vec<NativeMenuItem>,
    position: Point<Pixels>,
    dark_mode: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(hwnd) = hwnd_ptr(window) else {
        return;
    };
    // `position` is logical pixels; Win32 wants physical pixels.
    let scale = window.scale_factor();
    let client_x = (f32::from(position.x) * scale).round() as i32;
    let client_y = (f32::from(position.y) * scale).round() as i32;
    // Inherent `Window::window_handle` (GPUI's `AnyWindowHandle`), not the
    // `raw_window_handle::HasWindowHandle` trait method in scope below.
    let handle = Window::window_handle(window);

    cx.spawn(async move |cx| {
        let Some(action) = run_menu(hwnd, &items, client_x, client_y, dark_mode) else {
            return;
        };
        cx.update(move |app| {
            let _ = handle.update(app, move |_, window, app| {
                window.dispatch_action(action, app);
            });
        });
    })
    .detach();
}

/// Build the menu (recursively, including submenus), show it, and return the
/// selected item's action.
fn run_menu(
    hwnd: isize,
    items: &[NativeMenuItem],
    client_x: i32,
    client_y: i32,
    dark_mode: bool,
) -> Option<Box<dyn Action>> {
    let hwnd = HWND(hwnd as *mut c_void);

    // SAFETY: Win32 menu calls on a live window owned by the calling (main)
    // thread. The menu (and its submenus) is destroyed before returning.
    unsafe {
        let mut actions: Vec<&Box<dyn Action>> = Vec::new();

        let menu = build_menu(items, &mut actions)?;

        let mut point = POINT {
            x: client_x,
            y: client_y,
        };
        let _ = ClientToScreen(hwnd, &mut point);
        // Required so the menu dismisses correctly when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        apply_menu_theme(hwnd, dark_mode);

        let flags = TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY;
        let selected = TrackPopupMenuEx(menu, flags.0, point.x, point.y, hwnd, None);
        // Destroying the top menu also destroys its attached submenus.
        let _ = DestroyMenu(menu);

        // Ids are 1-based (0 means "no selection"); map back to `actions`.
        match selected.0 {
            id if id > 0 => actions
                .get((id - 1) as usize)
                .map(|action| action.boxed_clone()),
            _ => None,
        }
    }
}

/// Make Win32 popup menus follow the application's theme.
///
/// Windows does not expose a documented dark-mode API for `HMENU`. These
/// dynamically resolved uxtheme entry points are used by Windows itself and
/// degrade to the normal system menu when unavailable.
unsafe fn apply_menu_theme(hwnd: HWND, dark_mode: bool) {
    type AllowDarkModeForWindow = unsafe extern "system" fn(HWND, BOOL) -> BOOL;
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();

    static UXTHEME_MODULE: OnceLock<isize> = OnceLock::new();
    let module = *UXTHEME_MODULE.get_or_init(|| {
        // Restrict this system DLL to System32 to prevent application-directory DLL planting.
        unsafe {
            LoadLibraryExW(
                windows::core::w!("uxtheme.dll"),
                None,
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .map(|module| module.0 as isize)
        .unwrap_or_default()
    });
    if module == 0 {
        return;
    }
    let module = windows::Win32::Foundation::HMODULE(module as *mut c_void);

    let allow_dark_mode = unsafe { GetProcAddress(module, PCSTR(133usize as *const u8)) };
    let set_preferred_mode = unsafe { GetProcAddress(module, PCSTR(135usize as *const u8)) };
    let flush_menu_themes = unsafe { GetProcAddress(module, PCSTR(136usize as *const u8)) };

    if let Some(function) = allow_dark_mode {
        let function: AllowDarkModeForWindow = unsafe { std::mem::transmute(function) };
        let _ = unsafe { function(hwnd, BOOL::from(dark_mode)) };
    }
    if let Some(function) = set_preferred_mode {
        let function: SetPreferredAppMode = unsafe { std::mem::transmute(function) };
        const FORCE_DARK: i32 = 2;
        const FORCE_LIGHT: i32 = 3;
        let _ = unsafe { function(if dark_mode { FORCE_DARK } else { FORCE_LIGHT }) };
    }
    if let Some(function) = flush_menu_themes {
        let function: FlushMenuThemes = unsafe { std::mem::transmute(function) };
        unsafe { function() };
    }
}

/// Recursively create an `HMENU`. Each actionable leaf gets a 1-based id equal
/// to its index in `actions` plus one, so the returned id maps back to its action.
///
/// # Safety
/// Win32 menu creation; the returned `HMENU` must be destroyed by the caller.
unsafe fn build_menu<'a>(
    items: &'a [NativeMenuItem],
    actions: &mut Vec<&'a Box<dyn Action>>,
) -> Option<HMENU> {
    let menu = unsafe { CreatePopupMenu() }.ok()?;

    for item in items {
        match item {
            NativeMenuItem::Separator => {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            NativeMenuItem::Item {
                label,
                disabled,
                checked,
                action,
            } => {
                let mut flags = MF_STRING;
                if *disabled {
                    flags |= MF_GRAYED;
                }
                if *checked {
                    flags |= MF_CHECKED;
                }
                let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                // Actionable, enabled items get an id; others use 0.
                let id = if *disabled {
                    0
                } else {
                    actions.push(action);
                    actions.len()
                };
                let _ = unsafe { AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr())) };
            }
            NativeMenuItem::Submenu {
                label,
                disabled,
                items,
            } => {
                let Some(submenu) = (unsafe { build_menu(items, actions) }) else {
                    continue;
                };
                let mut flags = MF_POPUP;
                if *disabled {
                    flags |= MF_GRAYED;
                }
                let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                // For MF_POPUP, the id parameter is the submenu handle.
                let _ =
                    unsafe { AppendMenuW(menu, flags, submenu.0 as usize, PCWSTR(wide.as_ptr())) };
            }
        }
    }

    Some(menu)
}

/// Extract the Win32 `HWND` (as an `isize`) from the window's raw handle.
fn hwnd_ptr(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}
