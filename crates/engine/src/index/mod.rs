//! The in-memory index (`docs/ARCHITECTURE.md`, sections 3.1 and 3.2).
//!
//! - [`store`]: the columnar entry store, name pool, tombstones, bulk builder.
//! - [`tree`]: paths, depth, children, child counts and folder sizes.
//!
//! `volume` (per-volume state and the MFT map, M1.5) and `snapshot` (M1.7)
//! join later.

pub mod store;
pub mod tree;
