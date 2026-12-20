use super::{MetadataFilter, Report, Task, apply_filter, update_with};
use crate::Error;
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskState {
    #[default]
    Open,
    Completed,
    All,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Completed => "completed",
            Self::All => "all",
        }
    }

    pub(super) fn matches(self, completed: bool) -> bool {
        match self {
            Self::Open => !completed,
            Self::Completed => completed,
            Self::All => true,
        }
    }
}

impl FromStr for TaskState {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "open" | "todo" => Ok(Self::Open),
            "completed" | "done" => Ok(Self::Completed),
            "all" => Ok(Self::All),
            _ => Err("choose open, completed or all"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TaskFilter<'a> {
    pub folder: Option<&'a str>,
    pub note: Option<&'a str>,
    pub tags: &'a [&'a str],
    pub state: TaskState,
}

#[derive(Clone, Debug, Serialize)]
pub struct TaskRow {
    pub note_id: String,
    pub title: String,
    pub folder_path: String,
    #[serde(serialize_with = "super::query::display_path")]
    pub path: PathBuf,
    pub digest: String,
    #[serde(flatten)]
    pub task: Task,
}

#[derive(Debug)]
pub struct TaskList {
    pub rows: Vec<TaskRow>,
    pub report: Report,
}

pub(crate) fn list_tasks(
    path: &Path,
    library_id: &str,
    directory: (u64, u64),
    filter: TaskFilter<'_>,
) -> Result<TaskList, Error> {
    update_with(path, false, &mut |_| true, |sources, _, mut snapshot| {
        if sources.companion.id != library_id || sources.root.identity()? != directory {
            return Err(Error::conflict("library changed since it was opened"));
        }
        let note_id = filter
            .note
            .map(|note| snapshot.references().select_id(note).map(str::to_owned))
            .transpose()?;
        apply_filter(
            &sources.companion,
            &mut snapshot,
            MetadataFilter {
                folder: filter.folder,
                tags: filter.tags,
                phrase: None,
            },
        )?;
        let mut rows = Vec::new();
        for note in snapshot.notes {
            if note_id.as_ref().is_some_and(|id| id != &note.data.id) {
                continue;
            }
            let folder_path = note.folder_path.as_deref().unwrap_or("/");
            rows.extend(
                note.data
                    .tasks
                    .into_iter()
                    .filter(|task| filter.state.matches(task.completed))
                    .map(|task| TaskRow {
                        note_id: note.data.id.clone(),
                        title: note.data.title.clone(),
                        folder_path: folder_path.into(),
                        path: note.path.clone(),
                        digest: note.digest.clone(),
                        task,
                    }),
            );
        }
        Ok(TaskList {
            rows,
            report: snapshot.report,
        })
    })
}
