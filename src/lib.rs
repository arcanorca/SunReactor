#![warn(clippy::pedantic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::too_many_arguments,
    clippy::struct_excessive_bools,
    clippy::module_name_repetitions,
    clippy::match_same_arms,
    clippy::ref_option,
    clippy::return_self_not_must_use,
    clippy::must_use_candidate,
    clippy::doc_markdown,
    clippy::result_large_err
)]

pub mod apply;
pub mod backends;
pub mod config;
pub mod ddcutil;
pub mod diagnosis;
pub mod discovery;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod doctor;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod doctor_report;
#[cfg(test)]
mod fuzz;
pub mod ipc;
pub mod paths;
pub mod platform;
pub mod policy;
mod process;
pub use process::cancel_commands_on;
pub mod runtime;
#[cfg(target_os = "linux")]
pub mod setup;
pub mod solar;
pub mod state;
pub mod theme;
pub(crate) mod timezone;
#[cfg(feature = "tui")]
pub mod tui;
#[cfg(feature = "tui")]
pub(crate) use sunreactor_tui_format::tr_format;
pub mod weather;

pub const PRODUCT_NAME: &str = "sunreactor";

pub const DAEMON_BINARY: &str = "sunreactord";
pub const CLI_BINARY: &str = "sunreactorctl";

pub const SYSTEMD_USER_UNIT: &str = "sunreactord.service";

#[must_use]
pub fn version() -> &'static str {
    env!("SUNREACTOR_VERSION")
}

#[cfg(test)]
fn format_version(package_version: &str, git_hash: Option<&str>) -> String {
    match git_hash.filter(|hash| !hash.is_empty()) {
        Some(hash) => format!("{package_version} ({hash})"),
        None => package_version.to_owned(),
    }
}

#[must_use]
pub fn daemon_help() -> String {
    format!(
        "\
{name} daemon

Usage:
  {bin} [OPTIONS]

Options:
  -h, --help       Show this help text
  -V, --version    Show version information
      --once       Run a single tick and exit

Runtime:
  Config file: {config}
  State file:  {state}
  Socket:      {socket}
  Systemd:     {unit}

Control:
  Listens on a local Unix socket only
  Removes a stale socket when it is safe to do so
",
        name = PRODUCT_NAME,
        bin = DAEMON_BINARY,
        config = paths::CONFIG_FILE,
        state = paths::STATE_FILE,
        socket = paths::SOCKET_PATH_TEMPLATE,
        unit = SYSTEMD_USER_UNIT,
    )
}

/// `doctor | head` is no crash: `println!` panics on a closed pipe, and this
/// ends the program quietly instead. Not for the running daemon, and SIGPIPE
/// stays ignored for its sockets.
pub fn exit_quietly_on_closed_pipe() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let closed = panic
            .payload()
            .downcast_ref::<String>()
            .is_some_and(|said| {
                said.starts_with("failed printing to std")
                    // The second is Windows' ERROR_NO_DATA.
                    && (said.contains("Broken pipe") || said.contains("os error 232"))
            });
        if closed {
            std::process::exit(0);
        }
        report(panic);
    }));
}

#[must_use]
pub fn cli_help() -> String {
    format!(
        "\
{name} CLI

Usage:
  {bin} [OPTIONS] [COMMAND]

Commands:
  status                    Show daemon status over the local control socket
  suspend [--minutes <N>]   Suspend device writes until resume or for N minutes
  resume                    Return to automatic mode and clear overrides
  set <id> <pct>            Set a per-monitor manual override
  set --global <pct>        Set all displays, replacing each one's own value
  clear-override            Clear all manual overrides
  clear-override --monitor-id <id>
                            Clear one per-monitor manual override
  clear-override --global   Clear the global manual override only
  reload-config             Reload config inside the running daemon
  ping                      Check whether the daemon socket is alive
  run-once [--force]        Trigger one immediate daemon tick
  discover                  Probe brightness-capable devices locally
  discover --apply          Add viable devices transactionally and reload
  forget <id>               Forget a saved display that is not connected
  doctor [--json]           Diagnose Linux brightness access and runtime health
  doctor --report [PATH]    Write a redacted Markdown bug-report bundle (stdout if no PATH)
  weather cloud-dimming     Show maximum cloud dimming
  weather cloud-dimming <percent>
                            Set maximum cloud dimming (0..=50%)
  test-brightness --monitor-id <id>
                            Execute a controlled, reversible hardware brightness test
  config init               Write the default config template
  config validate           Parse and validate the config file
  theme list [--json]       List built-in and user themes (* = configured)
  theme show <id> [--json]  Show a resolved theme (palette, widget tokens)
  theme set <id>            Set tui.theme in the config and reload the daemon
  theme validate [file]     Validate user theme files (or one file)
  theme export <id>         Print a theme as a complete TOML file
  setup [OPTIONS]           Install or remove for this user (setup --help)
  tui                       Launch the interactive terminal interface

Options:
  -h, --help       Show this help text
  -V, --version    Show version information

IPC:
  Socket: {socket}
  Protocol: one JSON request and one JSON response per connection

Discovery:
  {bin} discover          Human-readable device table
  {bin} discover --json   Machine-readable JSON

Themes:
  User themes: {themes}<id>.toml (shadow built-ins with the same id)
",
        name = PRODUCT_NAME,
        bin = CLI_BINARY,
        socket = paths::SOCKET_PATH_TEMPLATE,
        themes = paths::THEMES_DIR,
    )
}

#[cfg(test)]
mod version_tests {
    use super::format_version;

    #[test]
    fn version_without_git_hash_is_the_package_version() {
        assert_eq!(format_version("0.13.0", None), "0.13.0");
        assert_eq!(format_version("0.13.0", Some("")), "0.13.0");
    }

    #[test]
    fn version_with_git_hash_includes_the_build_identity() {
        assert_eq!(
            format_version("0.13.0", Some("458415287a49-dirty")),
            "0.13.0 (458415287a49-dirty)"
        );
    }
}
