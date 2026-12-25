mod attachments;
mod export;
mod import;
mod links;
mod manage;
mod search;
mod tasks;
mod transfer;

use super::{
    Content, DataCursor, Focus, Library, Note, NoteEditor, Overlay, Position, Row, Target, View,
    Workspace, actions::edit_input, index, views,
};
use crate::tui::views::ViewContext;
use mnemode::{Error, markdown::SourceMap};
use ratatui::{
    Frame,
    crossterm::event::{Event, KeyCode, KeyEvent},
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style, Stylize},
    text::Line,
    widgets::{Clear, Paragraph},
};

pub(in crate::tui) use attachments::attachment_inspector_rows;
pub(in crate::tui) use links::{backlink_rows, broken_rows, missing_rows};
pub(in crate::tui) use manage::{
    metadata_rows, reference_rows, related_rows, tag_actions, trash_row,
};
pub(in crate::tui) use tasks::TaskOptions;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Command {
    Switch,
    Folders,
    CreateFolder,
    Metadata,
    FollowLink,
    InsertLink,
    EditLink,
    Related,
    Backlinks,
    References,
    Attachments,
    ImportMarkdown,
    ExportMarkdown,
    TrashNote,
    SearchOptions,
    Bookmark,
    DefineProperty,
    Refile,
    ExtractSelection,
    ExtractSection,
    PromoteNote,
    MergeNote,
    UndoTransfer,
}

impl Command {
    pub fn needs_note(self) -> bool {
        use Command::*;
        matches!(
            self,
            Metadata
                | FollowLink
                | InsertLink
                | EditLink
                | Related
                | Backlinks
                | References
                | Attachments
                | TrashNote
                | Refile
                | ExtractSelection
                | ExtractSection
                | PromoteNote
                | MergeNote
                | Bookmark
        )
    }
}

pub(super) const COMMANDS: &[(views::Command, &str)] = {
    use Command::*;
    &[
        (views::Command::Knowledge(Switch), "Quick switcher"),
        (views::Command::Knowledge(Refile), "Refile section"),
        (
            views::Command::Knowledge(ExtractSelection),
            "Extract selection",
        ),
        (views::Command::Knowledge(ExtractSection), "Extract section"),
        (
            views::Command::Knowledge(PromoteNote),
            "Promote note to folder",
        ),
        (views::Command::Knowledge(MergeNote), "Merge note"),
        (
            views::Command::Knowledge(UndoTransfer),
            "Undo last transfer",
        ),
        (views::Command::Knowledge(Folders), "Browse folders"),
        (views::Command::Knowledge(CreateFolder), "Create folder"),
        (views::Command::Knowledge(Metadata), "Edit metadata"),
        (
            views::Command::Knowledge(FollowLink),
            "Follow link at cursor",
        ),
        (views::Command::Knowledge(InsertLink), "Insert link"),
        (views::Command::Knowledge(EditLink), "Edit link at cursor"),
        (views::Command::Knowledge(Related), "Related notes"),
        (views::Command::Knowledge(Backlinks), "Backlinks"),
        (views::Command::Knowledge(References), "References"),
        (views::Command::Knowledge(Attachments), "Attachments"),
        (views::Command::Knowledge(ImportMarkdown), "Import Markdown"),
        (views::Command::Knowledge(ExportMarkdown), "Export Markdown"),
        (views::Command::Knowledge(TrashNote), "Move note to Trash"),
        (views::Command::Knowledge(SearchOptions), "Search options"),
        (views::Command::Knowledge(Bookmark), "Toggle bookmark"),
        (views::Command::Knowledge(DefineProperty), "Define property"),
    ]
};

#[derive(Clone)]
pub(in crate::tui) struct Jump {
    pub id: String,
    pub digest: String,
    pub at: usize,
}

#[derive(Clone)]
pub(in crate::tui) enum Action {
    SearchOptions,
    Attachment(attachments::Action),
    Import(std::rc::Rc<import::Reviewed>),
    Export(std::rc::Rc<export::Reviewed>),
    Search(search::Action),
    Link(links::Action),
    Manage(manage::Action),
    Transfer(transfer::Action),
    OpenTask(index::TaskRow),
    EditTask(tasks::TaskTarget),
}

enum Submit {
    Attachment(attachments::Submit),
    Import,
    Export,
    Search(search::Submit),
    Link(links::Submit),
    Manage(manage::Submit),
    Transfer(transfer::Submit),
    TaskFilters,
}

