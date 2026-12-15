//! Shared operations for local Mnemode libraries.
mod app;
mod domain;
mod error;
mod format;
mod store;

pub use app::{Library, Note, NoteEdit};
pub use error::Error;
