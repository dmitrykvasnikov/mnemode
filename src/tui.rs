use std::{
    io,
    time::{Duration, Instant},
};

use mnemode::{
    DraftSession, Error, Library, Note, NoteEdit,
    markdown::{Markdown, SourceMap},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    crossterm::{
        cursor::Show,
        event::{
            self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent,
            KeyEventKind, KeyModifiers,
        },
        execute,
        style::{Attribute, SetAttribute},
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
    layout::{Constraint, Layout, Size},
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use ratatui_textarea::{CursorMove, DataCursor, TextArea};

pub(crate) fn run(library: Library, inbox: Note) -> io::Result<()> {
    let mut editor = Editor::new(library, inbox);
    let modes = TerminalModes::enter()?;
    let result = (|| {
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        loop {
            editor.tick();
            let area = terminal.draw(|frame| editor.render(frame))?.area;
            let size = Size::new(area.width, area.height);
            loop {
                let deadline = editor
                    .save_at
                    .map_or(editor.next_check, |at| at.min(editor.next_check));
                let wait = deadline.saturating_duration_since(Instant::now());
                if event::poll(wait.min(Duration::from_millis(150)))? {
                    if editor.handle(event::read()?) {
                        return Ok(());
                    }
                    break;
                }
                // Some terminal sessions update their size without waking the
                // event reader. Redraw if the dimensions have changed.
                if terminal.size()? != size || deadline <= Instant::now() {
                    break;
                }
            }
        }
    })();
    let restored = modes.restore();
    result.and(restored)
}

struct TerminalModes {
    active: bool,
}

impl TerminalModes {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let modes = Self { active: true };
        execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(modes)
    }

    fn restore(mut self) -> io::Result<()> {
        let result = Self::reset();
        self.active = result.is_err();
        result
    }

    fn reset() -> io::Result<()> {
        let raw = disable_raw_mode();
        let screen = execute!(
            io::stdout(),
            DisableBracketedPaste,
            SetAttribute(Attribute::Reset),
            LeaveAlternateScreen,
            Show
        );
        raw.and(screen)
    }
}

impl Drop for TerminalModes {
    fn drop(&mut self) {
        if self.active {
            let _ = Self::reset();
        }
    }
}

enum Mode {
    Edit,
    Find(String),
    SwitchPath(String),
    ConfirmSwitch(Library),
    ConfirmDiscard,
}

const IDLE: Duration = Duration::from_secs(2);
const CHECK_INTERVAL: Duration = Duration::from_millis(400);

struct Review {
    disk: TextArea<'static>,
    show_disk: bool,
    can_resume: bool,
}

struct Editor {
    library: Library,
    base: Note,
    text: TextArea<'static>,
    mode: Mode,
    message: String,
    drafts: Option<DraftSession>,
    warning: Option<String>,
    review: Option<Review>,
    save_at: Option<Instant>,
    next_check: Instant,
}

fn textarea(body: &str) -> TextArea<'static> {
    // Splitting explicitly keeps the final empty line and existing CRLF bytes.
    let mut text = TextArea::new(body.split('\n').map(str::to_owned).collect());
    text.set_cursor_line_style(Style::default());
    text.set_hard_tab_indent(true);
    text
}

