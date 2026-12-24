//! Mouse, wheel, capture, keyboard translation, and panel action dispatch.

use std::time::Instant;

use sunreactor_panel::{Action, Input, Key};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN,
    VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

use super::system::{copy_doctor_report, copy_text_to_clipboard, spawn_sibling};
use super::TrayApp;
use crate::actions::{normalize_theme, save_theme_pref};

// `winuser.h`: WM_MOUSELEAVE = 0x02A3.
const WM_MOUSELEAVE: u32 = 0x02A3;
const WHEEL_DELTA: f32 = 120.0;

fn map_virtual_key(vk: u16) -> Option<Key> {
    match vk {
        VK_TAB => Some(Key::Tab),
        VK_LEFT => Some(Key::Left),
        VK_RIGHT => Some(Key::Right),
        VK_UP => Some(Key::Up),
        VK_DOWN => Some(Key::Down),
        VK_PRIOR => Some(Key::PageUp),
        VK_NEXT => Some(Key::PageDown),
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        VK_RETURN => Some(Key::Enter),
        VK_SPACE => Some(Key::Space),
        VK_ESCAPE => Some(Key::Escape),
        _ => None,
    }
}

fn mouse_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam as u32 & 0xFFFF) as i16 as f32;
    let y = ((lparam as u32 >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

impl TrayApp {
    pub(super) fn dispatch_actions(&mut self, actions: Vec<Action>) {
        let mut should_close = false;
        for action in actions {
            match action {
                Action::Send { id, request } => self.pipe.send(Some(id), request),
                Action::ThemeChosen(theme) => {
                    if let Err(err) = save_theme_pref(&self.theme_path, &theme) {
                        self.show_tray_notice(
                            "SunReactor",
                            &format!("Could not save theme setting: {err}"),
                            true,
                        );
                    }
                    self.settings.theme = normalize_theme(&theme);
                    if let Some(panel) = &mut self.panel {
                        panel.set_settings(self.settings.clone());
                    }
                }
                Action::CopyText(text) => copy_text_to_clipboard(self.popup_hwnd, &text),
                Action::CopyDoctorReport => copy_doctor_report(self.popup_hwnd),
                Action::OpenTerminalInterface => {
                    if !spawn_sibling("sunreactorctl.exe", &[], false) {
                        self.show_tray_notice(
                            "SunReactor",
                            "Could not start sunreactorctl.exe from the tray folder.",
                            true,
                        );
                    }
                }
                Action::Close => should_close = true,
            }
        }
        if should_close {
            self.click.on_explicit_close();
            self.close_panel();
        }
    }

    pub(super) fn handle_panel_input(&mut self, input: Input) {
        let now = Instant::now();
        if let Some(panel) = &mut self.panel {
            panel.input(input, now);
            let actions = panel.take_actions();
            if !actions.is_empty() {
                self.dispatch_actions(actions);
            }
        }
        if self.panel.is_some() {
            self.present_panel(false);
        }
    }

    /// Handles pointer, wheel, capture, and keyboard messages for the popup window.
    /// Returns `true` if the message was consumed.
    pub(super) unsafe fn handle_popup_input_msg(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> bool {
        match msg {
            WM_MOUSEMOVE => {
                if !self.tracking_mouse_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&raw mut tme) != 0 {
                        self.tracking_mouse_leave = true;
                    }
                }
                let (x, y) = mouse_xy(lparam);
                self.handle_panel_input(Input::PointerMoved { x, y });
                true
            }
            WM_MOUSELEAVE => {
                self.tracking_mouse_leave = false;
                self.handle_panel_input(Input::PointerLeft);
                true
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                let (x, y) = mouse_xy(lparam);
                self.handle_panel_input(Input::PointerDown { x, y });
                true
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = mouse_xy(lparam);
                self.handle_panel_input(Input::PointerUp { x, y });
                true
            }
            WM_CAPTURECHANGED => {
                self.handle_panel_input(Input::PointerLeft);
                true
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam as u32 >> 16) & 0xFFFF) as i16 as f32;
                let mut pt = POINT {
                    x: (lparam as u32 & 0xFFFF) as i16 as i32,
                    y: ((lparam as u32 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &raw mut pt);
                self.handle_panel_input(Input::Wheel {
                    x: pt.x as f32,
                    y: pt.y as f32,
                    steps: delta / WHEEL_DELTA,
                });
                true
            }
            WM_KEYDOWN => {
                if let Some(key) = map_virtual_key(wparam as u16) {
                    let shift = GetKeyState(VK_SHIFT as i32) < 0;
                    self.handle_panel_input(Input::Key { key, shift });
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}
