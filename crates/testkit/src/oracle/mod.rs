//! The Everything oracle (M3.2, ARCHITECTURE "Everything as oracle").
//!
//! The reference copy of Everything 1.5 runs as a separate named instance
//! with its own settings, indexing only the oracle tree's file list
//! ([`tree`]). The runner (`crates/engine/examples/oracle.rs`) sends every
//! query of the corpus ([`corpus`]) over the IPC pipe ([`ipc`], [`client`])
//! and writes Everything's results as a golden file ([`golden`]), which is
//! committed. The engine's `oracle` test compares its own results with it,
//! so CI needs no Everything.

pub mod corpus;
pub mod golden;
pub mod ipc;
pub mod tree;

#[cfg(windows)]
pub mod client;
