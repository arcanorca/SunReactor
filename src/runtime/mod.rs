/// The monitors as hardware code addresses them: the configured ones, with any
/// remembered connector. A macro, so that it borrows only these two fields.
macro_rules! live_monitors {
    ($runtime:expr) => {
        $runtime
            .adopted_monitors
            .as_deref()
            .unwrap_or(&$runtime.config.monitors)
    };
}

mod bootstrap;
pub(super) mod capabilities;
pub(super) mod clock;
#[cfg(target_os = "linux")]
pub(crate) mod events;
pub mod fade;
mod first_run;
mod front_desk;
mod holds;
pub mod idle;
pub(super) mod ipc;
pub mod known;
pub mod logging;
pub(super) mod r#loop;
pub mod orchestrator;
pub mod presence;
mod returning;
pub(super) mod runtime_config;
pub(super) mod status;
pub(super) mod tick;
pub(crate) mod topology;
pub mod wake;
pub mod waker;
pub(super) mod weather_refresh;

pub use logging::{daemon_subscriber, LogLevelHandle};
pub use orchestrator::{DaemonRuntime, IpcOutcome, RuntimeError, TickReport};
pub use weather_refresh::WeatherRefreshState;
