mod actions;
mod app;
mod caps;
pub mod cities;
pub mod command;
#[cfg(test)]
mod decision_tests;
mod form;
pub mod geometry;
pub(crate) mod globe;
pub(crate) mod i18n;
mod input;
mod land_mask;
pub mod model;
pub mod motion;
#[cfg(all(test, target_os = "linux"))]
mod resilience_tests;
mod runtime;
mod terminal_link;
pub mod theme;
pub mod ui;
pub mod update;
mod worker;

#[cfg(test)]
pub(crate) mod test_support;

pub use app::EditBufferPolicy;
pub use command::{CommandId, CommandSpec, ContextCommands, UiCommandContext};
pub use geometry::{
    fit_world_map_viewport, CellAspectSource, TerminalCellMetrics, DEFAULT_CELL_ASPECT,
    WORLD_ASPECT,
};
pub use model::{ActiveInputKind, DaemonConnection, InputMode, Model, MonitorPaneFocus, Tab};
pub use motion::{MotionLevel, TransientKind, UiMotionState};
pub use runtime::run;
pub use theme::{Palette, SemanticStyles};
