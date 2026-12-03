//! FORK: F1 - export every meeting as files in folders the user chooses.
//! See `docs/fork/EXPORT-FORMAT.md` for the on-disk format.

pub mod commands;
pub mod document;
pub mod gather;
pub mod hooks;
pub mod naming;
pub mod service;
pub mod settings;
pub mod store;
pub mod summary_md;
pub mod writer;

/// Version of the export format. Bump only for incompatible changes; adding
/// fields does not need a bump.
pub const EXPORT_VERSION: u32 = 1;
