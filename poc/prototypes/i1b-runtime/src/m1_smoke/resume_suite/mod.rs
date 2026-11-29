//! Shared RESUME interface candidate and input preflight.

pub mod api;
pub mod config;
pub mod runtime;

pub type PortResult<T> = Result<T, Box<dyn std::error::Error>>;
