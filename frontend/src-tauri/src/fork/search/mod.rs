//! FORK: F6 - full-text search over titles, attendees, summaries and
//! transcripts (SQLite FTS5). One searchable document per meeting; database
//! triggers flag a meeting when its text changes and [`index::sync`] rebuilds
//! the flagged documents before every search.

pub mod commands;
pub mod index;
pub mod query;