enum NoteIntent {
    Switch(mnemode::Switcher),
    Link(links::Pick),
    Repair(links::Repair),
    Related(manage::Version),
    Refile(Jump),
    Merge(Jump),
}

struct Form {
    title: String,
    fields: Vec<(&'static str, String)>,
    selected: usize,
    submit: Submit,
}

pub(super) struct Dialog(Pane);

enum Pane {
    Notes {
        intent: NoteIntent,
        query: String,
        view: View,
    },
    Menu(View),
    Form(Form),
    Search(search::Input),
}

fn invalid(detail: impl Into<String>) -> Error {
    Error::Invalid {
        path: None,
        detail: detail.into(),
    }
}

fn digest(note: &Note) -> String {
    note.digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn require_version(note: &Note, expected: &str) -> Result<(), Error> {
    if digest(note) == expected {
        Ok(())
    } else {
        Err(Error::Conflict {
            detail: "The source changed. Reopen this view to get its current location or values."
                .into(),
        })
    }
}

fn move_key(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
    )
}

impl Workspace {
    fn active_note(&self) -> &NoteEditor {
        match &self.active().content {
            Content::Note(note) => note,
            _ => unreachable!("command requires a note"),
        }
    }

    fn selected_target(&self) -> Option<Target> {
        match self.focus {
            Focus::Navigation => self.navigation.as_ref(),
            Focus::Inspector => self.inspector.as_ref(),
            Focus::Main => match &self.active().content {
                Content::View(view) => Some(view),
                _ => None,
            },
        }?
        .target()
    }

    fn knowledge_result(&mut self, result: Result<(), Error>) {
        if let Err(error) = result {
            self.message = error.to_string();
        }
    }

    pub(super) fn knowledge_command(&mut self, command: Command) {
        use Command::*;
        self.message.clear();
        let result = match command {
            Switch => self.library().switcher().map(|picker| {
                self.note_picker(NoteIntent::Switch(picker), String::new());
            }),
            FollowLink | InsertLink | EditLink => self.link_command(command),
            SearchOptions => self.search_options(),
            Attachments => self.attachments_menu(),
            ExportMarkdown => {
                self.export_form();
                Ok(())
            }
            ImportMarkdown => {
                self.import_form();
                Ok(())
            }
            Refile | ExtractSelection | ExtractSection | PromoteNote | MergeNote | UndoTransfer => {
                self.transfer_command(command)
            }
            _ => self.manage_command(command),
        };
        self.knowledge_result(result);
    }

    pub(super) fn knowledge_action(&mut self, action: Action) {
        self.message.clear();
        let result = match action {
            Action::SearchOptions => self.search_options(),
            Action::Attachment(choice) => self.attachment_action(choice),
            Action::Import(reviewed) => self.confirm_import(&reviewed),
            Action::Export(reviewed) => self.confirm_export(&reviewed),
            Action::Search(action) => self.search_action(action),
            Action::Link(action) => self.link_action(action),
            Action::Manage(action) => self.manage_action(action),
            Action::Transfer(action) => self.transfer_action(action),
            Action::OpenTask(row) => self.open_task(&row),
            Action::EditTask(target) => self.apply_task(target),
        };
        self.knowledge_result(result);
    }

    fn set_dialog(&mut self, pane: Pane) {
        self.overlay = Some(Overlay::Knowledge(Box::new(Dialog(pane))));
    }

    fn menu(&mut self, title: impl Into<String>, rows: Vec<Row>) {
        self.set_dialog(Pane::Menu(View::new(title, rows)));
    }

