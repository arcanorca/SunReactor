//! CPU-painted layered popup window: lazy panel creation/drop, top-down
//! 32-bit DIB surface, `UpdateLayeredWindowIndirect` dirty-rect blitting.

use std::ptr::{null, null_mut};
use std::time::Instant;

use sunreactor::ipc::Response;
use sunreactor_panel::{Input, Key, Panel, Rect, Tooltip};
use windows_sys::Win32::Foundation::{COLORREF, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_ABSOLUTE, TTF_TRACK, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTM_TRACKACTIVATE,
    TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, KillTimer, SendMessageW, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, UpdateLayeredWindow, UpdateLayeredWindowIndirect, CW_USEDEFAULT, HWND_TOPMOST,
    SWP_NOACTIVATE, SW_HIDE, SW_SHOW, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, WS_POPUP,
};

use super::system::to_wide_null;
use super::{TrayApp, TIMER_PANEL_FRAME};
use crate::placement::place_panel;

const TOOLTIP_UID: usize = 1;

pub(crate) struct DibSurface {
    hdc: HDC,
    bitmap: HBITMAP,
    old_obj: *mut core::ffi::c_void,
    bits: *mut u8,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl DibSurface {
    fn new(width: u32, height: u32) -> Option<Self> {
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default()],
        };
        // SAFETY: creates a compatible DC + top-down 32-bit DIB section.
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            if hdc.is_null() {
                return None;
            }
            let bitmap = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &raw mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap.cast());
                }
                DeleteDC(hdc);
                return None;
            }
            let old_obj = SelectObject(hdc, bitmap.cast());
            Some(Self {
                hdc,
                bitmap,
                old_obj,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    fn upload(&self, pixels: &[u8]) {
        let expected = self.width as usize * self.height as usize * 4;
        if pixels.len() >= expected {
            // SAFETY: `self.bits` holds `expected` writable bytes matching `width x height x 4`.
            unsafe {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.bits, expected);
            }
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        // SAFETY: restores original bitmap selection and frees GDI handles.
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            DeleteObject(self.bitmap.cast());
            DeleteDC(self.hdc);
        }
    }
}

impl TrayApp {
    pub(super) fn open_panel(&mut self, from_keyboard: bool) {
        self.refresh_system_settings();
        let now = Instant::now();
        let mut panel = Panel::new(self.settings.clone());
        if let Some(status) = &self.last_status {
            panel.receive(
                None,
                Response::Status {
                    status: status.clone(),
                },
                now,
            );
        } else if self.last_offline {
            panel.disconnected(now);
        }
        panel.input(Input::Focus(true), now);
        if from_keyboard {
            panel.input(
                Input::Key {
                    key: Key::Tab,
                    shift: false,
                },
                now,
            );
        }
        let actions = panel.take_actions();
        self.panel = Some(panel);
        self.pipe.set_panel_open(true);
        self.dispatch_actions(actions);
        self.present_panel(true);
        unsafe {
            ShowWindow(self.popup_hwnd, SW_SHOW);
            SetForegroundWindow(self.popup_hwnd);
        }
    }

    pub(super) fn close_panel(&mut self) {
        let was_open = self.panel.is_some() || self.surface.is_some();
        self.hide_tooltip();
        unsafe {
            ShowWindow(self.popup_hwnd, SW_HIDE);
            KillTimer(self.popup_hwnd, TIMER_PANEL_FRAME);
        }
        self.tracking_mouse_leave = false;
        self.pipe.set_panel_open(false);
        // Drop the panel AND its backing DIB surface so all open-panel memory is freed.
        self.panel = None;
        self.surface = None;
        if was_open {
            trim_process_memory();
        }
    }