impl Editor {
    fn new(library: Library, base: Note) -> Self {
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
            library,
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

    fn dirty(&self) -> bool {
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

    fn tick(&mut self) {
        let now = Instant::now();
        if self.review.is_some()
            || matches!(self.mode, Mode::ConfirmDiscard | Mode::ConfirmSwitch(_))
        {
            self.next_check = now + CHECK_INTERVAL;
            return;
        }
        if self.save_at.is_some_and(|deadline| deadline <= now) {
            self.save(true);
        } else if now >= self.next_check {
            self.refresh();
        } else {
            return;
        }
        self.next_check = now + CHECK_INTERVAL;
    }

    fn refresh(&mut self) {
        match self.library.read_note(self.base.id()) {
            Ok(note) if self.base.digest() != note.digest() => {
                if self.dirty() {
                    self.review = Some(Review {
                        disk: textarea(note.body()),
                        show_disk: false,
                        can_resume: false,
                    });
                    if !matches!(self.mode, Mode::SwitchPath(_)) {
                        self.mode = Mode::Edit;
                    }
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

    fn keep_draft(&mut self) -> bool {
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

    fn save(&mut self, idle: bool) -> bool {
        self.save_at = None;
        if !self.dirty() {
            self.message = "No changes to save".into();
            return true;
        }
        let body = self.text.lines().join("\n");
        let saved = if idle {
            self.library.autosave(&self.base, &body)
        } else {
            self.library.edit_note(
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
                    self.refresh();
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

    fn request_switch(&mut self, path: String) {
        self.mode = Mode::Edit;
        if path.is_empty() {
            return;
        }
        let destination = self.library.open_for_switch(&path).and_then(|library| {
            let inbox = library.inbox()?;
            Ok((library, inbox))
        });
        match destination {
            Ok((library, inbox)) => {
                if self.library.same_local_library(&library) {
                    self.message = "This library is already open".into();
                } else if self.review.is_none() && self.save(false) {
                    self.switch(library, inbox);
                } else {
                    self.mode = Mode::ConfirmSwitch(library);
                }
            }
            Err(error) => self.message = format!("Open failed. {error}"),
        }
    }

    fn switch(&mut self, library: Library, inbox: Note) {
        let refresh = mnemode::index::refresh_if_present(library.path());
        *self = Self::new(library, inbox);
        self.message = match refresh {
            Ok(()) => "Switched library".into(),
            Err(error) => format!("Index refresh failed. {error}"),
        };
    }

    fn review_key(&mut self, key: KeyEvent) -> bool {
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
                self.refresh();
            }
            (KeyCode::Char('n'), KeyModifiers::CONTROL) => {
                let body = self.text.lines().join("\n");
                match self.library.copy_draft(&self.base, &body) {
                    Ok(copy) => {
                        self.clear_draft();
                        self.review = None;
                        self.text = textarea(self.base.body());
                        self.refresh();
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

    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match &mut self.mode {
                Mode::Edit
                    if (key.code, key.modifiers) == (KeyCode::Char('l'), KeyModifiers::CONTROL) =>
                {
                    self.mode = Mode::SwitchPath(String::new());
                }
                Mode::Edit if self.review.is_some() => return self.review_key(key),
                Mode::Edit => return self.edit_key(key),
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
                Mode::SwitchPath(path) => match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => self.mode = Mode::Edit,
                    (KeyCode::Enter, _) => {
                        let path = std::mem::take(path);
                        self.request_switch(path);
                    }
                    (KeyCode::Backspace, _) => {
                        path.pop();
                    }
                    (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => path.push(ch),
                    _ => {}
                },
                Mode::ConfirmSwitch(_) => match (key.code, key.modifiers) {
                    (KeyCode::Esc, _) => self.mode = Mode::Edit,
                    (KeyCode::Char('k'), KeyModifiers::NONE) if self.keep_draft() => {
                        if let Mode::ConfirmSwitch(library) =
                            std::mem::replace(&mut self.mode, Mode::Edit)
                        {
                            // Recheck the destination after the confirmation wait.
                            match library.inbox() {
                                Ok(inbox) => self.switch(library, inbox),
                                Err(error) => self.message = format!("Open failed. {error}"),
                            }
                        }
                    }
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
                Mode::Find(query) | Mode::SwitchPath(query) => {
                    query.extend(paste.chars().filter(|ch| !ch.is_control()))
                }
                Mode::ConfirmDiscard | Mode::ConfirmSwitch(_) => {}
            },
            // Each draw measures the terminal again, including after resize.
            _ => {}
        }
        false
    }

    fn edit_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => {
                self.save(false);
            }
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => {
                if self.save(false) {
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

    fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        let status_rows = if !matches!(self.mode, Mode::Find(_))
            && (self.message.contains("failed.") || self.warning.is_some() || self.review.is_some())
            && area.height >= 8
        {
            3
        } else {
            1
        };
        let [title, body, status, help] = Layout::vertical([
            Constraint::Length(u16::from(area.height >= 5)),
            Constraint::Fill(1),
            Constraint::Length(status_rows),
            Constraint::Length(u16::from(area.height >= 5)),
        ])
        .areas(area);
        let title_line = Line::from(format!(
            "{} [{}]  |  {}",
            self.base.title(),
            self.base.id(),
            self.library.path().display()
        ))
        .bold();
        frame.render_widget(title_line, title);
        let visible = match &self.review {
            Some(review) if review.show_disk => &review.disk,
            _ => &self.text,
        };
        frame.render_widget(visible, body);

        let status_line = match &self.mode {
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
            Mode::SwitchPath(path) => Line::from(vec![
                Span::raw("Open library: "),
                Span::raw(path),
                Span::styled(" ", Style::default().add_modifier(Modifier::REVERSED)),
            ]),
            Mode::ConfirmSwitch(_) => Line::from(if let Some(warning) = &self.warning {
                format!("Switch paused. Unprotected draft. {warning}")
            } else if self.message.is_empty() {
                "Switch paused. Your draft is still open".into()
            } else {
                format!("Switch paused. {}", self.message)
            }),
            Mode::ConfirmDiscard => Line::from(format!(
                "Unsaved changes. d Discard and quit   Esc Cancel  {}",
                self.message
            )),
        };
        frame.render_widget(
            Paragraph::new(status_line).wrap(Wrap { trim: false }),
            status,
        );
        let keys = match self.mode {
            Mode::Find(_) => "Enter Find   Esc Cancel",
            Mode::SwitchPath(_) => "Enter Open   Esc Cancel",
            Mode::ConfirmSwitch(_) if self.warning.is_none() => {
                "k Keep draft and switch   Esc Cancel"
            }
            Mode::ConfirmSwitch(_) => "Esc Return to current library",
            Mode::ConfirmDiscard if self.warning.is_none() => "k Keep draft and quit",
            Mode::ConfirmDiscard => "No safe checkpoint. Esc to return",
            Mode::Edit if self.review.is_some() => match &self.review {
                Some(review) if review.can_resume => {
                    "Tab Compare   r Resume   Ctrl+N Copy   Ctrl+L Open   Ctrl+Q Keep draft"
                }
                _ if self.warning.is_some() => {
                    "Tab Compare   Ctrl+N Copy   Ctrl+D Discard   Ctrl+L Open   Ctrl+Q Quit"
                }
                _ => "Tab Compare   Ctrl+N Copy   Ctrl+D Discard   Ctrl+L Open   Ctrl+Q Keep draft",
            },
            _ => "Ctrl+S Save   Ctrl+F Find   Ctrl+L Open library   Ctrl+Q Quit",
        };
        frame.render_widget(Line::from(keys), help);
    }
}
