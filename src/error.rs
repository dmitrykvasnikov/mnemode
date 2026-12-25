use std::{
    fmt, io,
    path::{Path, PathBuf},
};

/// The existing note competing for a folder-local title.
#[derive(Clone, Debug)]
pub struct TitleCollision {
    pub id: String,
    pub folder_path: String,
    pub title: String,
    pub digest: String,
    pub can_merge: bool,
}

impl fmt::Display for TitleCollision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "title already exists in {:?}: {:?} [{}]. Choose a different title",
            self.folder_path, self.title, self.id
        )?;
        if self.can_merge {
            f.write_str(", review an explicit merge")?;
        }
        f.write_str(", or cancel")
    }
}

/// An operation failure with the affected path, when known.
#[derive(Debug)]
pub enum Error {
    Cancelled,
    TitleCollision(Box<TitleCollision>),
    ClipboardRequired,
    Query {
        /// Zero-based, half-open Unicode scalar offsets in the query.
        range: std::ops::Range<usize>,
        detail: String,
    },
    Invalid {
        path: Option<PathBuf>,
        detail: String,
    },
    Missing {
        detail: String,
    },
    Conflict {
        detail: String,
    },
    UnsupportedFormat {
        path: PathBuf,
        version: u64,
    },
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
}

impl Error {
    pub(crate) fn invalid(path: Option<&Path>, detail: impl Into<String>) -> Self {
        Self::Invalid {
            path: path.map(Path::to_owned),
            detail: detail.into(),
        }
    }

    pub(crate) fn conflict(detail: impl Into<String>) -> Self {
        Self::Conflict {
            detail: detail.into(),
        }
    }

    pub(crate) fn missing(detail: impl Into<String>) -> Self {
        Self::Missing {
            detail: detail.into(),
        }
    }

    pub(crate) fn is_io(&self, kind: io::ErrorKind) -> bool {
        matches!(self, Self::Io { source, .. } if source.kind() == kind)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TitleCollision(collision) => collision.fmt(f),
            Self::Cancelled => f.write_str("index rebuild cancelled"),
            Self::ClipboardRequired => f.write_str("This template requires clipboard text."),
            Self::Query { range, detail } => {
                write!(
                    f,
                    "query characters {}..{}: {detail}",
                    range.start, range.end
                )
            }
            Self::Invalid {
                path: Some(path),
                detail,
            } => write!(f, "{}: {detail}", path.display()),
            Self::Invalid { path: None, detail }
            | Self::Conflict { detail }
            | Self::Missing { detail } => f.write_str(detail),
            Self::UnsupportedFormat { path, version } => write!(
                f,
                "{}: library format {version} is unsupported",
                path.display()
            ),
            Self::Io {
                action,
                path,
                source,
            } => {
                if source.kind() == io::ErrorKind::StorageFull {
                    f.write_str("Disk full. Free space and check saved work before retrying. ")?;
                }
                write!(f, "{action} {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
