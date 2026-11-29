//! Shared RESUME interface candidate and input preflight.

pub mod api;
pub(crate) mod boundary;
pub(crate) mod capture;
pub mod config;
pub(crate) mod install_codec;
pub(crate) mod live_governance;
pub(crate) mod runtime_capture;
pub(crate) mod runtime_l1_capture;
pub mod downstream;
pub(crate) mod reader_recovery;
pub mod runtime;
pub mod upstream;

pub type PortResult<T> = Result<T, Box<dyn std::error::Error>>;
