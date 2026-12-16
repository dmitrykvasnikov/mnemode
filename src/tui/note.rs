use std::time::{Duration, Instant};

use mnemode::{
    DraftSession, Error, Library, Note, NoteEdit,
    markdown::{Markdown, SourceMap},
};
use ratatui::{
    crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    style::{Modifier, Style},
    text::{Line, Span},
};
use ratatui_textarea::{CursorMove, DataCursor, TextArea};

enum Mode {
    Edit,
    Find(String),
    ConfirmDiscard,
}

const IDLE: Duration = Duration::from_secs(2);
const CHECK_INTERVAL: Duration = Duration::from_millis(400);

struct Review {
    disk: TextArea<'static>,
    show_disk: bool,
    can_resume: bool,
}

pub(super) struct NoteEditor {
    pub(super) base: Note,
    pub(super) text: TextArea<'static>,
    mode: Mode,
    message: String,
    drafts: Option<DraftSession>,
    warning: Option<String>,
    review: Option<Review>,
    save_at: Option<Instant>,
    next_check: Instant,
}

pub(super) fn textarea(body: &str) -> TextArea<'static> {
    // Splitting explicitly keeps the final empty line and existing CRLF bytes.
    let mut text = TextArea::new(body.split('\n').map(str::to_owned).collect());
    text.set_cursor_line_style(Style::default());
    text.set_hard_tab_indent(true);
    text
}

