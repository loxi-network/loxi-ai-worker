#![forbid(unsafe_code)]
//! AI-only bindings over the neutral Worker SDK. All privileged adapters are
//! trusted local host code, not remotely configurable DTOs.
pub mod local;
mod runtime;
mod worker;
pub use loxi_ai_contracts as ai;
pub use loxi_core as core;
pub use loxi_worker_sdk as sdk;
pub use runtime::*;
pub use sdk::{Error, Result};
pub use worker::*;
