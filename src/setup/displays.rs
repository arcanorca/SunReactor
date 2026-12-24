//! The last word of an installation: the displays found, or why there are none.

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::layout::Layout;
use super::sys::{Cmd, Ctx};
use crate::ipc::ProblemCode;

/// The i2c buses, and whether one can be opened: a logind `uaccess` ACL counts
/// as much as the i2c group.
fn i2c(ctx: &Ctx) -> (bool, bool) {
    let nodes: Vec<_> = fs::read_dir(ctx.root.join("dev"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("i2c-"))
        .map(|e| e.path())
        .collect();
    let open = nodes.iter().any(|node| {
        rustix::fs::access(
            node,
            rustix::fs::Access::READ_OK | rustix::fs::Access::WRITE_OK,
        )
        .is_ok()
    });
    (!nodes.is_empty(), open)
}

/// Prints what is missing for display access and the commands that fix it
/// without a reboot. Prints nothing when nothing is missing. Never runs them.
pub(super) fn dependency_hints(ctx: &Ctx, ctl: &Path) {
    let system = ctx.system;
    let (has_nodes, access) = i2c(ctx);
    let mut missing = Vec::new();
    let mut commands = Vec::new();
    let rules_missing =
        system.distro == crate::diagnosis::Distro::OpenSuse && !system.ddcutil_rules;
    if !system.ddcutil_installed {
        missing.push("ddcutil");
    }
    if rules_missing {
        missing.push("udev-rules");
    }
    if !system.ddcutil_installed || rules_missing {
        commands.extend(system.fix_command(ProblemCode::DdcutilMissing));
    }
    if !access {
        missing.push(if has_nodes {
            "no access to /dev/i2c-*"
        } else {
            "no /dev/i2c-* device"
        });
        commands.extend(system.fix_command(ProblemCode::I2cDevMissing));
        // A container has no udev of its own to reload.
        if !system.container {
            commands.push(format!("{}{}", system.udev_first(), system.reload_udev()));
        }
    }
    if missing.is_empty() {
        return;
    }
    ctx.warn(&format!(
        "Display access is incomplete: {}. Run:",
        missing.join(", ")
    ));
    for command in commands {
        ctx.detail(&command);
    }
    if !access {
        // doctor knows each distribution's group tools; one place to keep right.
        ctx.detail(&format!(
            "If /dev/i2c-* is still not writable: {} doctor prints the fix.",
            ctl.display()
        ));
    }
}

/// Names of the controllable displays in `discover --json`.
pub(super) fn found_displays(discovery: &Value) -> Vec<String> {
    ["ddc_monitors", "backlight_devices"]
        .iter()
        .filter_map(|list| discovery[list].as_array())
        .flatten()
        .filter(|display| display["backend_viable"] == true)
        .map(|display| {
            ["model", "device_name"]
                .iter()
                .find_map(|key| display[key].as_str())
                .unwrap_or("unnamed display")
                .to_string()
        })
        .collect()
}

/// Saves found displays to a config that has none. The daemon must be running:
/// `discover --apply` verifies the reload and restores the old file otherwise.
fn configure(ctx: &Ctx, layout: &Layout, ctl: &Path) {
    let config = layout.config_dir().join("config.toml");
    let configured = fs::read_to_string(&config)
        .is_ok_and(|text| text.lines().any(|line| line.starts_with("[[monitors]]")));
    if configured {
        return;
    }
    if ctx.ok(&Cmd::new(ctl).args(["discover", "--apply"])) {
        ctx.success(&format!("Displays saved to {}.", config.display()));
    } else {
        ctx.warn(
            "Displays are not in the config yet. With sunreactord running, run: \
             sunreactorctl discover --apply",
        );
    }
}

/// Whether a controllable display was found.
pub(super) fn report(ctx: &Ctx, layout: &Layout, ctl: &Path) -> bool {
    let discovery = ctx
        .run(&Cmd::new(ctl).args(["discover", "--json"]))
        .ok()
        .filter(super::sys::Output::success)
        .and_then(|out| serde_json::from_str::<Value>(&out.stdout).ok());
    let Some(discovery) = discovery else {
        ctx.warn("Display detection failed. Run: sunreactorctl doctor");
        return false;
    };
    let names = found_displays(&discovery);
    if !names.is_empty() {
        configure(ctx, layout, ctl);
        dependency_hints(ctx, ctl);
        ctx.success(&format!(
            "Displays found: {} ({}).",
            names.len(),
            names.join(", ")
        ));
        return true;
    }
    let reason = discovery["backends"]["ddcutil"]["message"]
        .as_str()
        .unwrap_or_default();
    ctx.warn(&format!("No controllable display found. {reason}"));
    if ctx.system.ddcutil_installed && i2c(ctx).1 {
        ctx.warn("Enable DDC/CI in the monitor's on-screen menu, then run: sunreactorctl doctor");
    } else {
        dependency_hints(ctx, ctl);
        ctx.warn("Then run: sunreactorctl discover --apply");
    }
    false
}
