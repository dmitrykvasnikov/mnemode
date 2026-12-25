//! Shared operations for local Mnemode libraries.
mod app;
mod domain;
mod error;
mod format;
pub mod index;
mod local;
mod store;

pub use app::{
    AppliedTransfer, AttachmentAction, AttachmentInput, AttachmentPreview, AttachmentRow,
    AttachmentStatus, Bookmark, BranchEdit, BranchPreview, CaptureDestination, CapturePreview,
    CaptureRequest, Captured, ChangeSet, ExportAsset, ExportFolder, ExportManifest, ExportNote,
    ExportOptions, ExportPreview, FallbackChange, FallbackPreview, FolderView, HeadingSelection,
    ImportDestination, ImportNote, ImportOptions, ImportPreview, Imported, Library,
    LibraryDiscovery, LibraryLocation, LinkChoice, LinkEdit, LinkSelection, ManagedUsage,
    MergeChoices, MergeConflict, MergeNote, MergeOverview, MergePreview, MergeSide,
    NavigationImpact, Note, NoteCandidate, NoteEdit, RelatedAction, RelatedEdit, Revision,
    RevisionCompanion, RevisionEntry, RevisionPreview, SwitchMatch, Switcher, TagAction,
    TagPreview, TaskChange, TaskEdit, TaskSelection, TemplateChoice, TemplateInfo, Transfer,
    TransferPreview, TransferRange, TrashAction, TrashImpact, TrashNote, TrashPreview,
    TrashRestore, TrashSource, early_message,
};
pub use app::{BackupCounts, BackupManifest, restore_backup, verify_backup};
pub use domain::ReferenceField;
pub use error::{Error, TitleCollision};
pub use format::companion::SavedSearch;
pub use format::markdown;
pub use format::note::{
    Attachment, AttachmentTarget, ExternalReference, PropertyType, PropertyValue, ScalarType,
};
pub use local::DraftSession;
pub use local::{external, settings};
pub use store::backup::BackupFile;
