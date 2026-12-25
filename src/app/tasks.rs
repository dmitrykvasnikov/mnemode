use super::{EditMode, Entry, Inventory, Library, Note, NoteEdit, references::check_digest};
use crate::{
    Error,
    domain::valid_short_id,
    format::companion::Companion,
    index::{self, TaskFilter, TaskList, TaskRow},
    markdown::{Markdown, SourceEdit, SourceMap, TaskKind, TaskProgress},
};

/// One marker in a reviewed version of an ordinary note.
#[derive(Clone, Copy, Debug)]
pub struct TaskSelection<'a> {
    pub note: &'a str,
    pub digest: &'a str,
    pub byte: usize,
}

#[derive(Clone, Copy, Debug)]
pub enum TaskEdit {
    Complete,
    CompleteEarly,
    Reopen,
    Check,
    Uncheck,
}

pub enum TaskChange {
    Early(TaskProgress),
    Saved {
        note: Box<Note>,
        offer: Option<usize>,
    },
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
    fn resolve(self, companion: &Companion, inventory: &mut Inventory) -> Result<Entry, Error> {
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
        Ok(entry)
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
        let entry = selection.resolve(&companion, &mut inventory)?;
        let note = self.snapshot(entry);
        if !note
            .markdown()
            .tasks
            .iter()
            .any(|task| task.marker.start == selection.byte)
        {
            return Err(missing_marker());
        }
        Ok(note)
    }

    /// Set the state of a single explicit task and save it as a checked revision.
    pub fn set_task_completed(
        &self,
        selection: TaskSelection<'_>,
        completed: bool,
    ) -> Result<Note, Error> {
        let edit = if completed {
            TaskEdit::Complete
        } else {
            TaskEdit::Reopen
        };
        match self.edit_task(selection, edit)? {
            TaskChange::Saved { note, .. } => Ok(*note),
            TaskChange::Early(progress) => Err(Error::invalid(None, early_message(progress))),
        }
    }

    /// Edit one checked marker and report whether an ancestor is ready for review.
    pub fn edit_task(
        &self,
        selection: TaskSelection<'_>,
        action: TaskEdit,
    ) -> Result<TaskChange, Error> {
        let (root, _guard, companion, mut inventory) = self.scan(true)?;
        let entry = selection.resolve(&companion, &mut inventory)?;
        let body = entry.doc.body();
        let start = entry.doc.body_range().start;
        let parsed = Markdown::parse_body(body, start);
        let (before, steps) = parsed.work_and_steps();
        let completed = matches!(
            action,
            TaskEdit::Complete | TaskEdit::CompleteEarly | TaskEdit::Check
        );
        let (marker, was_completed, replacement, parent) = match action {
            TaskEdit::Check | TaskEdit::Uncheck => {
                let item = steps.get(&selection.byte).ok_or_else(missing_marker)?;
                (
                    selection.byte..selection.byte + 1,
                    item.completed,
                    if completed { "x" } else { " " },
                    item.owner,
                )
            }
            _ => {
                let index = parsed
                    .tasks
                    .iter()
                    .position(|task| task.marker.start == selection.byte)
                    .ok_or_else(missing_marker)?;
                let task = &parsed.tasks[index];
                let progress = before[index].progress;
                if !task.completed && progress.unfinished && matches!(action, TaskEdit::Complete) {
                    return Ok(TaskChange::Early(progress));
                }
                let replacement = match (&task.kind, completed) {
                    (TaskKind::Section { .. }, true) => "DONE",
                    (TaskKind::Section { .. }, false) => "TODO",
                    (TaskKind::Standalone { .. }, true) => "x",
                    (TaskKind::Standalone { .. }, false) => " ",
                };
                (
                    task.marker.clone(),
                    task.completed,
                    replacement,
                    before[index].parent,
                )
            }
        };
        if was_completed == completed {
            return Ok(TaskChange::Saved {
                note: Box::new(self.snapshot(entry)),
                offer: None,
            });
        }
        let span = marker.start - start..marker.end - start;
        let body = SourceMap::new(body)
            .apply(&[SourceEdit {
                expected: &body[span.clone()],
                span,
                replacement,
            }])
            .map_err(|error| Error::conflict(error.to_string()))?
            .into_owned();
        let mut offer = None;
        if let Some(mut ancestor) = parent.filter(|_| completed) {
            let after = Markdown::parse_body(&body, start).task_work();
            loop {
                let task = &parsed.tasks[ancestor];
                if !task.completed
                    && before[ancestor].progress.unfinished
                    && !after[ancestor].progress.unfinished
                {
                    offer = Some(task.marker.start - start);
                    break;
                }
                let Some(next) = before[ancestor].parent else {
                    break;
                };
                ancestor = next;
            }
        }
        let edit = NoteEdit {
            body: Some(&body),
            title: None,
        };
        let mut change = self.publish_edits(
            &root,
            &companion,
            &inventory,
            vec![(entry, edit)],
            EditMode::Exact,
        )?;
        let note = Box::new(change.notes.remove(0));
        let offer = offer.map(|offset| note.body_range().start + offset);
        Ok(TaskChange::Saved { note, offer })
    }
}

fn missing_marker() -> Error {
    Error::conflict("no matching task marker at the selected byte; refresh the source")
}

pub fn early_message(progress: TaskProgress) -> String {
    format!(
        "Unfinished work remains. {}. Completing this task keeps child states.",
        progress.display()
    )
}
