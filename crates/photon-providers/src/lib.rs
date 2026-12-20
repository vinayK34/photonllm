// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-providers: talk to LLM / agent endpoints and time every byte.
//!
//! A [`Protocol`] is a pure translator: it builds the HTTP request and turns
//! stream events into [`Delta`]s. The [`Executor`] owns the network and the
//! clock, so timing is measured identically for every protocol.

pub mod anthropic;
pub mod executor;
pub mod gemini;
pub mod generic;
pub mod openai;
pub mod protocol;
pub mod sse;
pub mod target;
pub mod tokens;

pub use executor::{Executor, Measured};
pub use protocol::{ChatRequest, Delta, Framing, Message, Protocol};
pub use target::{HttpVersionMode, ProtocolKind, ProxyMode, ResolvedTarget, TargetConfig};
