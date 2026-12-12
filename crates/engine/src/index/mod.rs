//! The in-memory index (`docs/ARCHITECTURE.md`, sections 3.1 and 3.2).
//!
//! - [`store`]: the columnar entry store, name pool, tombstones, bulk builder.
//! - [`tree`]: paths, depth, children, child counts and folder sizes.
//! - [`snapshot`]: the index on disk (M1.7).
//! - [`exclude`]: exclusions and grafting other sources' roots (M3.7).
//!
//! `volume` (per-volume state and the MFT map, M1.5) joins later.

pub mod exclude;
pub mod snapshot;
pub mod store;
pub mod tree;
