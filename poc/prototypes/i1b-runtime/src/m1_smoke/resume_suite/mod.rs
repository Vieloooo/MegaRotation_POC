//! Shared RESUME interface candidate and input preflight.

pub mod api;
pub mod config;
pub mod downstream;
pub mod runtime;
pub mod upstream;

pub type PortResult<T> = Result<T, Box<dyn std::error::Error>>;
