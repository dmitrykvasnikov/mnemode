use super::*;
use mnemode::index::{TaskFilter, TaskRow, TaskState};

#[derive(Clone, Default)]
pub(in crate::tui) struct TaskOptions {
    folder: String,
    note: String,
    tag: String,
    state: TaskState,
}

fn when_filled(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value.trim())
}

fn task_view(library: &Library, options: TaskOptions) -> Result<View, Error> {
    let tags: Vec<_> = when_filled(&options.tag).into_iter().collect();
    let result = library.tasks(TaskFilter {
        folder: when_filled(&options.folder),
        note: when_filled(&options.note),
        tags: &tags,
        state: options.state,
    })?;
    let mut rows = Vec::new();
    if !result.report.complete {
        rows.push(Row::text("Partial coverage. Run doctor for details."));
    }
    rows.extend(result.rows.into_iter().map(|row| {
        let state = if row.task.completed { "DONE" } else { "TODO" };
        let label = if row.task.label.is_empty() {
            "(untitled task)"
        } else {
            &row.task.label
        };
        Row::knowledge(
            format!(
                "{state} {:>3}  {label}  · {}  {}",
                row.task.line + 1,
                row.title,
                row.folder_path
            ),
            Action::OpenTask(row),
        )
    }));
    Ok(
        View::new(format!("Tasks · {}", options.state.as_str()), rows)
            .with_context(ViewContext::Tasks(options)),
    )
}

impl Workspace {
    pub(in crate::tui::workspace) fn open_tasks(&mut self) {
        if self.flush() {
            let result = task_view(self.library(), TaskOptions::default());
            self.show_view(result);
        }
    }

    pub(super) fn open_task(&mut self, row: &TaskRow) -> Result<(), Error> {
        let selection = row.selection();
        let note = self.library().read_task_source(selection)?;
        self.visit_source(note, selection.byte)
    }

    pub(in crate::tui::workspace) fn task_key(&mut self, key: KeyCode) -> bool {
        let Content::View(view) = &self.active().content else {
            return false;
        };
        let ViewContext::Tasks(options) = &view.context else {
            return false;
        };
        let mut options = options.clone();
        let result = match key {
            KeyCode::Char('f') => {
                self.form(
                    "Task filters",
                    [
                        ("Folder (with descendants)", options.folder),
                        ("Note ID or prefix", options.note),
                        ("Tag", options.tag),
                        (
                            "State (open, completed, all)",
                            options.state.as_str().into(),
                        ),
                    ],
                    Submit::TaskFilters,
                );
                Ok(())
            }
            KeyCode::Char('c') => {
                options.state = if options.state == TaskState::Open {
                    TaskState::All
                } else {
                    TaskState::Open
                };
                self.replace_tasks(options)
            }
            KeyCode::Char('r') => self.replace_tasks(options),
            KeyCode::Char(' ') => match view.target() {
                Some(Target::Knowledge(action)) => match *action {
                    Action::OpenTask(row) => self.change_task(&row, options),
                    _ => Ok(()),
                },
                _ => Ok(()),
            },
            _ => return false,
        };
        self.knowledge_result(result);
        true
    }

    pub(super) fn submit_task_filters(&mut self, values: &[&str]) -> Result<(), Error> {
        self.replace_tasks(TaskOptions {
            folder: values[0].into(),
            note: values[1].into(),
            tag: values[2].into(),
            state: when_filled(values[3])
                .unwrap_or("open")
                .parse()
                .map_err(invalid)?,
        })
    }

    fn change_task(&mut self, row: &TaskRow, options: TaskOptions) -> Result<(), Error> {
        if let Some(buffer) = self.note_id(&row.note_id)
            && let Content::Note(note) = &self.buffers[&buffer].content
            && (note.reviewing() || self.buffers[&buffer].dirty())
        {
            return Err(Error::Conflict {
                detail: "Finish editing or recovering this note before changing its tasks.".into(),
            });
        }
        let completed = !row.task.completed;
        self.library()
            .set_task_completed(row.selection(), completed)?;
        let status = if completed {
            "Task completed"
        } else {
            "Task reopened"
        };
        self.message = match self.replace_tasks(options) {
            Ok(()) => status.into(),
            Err(error) => format!("{status}. Refresh failed. {error}"),
        };
        Ok(())
    }

    fn replace_tasks(&mut self, options: TaskOptions) -> Result<(), Error> {
        let fresh = task_view(self.library(), options)?;
        self.replace_active_view(fresh);
        self.message.clear();
        Ok(())
    }

    pub(in crate::tui::workspace) fn refresh_returned_view(&mut self) {
        let Content::View(view) = &self.active().content else {
            return;
        };
        let fresh = match &view.context {
            ViewContext::Tasks(options) => task_view(self.library(), options.clone()),
            ViewContext::Search {
                saved: Some(id), ..
            } => self.refresh_saved_results(id),
            _ => return,
        };
        match fresh {
            Ok(fresh) => self.replace_active_view(fresh),
            Err(error) => self.message = format!("Refresh failed. {error}"),
        }
    }

    fn replace_active_view(&mut self, mut fresh: View) {
        if let Content::View(view) = &mut self.active_mut().content {
            fresh.selected = view.selected.min(fresh.rows.len().saturating_sub(1));
            *view = fresh;
        }
    }
}