    fn form<const N: usize>(
        &mut self,
        title: impl Into<String>,
        fields: [(&'static str, String); N],
        submit: Submit,
    ) {
        self.set_dialog(Pane::Form(Form {
            title: title.into(),
            fields: fields.into(),
            selected: 0,
            submit,
        }));
    }

    fn note_picker(&mut self, intent: NoteIntent, query: String) {
        let view = self.note_choices(&intent, &query);
        self.set_dialog(Pane::Notes {
            intent,
            query,
            view,
        });
    }

    fn note_choices(&self, intent: &NoteIntent, query: &str) -> View {
        let choices = match intent {
            NoteIntent::Switch(picker) => picker.rank(query),
            _ => self.library().quick_switch(query),
        };
        let rows = match choices {
            Ok(notes) => notes
                .into_iter()
                .map(|note| {
                    Row::new(
                        format!("{} · {} [{}]", note.folder_path, note.title, note.id),
                        Target::Note(note.id),
                    )
                })
                .collect(),
            Err(error) => vec![Row::text(format!("Read failed. {error}"))],
        };
        View::new("Choose note", rows)
    }

    pub(super) fn jump(&mut self, jump: Jump) {
        let result = self.open_passage(&jump);
        self.knowledge_result(result);
    }

    fn open_passage(&mut self, jump: &Jump) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        let note = self.library().read_note(&jump.id)?;
        require_version(&note, &jump.digest)?;
        self.visit_source(note, jump.at)
    }

    fn visit_source(&mut self, note: Note, at: usize) -> Result<(), Error> {
        let offset = at
            .checked_sub(note.body_range().start)
            .ok_or_else(|| invalid("The selected passage is outside the note body."))?;
        let location = SourceMap::new(note.body())
            .position(offset)
            .ok_or_else(|| invalid("The selected passage is outside the note body."))?;
        self.visit(note, Some(DataCursor(location.line, location.column)), None);
        Ok(())
    }

    fn visit(&mut self, note: Note, cursor: Option<DataCursor>, query: Option<&str>) {
        if !self.flush() {
            return;
        }
        let expected = note.digest();
        let id = self
            .note_id(note.id())
            .unwrap_or_else(|| self.insert(Content::Note(Box::new(NoteEditor::new(note)))));
        if id != self.active || cursor.is_some() {
            self.remember();
        }
        self.activate_with_query(id, query);
        if let Some(cursor) = cursor {
            if self.active_note().reviewing() {
                self.message = "Finish draft recovery, then reopen the passage.".into();
            } else if self.active_note().base.digest() != expected || self.active().dirty() {
                self.message =
                    "The open buffer changed. Refresh the results before jumping.".into();
            } else {
                self.active_mut().restore(Position::Text(cursor));
            }
        }
    }

    pub(super) fn handle_knowledge(&mut self, mut dialog: Dialog, event: Event) -> bool {
        let key = match &event {
            Event::Key(KeyEvent { code, .. }) => Some(*code),
            _ => None,
        };
        match &mut dialog.0 {
            Pane::Notes {
                intent,
                query,
                view,
            } => {
                if key == Some(KeyCode::Enter) {
                    if let Some(Target::Note(id)) = view.target() {
                        self.message.clear();
                        let result = match intent {
                            NoteIntent::Switch(picker) => {
                                picker.resolve(self.library(), &id).map(|note| {
                                    self.visit(note, None, Some(query));
                                })
                            }
                            NoteIntent::Refile(jump) => self.refile_target(jump.clone(), &id),
                            NoteIntent::Merge(jump) => self.merge_target(jump, &id),
                            NoteIntent::Link(pick) => self.link_destination(pick.clone(), &id),
                            NoteIntent::Repair(repair) => self.review_replacement(repair, &id),
                            NoteIntent::Related(source) => self.pick_related(source, &id),
                        };
                        match result {
                            Ok(()) => return false,
                            Err(error) => self.message = error.to_string(),
                        }
                    }
                } else if key.is_some_and(move_key) {
                    view.move_selection(key.expect("movement key"));
                } else if edit_input(query, &event) {
                    self.message.clear();
                    *view = self.note_choices(intent, query);
                }
            }
            Pane::Menu(view) => {
                if key == Some(KeyCode::Enter) {
                    if let Some(target) = view.target() {
                        return self.follow(target);
                    }
                } else if let Some(code) = key {
                    view.move_selection(code);
                }
            }
            Pane::Form(form) => match key {
                Some(KeyCode::Enter) => {
                    let values: Vec<_> = form
                        .fields
                        .iter()
                        .map(|(_, value)| value.as_str())
                        .collect();
                    let result = match &form.submit {
                        Submit::Transfer(submit) => self.submit_transfer(submit, &values),
                        Submit::Manage(submit) => self.submit_manage(submit, &values),
                        Submit::Search(submit) => self.submit_search(submit, &values),
                        Submit::Link(submit) => self.submit_link(submit, &values),
                        Submit::Attachment(choice) => self.submit_attachment(choice, &values),
                        Submit::Import => self.submit_import(&values),
                        Submit::Export => self.submit_export(&values),
                        Submit::TaskFilters => self.submit_task_filters(&values),
                    };
                    if let Err(error) = result {
                        self.message = error.to_string();
                    } else {
                        return false;
                    }
                }
                Some(KeyCode::Tab | KeyCode::Down) => {
                    form.selected = (form.selected + 1) % form.fields.len();
                }
                Some(KeyCode::BackTab | KeyCode::Up) => {
                    form.selected = (form.selected + form.fields.len() - 1) % form.fields.len();
                }
                _ => {
                    if edit_input(&mut form.fields[form.selected].1, &event) {
                        self.message.clear();
                    }
                }
            },
            Pane::Search(input) => {
                if self.handle_search(input, event, key) {
                    return false;
                }
            }
        }
        self.set_dialog(dialog.0);
        false
    }

    fn refresh_view(&mut self) {
        self.update_inspector();
        if self.navigation.is_some()
            && let Ok(mut view) = views::sidebar(self.library())
        {
            let previous = self.navigation.as_ref().expect("sidebar is open");
            view.selected = previous.selected.min(view.rows.len().saturating_sub(1));
            self.navigation = Some(view);
        }
        if let Content::View(view) = &self.active().content {
            let fresh = match &view.context {
                ViewContext::Library(command) => views::library_view(self.library(), *command),
                ViewContext::Folder(id) => manage::folder_view(self.library(), id),
                ViewContext::Management(command, id) => {
                    manage::refreshed_management(self.library(), *command, id)
                }
                ViewContext::Topic(topic) => links::topic_view(self.library(), topic),
                _ => return,
            };
            let selected = view.selected;
            if let Ok(mut fresh) = fresh {
                fresh.selected = selected.min(fresh.rows.len().saturating_sub(1));
                self.active_mut().content = Content::View(fresh);
            }
        }
    }
}

fn safe_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

impl Dialog {
    pub(super) fn help(&self) -> &'static str {
        match &self.0 {
            Pane::Notes { .. } => "Type to filter   Up/Down Select   Enter Open   Esc Return",
            Pane::Menu(_) => "Up/Down Select   Enter Confirm   Esc Return",
            Pane::Form(form) if matches!(form.submit, Submit::TaskFilters) => {
                "Tab/Shift+Tab Field   Ctrl+U Clear   Enter Apply   Esc Return"
            }
            Pane::Form(form) if matches!(form.submit, Submit::Import) => {
                "Tab/Shift+Tab Field   Ctrl+U Clear   Enter Preview   Esc Cancel"
            }
            Pane::Form(_) => "Tab/Shift+Tab Field   Ctrl+U Clear   Enter Save   Esc Return",
            Pane::Search(_) => "Tab Complete   Enter Search   Ctrl+U Clear   Esc Return",
        }
    }

