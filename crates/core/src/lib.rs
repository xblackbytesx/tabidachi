//! Tabidachi core: what the server and its future clients agree on, with no
//! IO, no clock and no randomness, so every rule here is tested in
//! isolation. Disclosure, context building and the tripwire are in `agent`
//! (AGENTS.md).

pub mod account;
pub mod agent;
pub mod brief;
pub mod build;
pub mod color;
pub mod document;
pub mod extras;
pub mod import_v1;
pub mod ops;
pub mod private;
pub mod quickadd;
pub mod secrets;
pub mod traveler;
pub mod trip;