impl NoteEditor {
    pub(super) fn new(base: Note) -> Self {
        let (drafts, recovered, warning) = match DraftSession::open(&base) {
            Ok((session, body)) => (Some(session), body, None),
            Err(error) => (None, None, Some(error.to_string())),
        };
        let text = textarea(recovered.as_deref().unwrap_or_else(|| base.body()));
        let review = recovered.map(|_| Review {
            disk: textarea(base.body()),
            show_disk: false,
            can_resume: drafts
                .as_ref()
                .is_some_and(|session| session.matches_base(&base)),
        });
        Self {
            base,
            text,
            drafts,
            review,
            warning,
            mode: Mode::Edit,
            message: String::new(),
            save_at: None,
            next_check: Instant::now() + CHECK_INTERVAL,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.base
            .body()
            .split('\n')
            .ne(self.text.lines().iter().map(String::as_str))
    }

    fn changed(&mut self) {
        self.message.clear();
        let dirty = self.dirty();
        self.save_at = dirty.then(|| Instant::now() + IDLE);
        if let Some(session) = &mut self.drafts {
            let result = if dirty {
                session.checkpoint(&self.base, &self.text.lines().join("\n"))
            } else {
                session.clear()
            };
            self.warning = result.err().map(|e| e.to_string());
        }
    }

    pub(super) fn tick(&mut self, library: &Library) {
        let now = Instant::now();
        if self.review.is_some() || matches!(self.mode, Mode::ConfirmDiscard) {
            self.next_check = now + CHECK_INTERVAL;
            return;
        }
        if self.save_at.is_some_and(|deadline| deadline <= now) {
            self.save(library, true);
        } else if now >= self.next_check {
            self.refresh(library);
        } else {
            return;
        }
        self.next_check = now + CHECK_INTERVAL;
    }

    pub(super) fn refresh(&mut self, library: &Library) {
        match library.read_note(self.base.id()) {
            Ok(note) if self.base.digest() != note.digest() => {
                if self.dirty() {
                    self.review = Some(Review {
                        disk: textarea(note.body()),
                        show_disk: false,
                        can_resume: false,
                    });
                    self.mode = Mode::Edit;
                    self.save_at = None;
                    self.message.clear();
                } else {
                    self.text = textarea(note.body());
                    self.base = note;
                    self.message = "Reloaded disk changes".into();
                }
            }
            Err(error) => self.message = format!("Read failed. {error}"),
            _ => {}
        }
    }

    fn clear_draft(&mut self) -> bool {
        if let Some(session) = &mut self.drafts {
            self.warning = session.clear().err().map(|e| e.to_string());
            return self.warning.is_none();
        }
        true
    }

    pub(super) fn keep_draft(&mut self) -> bool {
        if let Some(session) = &self.drafts
            && self.warning.is_none()
        {
            self.warning = session
                .verify_checkpoint()
                .err()
                .map(|error| error.to_string());
            return self.warning.is_none();
        }
        false
    }

    pub(super) fn save(&mut self, library: &Library, idle: bool) -> bool {
        self.save_at = None;
        if !self.dirty() {
            self.message = "No changes to save".into();
            return true;
        }
        let body = self.text.lines().join("\n");
        let saved = if idle {
            library.autosave(&self.base, &body)
        } else {
            library.edit_note(
                &self.base,
                NoteEdit {
                    body: Some(&body),
                    title: None,
                },
            )
        };
        match saved {
            Ok(note) => {
                if body != note.body() {
                    self.sync_saved_labels(&body, note.body());
                }
                self.base = note;
                self.message = "Saved".into();
                self.clear_draft()
            }
            Err(error) => {
                self.message = format!("Save failed. {error}");
                if matches!(error, Error::Conflict { .. }) {
                    self.refresh(library);
                }
                false
            }
        }
    }

    fn sync_saved_labels(&mut self, before: &str, after: &str) {
        let old = Markdown::parse(before);
        let new = Markdown::parse(after);
        let map = SourceMap::new(before);
        let DataCursor(row, original_column) = self.text.cursor();
        let selection = self.text.selection_range();
        let mut edits = Vec::new();
        for (old, new) in old.native_links.iter().zip(&new.native_links) {
            let (Some(old), Some(new)) = (&old.label, &new.label) else {
                continue;
            };
            let replacement = &after[new.span.clone()];
            if &before[old.span.clone()] != replacement
                && let (Some(start), Some(end)) =
                    (map.position(old.span.start), map.position(old.span.end))
            {
                edits.push((start, end, replacement));
            }
        }
        let relocate = |row: usize, mut column: usize| {
            for (start, end, replacement) in edits.iter().rev() {
                if row == start.line && column > start.column {
                    let width = replacement.chars().count();
                    column = if column >= end.column {
                        column - (end.column - start.column) + width
                    } else {
                        start.column + (column - start.column).min(width)
                    };
                }
            }
            column
        };
        let column = relocate(row, original_column);
        let jump = |row: usize, column: usize| {
            CursorMove::Jump(
                u16::try_from(row).unwrap_or(u16::MAX),
                u16::try_from(column).unwrap_or(u16::MAX),
            )
        };
        if edits.iter().all(|(start, end, _)| {
            end.line <= usize::from(u16::MAX)
                && end.column <= usize::from(u16::MAX)
                && start.line == end.line
        }) {
            self.text.cancel_selection();
            for (start, end, replacement) in edits.iter().rev() {
                self.text.move_cursor(jump(start.line, start.column));
                self.text.start_selection();
                self.text.move_cursor(jump(end.line, end.column));
                self.text.insert_str(replacement);
            }
        }
        if !self
            .text
            .lines()
            .iter()
            .map(String::as_str)
            .eq(after.split('\n'))
        {
            let search = self
                .text
                .search_pattern()
                .map(|pattern| pattern.as_str().to_owned());
            self.text = textarea(after);
            if let Some(search) = search {
                let _ = self.text.set_search_pattern(search);
            }
        }
        if let Some((start, end)) = selection {
            let (other_row, other_column) = if (row, original_column) == start {
                end
            } else {
                start
            };
            self.text
                .move_cursor(jump(other_row, relocate(other_row, other_column)));
            self.text.start_selection();
        }
        self.text.move_cursor(jump(row, column));
    }

    fn review_key(&mut self, library: &Library, key: KeyEvent) -> bool {
        let review = self.review.as_mut().expect("in review");
        match (key.code, key.modifiers) {
            (KeyCode::Tab, _) => review.show_disk = !review.show_disk,
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => {
                if self.warning.is_some() {
                    self.mode = Mode::ConfirmDiscard;
                } else {
                    return self.keep_draft();
                }
            }
            (KeyCode::Char('d'), KeyModifiers::CONTROL) => self.mode = Mode::ConfirmDiscard,
            (KeyCode::Char('r'), KeyModifiers::NONE) if review.can_resume => {
                self.review = None;
                self.message = "Resumed. Ctrl+S to save".into();
                self.refresh(library);
            }
            (KeyCode::Char('n'), KeyModifiers::CONTROL) => {
                let body = self.text.lines().join("\n");
                match library.copy_draft(&self.base, &body) {
                    Ok(copy) => {
                        self.clear_draft();
                        self.review = None;
                        self.text = textarea(self.base.body());
                        self.refresh(library);
                        self.message = format!("Copied draft to {}", copy.id());
                    }
                    Err(error) => self.message = format!("Copy failed. {error}"),
                }
            }
            (
                KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Home
                | KeyCode::End,
                KeyModifiers::NONE,
            ) => {
                let view = if review.show_disk {
                    &mut review.disk
                } else {
                    &mut self.text
                };
                view.input(key);
            }
            _ => {}
        }
        false
    }

    pub(super) fn handle(&mut self, library: &Library, event: Event) -> bool {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match &mut self.mode {
                Mode::Edit if self.review.is_some() => return self.review_key(library, key),
                Mode::Edit => return self.edit_key(library, key),
                Mode::Find(query) => match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => self.mode = Mode::Edit,
                    (KeyCode::Enter, _) => {
                        let query = regex::escape(query);
                        self.mode = Mode::Edit;
                        match self.text.set_search_pattern(&query) {
                            Ok(()) if query.is_empty() => self.message.clear(),
                            Ok(()) => self.find_next(true),
                            Err(_) => self.message = "Find query is too large".into(),
                        }
                    }
                    (KeyCode::Backspace, _) => {
                        query.pop();
                    }
                    (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => query.push(ch),
                    _ => {}
                },
                Mode::ConfirmDiscard => match key.code {
                    KeyCode::Char('d') if key.modifiers.is_empty() => {
                        self.mode = Mode::Edit;
                        return self.clear_draft();
                    }
                    KeyCode::Char('k') if self.warning.is_none() => {
                        self.mode = Mode::Edit;
                        return self.keep_draft();
                    }
                    KeyCode::Esc => self.mode = Mode::Edit,
                    _ => {}
                },
            },
            Event::Paste(paste) => match &mut self.mode {
                Mode::Edit if self.review.is_some() => (),
                Mode::Edit => {
                    self.text.insert_str(paste);
                    self.changed();
                }
                Mode::Find(query) => query.extend(paste.chars().filter(|ch| !ch.is_control())),
                Mode::ConfirmDiscard => {}
            },
            // Each draw measures the terminal again, including after resize.
            _ => {}
        }
        false
    }