    pub(super) fn render(&self, frame: &mut Frame, area: Rect, message: &str) -> Line<'static> {
        frame.render_widget(Clear, area);
        let [header, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
        let title = match &self.0 {
            Pane::Notes {
                intent,
                query,
                view,
            } => {
                view.render(frame, body, true);
                let label = match intent {
                    NoteIntent::Switch(_) => "Quick switcher",
                    NoteIntent::Refile(_) => "Refile into",
                    NoteIntent::Merge(_) => "Merge into",
                    NoteIntent::Link(_) | NoteIntent::Repair(_) => "Choose link target",
                    NoteIntent::Related(_) => "Choose related note",
                };
                format!("{label}: {query}")
            }
            Pane::Menu(view) => {
                view.render(frame, body, true);
                view.title.clone()
            }
            Pane::Form(form) => {
                let rows = usize::from(body.height).max(1);
                let start = (form.selected + 1).saturating_sub(rows);
                let lines: Vec<_> = form
                    .fields
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(rows)
                    .map(|(index, (label, text))| {
                        if index == form.selected {
                            Line::from(format!("> {label}: {}", safe_line(text)))
                                .style(Style::default().add_modifier(Modifier::REVERSED))
                        } else {
                            Line::from(format!("  {label}: {}", safe_line(text)))
                        }
                    })
                    .collect();
                frame.render_widget(Paragraph::new(lines), body);
                form.title.clone()
            }
            Pane::Search(input) => input.render(frame, body),
        };
        frame.render_widget(Line::from(safe_line(&title)).bold(), header);
        Line::from(if message.is_empty() {
            "Esc Return".into()
        } else {
            safe_line(message)
        })
    }
}
