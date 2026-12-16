//! Shared operations for local Mnemode libraries.
mod app;
mod domain;
mod error;
mod format;
pub mod index;
mod local;
mod store;

pub use app::{
    BranchEdit, BranchPreview, ChangeSet, FallbackChange, FallbackPreview, FolderView,
    HeadingSelection, Library, LinkChoice, LinkEdit, LinkSelection, ManagedUsage, NavigationImpact,
    Note, NoteCandidate, NoteEdit, RelatedAction, RelatedEdit, Revision, RevisionCompanion,
    RevisionEntry, RevisionPreview, TagAction, TagPreview, TrashAction, TrashImpact, TrashNote,
    TrashPreview, TrashRestore, TrashSource,
};
pub use error::Error;
pub use format::markdown;
pub use format::note::{ExternalReference, PropertyType, PropertyValue, ScalarType};
pub use local::DraftSession;
