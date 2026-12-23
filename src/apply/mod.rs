#[cfg(test)]
pub(crate) mod bench;
pub(crate) mod connector;
pub(crate) mod decision;
pub mod dispatch;
pub mod engine;
pub mod types;

pub(crate) use connector::connector_off;
pub(crate) use dispatch::*;
pub use engine::*;
pub use types::*;

/// Why a monitor's brightness cannot be told or set right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayWait {
    /// No display may be touched: sleep, another session, or the lid.
    DisplayOff,
    /// It stopped answering.
    NotAnswering,
    /// It answers, but has not taken the value yet.
    Waking,
}
