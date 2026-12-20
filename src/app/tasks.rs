use super::{EditMode, Entry, Inventory, Library, Note, NoteEdit, references::check_digest};
use crate::{
    Error,
    domain::valid_short_id,
    format::companion::Companion,
    index::{self, TaskFilter, TaskList, TaskRow},
    markdown::{Markdown, SourceEdit, SourceMap, Task, TaskKind},
};

/// One marker in a reviewed version of an ordinary note.
#[derive(Clone, Copy, Debug)]
pub struct TaskSelection<'a> {
    pub note: &'a str,
    pub digest: &'a str,
    pub byte: usize,
}

impl TaskRow {
    pub fn selection(&self) -> TaskSelection<'_> {
        TaskSelection {
            note: &self.note_id,
            digest: &self.digest,
            byte: self.task.marker.start,
        }
    }
}

impl TaskSelection<'_> {
    fn resolve(
        self,
        companion: &Companion,
        inventory: &mut Inventory,
    ) -> Result<(Entry, Task), Error> {
        if !valid_short_id(self.note) {
            return Err(Error::invalid(
                None,
                "use the full note ID from the task list",
            ));
        }
        let entry = inventory.lookup(self.note, companion)?;
        if companion.template_folders.contains(&entry.doc.folder) {
            return Err(Error::conflict(
                "the selected task is no longer in an ordinary note",
            ));
        }
        check_digest(&entry, self.digest)?;
        let task = Markdown::parse_body(entry.doc.body(), entry.doc.body_range().start)
            .tasks
            .into_iter()
            .find(|task| task.marker.start == self.byte)
            .ok_or_else(|| {
                Error::conflict(
                    "no explicit task marker at the selected byte; refresh the task list",
                )
            })?;
        Ok((entry, task))
    }
}

impl Library {
    /// Reconcile committed notes and list their explicit tasks.
    pub fn tasks(&self, filter: TaskFilter<'_>) -> Result<TaskList, Error> {
        index::list_tasks(self.path(), self.id(), self.scope.directory, filter)
    }

    /// Return the source only while the reviewed task location is valid.
    pub fn read_task_source(&self, selection: TaskSelection<'_>) -> Result<Note, Error> {
        let (_root, _guard, companion, mut inventory) = self.scan(false)?;
        let (entry, _) = selection.resolve(&companion, &mut inventory)?;
        Ok(self.snapshot(entry))
    }

    /// Set the state of a single explicit task and save it as a checked revision.
    pub fn set_task_completed(
        &self,
        selection: TaskSelection<'_>,
        completed: bool,
    ) -> Result<Note, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let (entry, task) = selection.resolve(&companion, &mut inventory)?;
        if task.completed == completed {
            return Ok(self.snapshot(entry));
        }
        let replacement = match (task.kind, completed) {
            (TaskKind::Section { .. }, true) => "DONE",
            (TaskKind::Section { .. }, false) => "TODO",
            (TaskKind::Standalone { .. }, true) => "x",
            (TaskKind::Standalone { .. }, false) => " ",
        };
        let body = entry.doc.body();
        let start = entry.doc.body_range().start;
        let span = task.marker.start - start..task.marker.end - start;
        let body = SourceMap::new(body)
            .apply(&[SourceEdit {
                expected: &body[span.clone()],
                span,
                replacement,
            }])
            .map_err(|error| Error::conflict(error.to_string()))?
            .into_owned();
        let edit = NoteEdit {
            body: Some(&body),
            title: None,
        };
        let mut change =
            self.publish_edits(&root, &inventory, vec![(entry, edit)], EditMode::Exact)?;
        Ok(change.notes.remove(0))
    }
}