    fn edit_key(&mut self, library: &Library, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => {
                self.save(library, false);
            }
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => {
                if self.save(library, false) {
                    return true;
                }
                if self.review.is_none() {
                    self.mode = Mode::ConfirmDiscard;
                }
            }
            (KeyCode::Char('f'), KeyModifiers::CONTROL) => self.mode = Mode::Find(String::new()),
            (KeyCode::F(3), KeyModifiers::NONE) => self.find_next(false),
            (KeyCode::Esc, _) => {
                self.text.cancel_selection();
                let _ = self.text.set_search_pattern("");
                self.message.clear();
            }
            _ => {
                if self.delete_crlf(key) || self.text.input(key) {
                    self.changed();
                }
                self.skip_crlf_interior();
            }
        }
        false
    }

    fn find_next(&mut self, include_cursor: bool) {
        self.text.cancel_selection();
        self.message = if self.text.search_pattern().is_none() {
            "Ctrl+F to enter a find query"
        } else if self.text.search_forward(include_cursor) {
            "Match"
        } else {
            "No match"
        }
        .into();
    }

    fn crlf_column(&self, row: usize) -> Option<usize> {
        let lines = self.text.lines();
        if row + 1 < lines.len() {
            return lines[row]
                .strip_suffix('\r')
                .map(|line| line.chars().count());
        }
        None
    }

    fn delete_crlf(&mut self, key: KeyEvent) -> bool {
        if self.text.is_selecting() || !key.modifiers.is_empty() {
            return false;
        }
        let DataCursor(row, col) = self.text.cursor();
        match key.code {
            KeyCode::Delete if self.crlf_column(row) == Some(col) => {}
            KeyCode::Backspace if col == 0 && row > 0 && self.crlf_column(row - 1).is_some() => {
                self.text.move_cursor(CursorMove::Back);
                self.skip_crlf_interior();
            }
            _ => return false,
        }
        self.text.delete_str(2)
    }

    fn skip_crlf_interior(&mut self) {
        let DataCursor(row, col) = self.text.cursor();
        if let Some(previous) = col.checked_sub(1)
            && self.crlf_column(row) == Some(previous)
        {
            let direction = if previous == 0 {
                CursorMove::Head
            } else {
                CursorMove::Back
            };
            self.text.move_cursor(direction);
        }
    }

    pub(super) fn deadline(&self) -> Instant {
        self.save_at
            .map_or(self.next_check, |at| at.min(self.next_check))
    }

    pub(super) fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub(super) fn modal(&self) -> bool {
        !matches!(self.mode, Mode::Edit)
    }

    pub(super) fn visible(&self) -> &TextArea<'static> {
        match &self.review {
            Some(review) if review.show_disk => &review.disk,
            _ => &self.text,
        }
    }

    pub(super) fn status(&self) -> Line<'_> {
        match &self.mode {
            Mode::Edit => {
                let mut status = if let Some(review) = &self.review {
                    let state = if review.can_resume {
                        "Recovered draft"
                    } else {
                        "Conflict"
                    };
                    let view = if review.show_disk { "Disk" } else { "Draft" };
                    format!("{state}  |  {view} (read only)")
                } else if self.dirty() {
                    "Modified".into()
                } else {
                    "Clean".into()
                };
                if !self.message.is_empty() {
                    status.push_str(&format!("  |  {}", self.message));
                }
                if let Some(warning) = &self.warning {
                    status.push_str(&format!("  |  Unprotected draft. {warning}"));
                }
                Line::from(status)
            }
            Mode::Find(query) => Line::from(vec![
                Span::raw("Find: "),
                Span::raw(query),
                Span::styled(" ", Style::default().add_modifier(Modifier::REVERSED)),
            ]),
            Mode::ConfirmDiscard => Line::from(format!(
                "Unsaved changes. d Discard and quit   Esc Cancel  {}",
                self.message
            )),
        }
    }

    pub(super) fn help(&self) -> &'static str {
        match self.mode {
            Mode::Find(_) => "Enter Find   Esc Cancel",
            Mode::ConfirmDiscard if self.warning.is_none() => "k Keep draft and quit",
            Mode::ConfirmDiscard => "No safe checkpoint. Esc to return",
            Mode::Edit if self.review.is_some() => match &self.review {
                Some(review) if review.can_resume => {
                    "Tab Compare   r Resume   Ctrl+N Copy   Ctrl+Q Keep draft"
                }
                _ if self.warning.is_some() => {
                    "Tab Compare   Ctrl+N Copy   Ctrl+D Discard   Ctrl+Q Quit"
                }
                _ => "Tab Compare   Ctrl+N Copy   Ctrl+D Discard   Ctrl+Q Keep draft",
            },
            _ => "F1 Commands  F2 Buffers  F6 Focus  Ctrl+S Save  Ctrl+F Find  Ctrl+Q Quit",
        }
    }
}
