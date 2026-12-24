#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
// Elsewhere only the tests use the portable parts.
#![cfg_attr(not(target_os = "windows"), allow(dead_code, unused_imports))]

mod actions;
mod click;
mod i18n;
mod icon;
mod pending;
mod pipe_client;
mod placement;
mod tooltip;
#[cfg(target_os = "windows")]
mod win32;

fn main() {
    #[cfg(target_os = "windows")]
    {
        std::process::exit(win32::run());
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("sunreactor-tray is built for Windows.");
        std::process::exit(1);
    }
}