    fn ensure_tooltip_window(&mut self) -> bool {
        if !self.tooltip_hwnd.is_null() {
            return true;
        }
        // SAFETY: creates a standard Win32 tracking tooltip owned by the popup window.
        unsafe {
            let hinst = GetModuleHandleW(null());
            let hwnd = CreateWindowExW(
                0,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                self.popup_hwnd,
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                return false;
            }
            let empty = to_wide_null("");
            let ti = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_TRACK | TTF_ABSOLUTE,
                hwnd: self.popup_hwnd,
                uId: TOOLTIP_UID,
                lpszText: empty.as_ptr().cast_mut(),
                ..TTTOOLINFOW::default()
            };
            SendMessageW(hwnd, TTM_ADDTOOLW, 0, (&raw const ti) as LPARAM);
            SendMessageW(hwnd, TTM_SETMAXTIPWIDTH, 0, 320);
            self.tooltip_hwnd = hwnd;
        }
        true
    }

    fn hide_tooltip(&mut self) {
        if self.last_tooltip.take().is_none() || self.tooltip_hwnd.is_null() {
            return;
        }
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.popup_hwnd,
            uId: TOOLTIP_UID,
            ..TTTOOLINFOW::default()
        };
        // SAFETY: deactivates the tracking tooltip tool.
        unsafe {
            SendMessageW(
                self.tooltip_hwnd,
                TTM_TRACKACTIVATE,
                0,
                (&raw const ti) as LPARAM,
            );
        }
    }

    /// Reads `Frame.tooltip` after every render (even with no changed pixels)
    /// and updates the native Win32 tracking tooltip control.
    fn sync_panel_tooltip(&mut self, tooltip: Option<Tooltip>) {
        if tooltip == self.last_tooltip {
            return;
        }
        let Some(tip) = tooltip else {
            self.hide_tooltip();
            return;
        };
        if !self.ensure_tooltip_window() {
            return;
        }
        let wide = to_wide_null(&tip.text);
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            hwnd: self.popup_hwnd,
            uId: TOOLTIP_UID,
            lpszText: wide.as_ptr().cast_mut(),
            ..TTTOOLINFOW::default()
        };
        let screen_x = self.popup_origin.0 + tip.anchor.x as i32;
        let screen_y = self.popup_origin.1 + tip.anchor.y as i32 + tip.anchor.height as i32 + 4;
        let pos_lparam =
            ((screen_x as u16 as usize) | ((screen_y as u16 as usize) << 16)) as LPARAM;
        // SAFETY: updates text, positions below the anchor rect, and activates tracking tooltip.
        unsafe {
            SendMessageW(
                self.tooltip_hwnd,
                TTM_UPDATETIPTEXTW,
                0,
                (&raw const ti) as LPARAM,
            );
            SendMessageW(self.tooltip_hwnd, TTM_TRACKPOSITION, 0, pos_lparam);
            SendMessageW(
                self.tooltip_hwnd,
                TTM_TRACKACTIVATE,
                1 as WPARAM,
                (&raw const ti) as LPARAM,
            );
        }
        self.last_tooltip = Some(tip);
    }

    pub(super) fn present_panel(&mut self, first_show: bool) {
        let now = Instant::now();
        let (width, height, changed, next_frame, tooltip, full_update, actions) = {
            let Some(panel) = &mut self.panel else {
                return;
            };
            let frame = panel.render(now);
            let (width, height, changed, next_frame, tooltip) = (
                frame.width,
                frame.height,
                frame.changed,
                frame.next_frame,
                frame.tooltip,
            );
            let mut full_update = first_show;
            if width > 0 && height > 0 {
                let need_new_surface = self
                    .surface
                    .as_ref()
                    .is_none_or(|s| s.width != width || s.height != height);
                if need_new_surface {
                    self.surface = DibSurface::new(width, height);
                    full_update = true;
                }
                if let Some(surface) = &self.surface {
                    surface.upload(frame.pixels);
                }
            }
            let actions = panel.take_actions();
            (
                width,
                height,
                changed,
                next_frame,
                tooltip,
                full_update,
                actions,
            )
        };

        if width > 0 && height > 0 {
            let (icon_rect, work, mon) = self.anchor_and_monitor();
            let origin = place_panel(icon_rect, work, mon, width, height, self.dpi);
            self.popup_origin = origin;
            if let Some(surface) = &self.surface {
                self.blit_layered(surface, origin, width, height, changed, full_update);
            }
        }
        self.sync_panel_tooltip(tooltip);

        if let Some(wait) = next_frame {
            let ms = (wait.as_millis() as u32).max(16);
            unsafe {
                SetTimer(self.popup_hwnd, TIMER_PANEL_FRAME, ms, None);
            }
        } else {
            unsafe {
                KillTimer(self.popup_hwnd, TIMER_PANEL_FRAME);
            }
        }

        if !actions.is_empty() {
            self.dispatch_actions(actions);
        }
    }

    fn blit_layered(
        &self,
        surface: &DibSurface,
        origin: (i32, i32),
        width: u32,
        height: u32,
        changed: Option<Rect>,
        full_update: bool,
    ) {
        if !full_update && changed.is_none() {
            return;
        }
        let (x, y) = origin;
        let dst = POINT { x, y };
        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        unsafe {
            SetWindowPos(
                self.popup_hwnd,
                HWND_TOPMOST,
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE,
            );
            if !full_update {
                if let Some(r) = changed {
                    let dirty = RECT {
                        left: r.x as i32,
                        top: r.y as i32,
                        right: (r.x + r.width) as i32,
                        bottom: (r.y + r.height) as i32,
                    };
                    let info = UPDATELAYEREDWINDOWINFO {
                        cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                        hdcDst: null_mut(),
                        pptDst: &dst,
                        psize: &size,
                        hdcSrc: surface.hdc,
                        pptSrc: &src,
                        crKey: 0 as COLORREF,
                        pblend: &blend,
                        dwFlags: ULW_ALPHA,
                        prcDirty: &dirty,
                    };
                    if UpdateLayeredWindowIndirect(self.popup_hwnd, &info) != 0 {
                        return;
                    }
                }
            }
            let _ = UpdateLayeredWindow(
                self.popup_hwnd,
                null_mut(),
                &dst,
                &size,
                surface.hdc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }
}

/// Asks Windows to coalesce free heap blocks and trim unused working-set pages
/// once after the popup closes.
fn trim_process_memory() {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

    // SAFETY: valid process and default-heap handles; (-1, -1) asks the OS to
    // trim the working set without enforcing a hard cap.
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
