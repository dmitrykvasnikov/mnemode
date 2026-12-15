use std::{io, time::Duration};

use mnemode::{Library, Note, NoteEdit};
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
            let area = terminal.draw(|frame| editor.render(frame))?.area;
            let size = Size::new(area.width, area.height);
            loop {
                if event::poll(Duration::from_millis(150))? {
                    if editor.handle(event::read()?) {
                        return Ok(());
                    }
                    break;
                }
                // Some terminal sessions update their size without waking the
                // event reader. Redraw if the dimensions have changed.
                if terminal.size()? != size {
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
    ConfirmDiscard,
}

struct Editor {
    library: Library,
    base: Note,
    text: TextArea<'static>,
    mode: Mode,
    message: String,
}

impl Editor {
    fn new(library: Library, base: Note) -> Self {
        // Splitting explicitly keeps the final empty line and existing CRLF bytes.
        let mut text = TextArea::new(base.body().split('\n').map(str::to_owned).collect());
        text.set_cursor_line_style(Style::default());
        text.set_hard_tab_indent(true);
        Self {
            library,
            base,
            text,
            mode: Mode::Edit,
            message: String::new(),
        }
    }

    fn dirty(&self) -> bool {
        self.base
            .body()
            .split('\n')
            .ne(self.text.lines().iter().map(String::as_str))
    }

    fn save(&mut self) {
        if !self.dirty() {
            self.message = "No changes to save".into();
            return;
        }
        let body = self.text.lines().join("\n");
        match self.library.edit_note(
            &self.base,
            NoteEdit {
                body: Some(&body),
                title: None,
            },
        ) {
            Ok(note) => {
                self.base = note;
                self.message = "Saved".into();
            }
            Err(error) => self.message = format!("Save failed. {error}"),
        }
    }

    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => match &mut self.mode {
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
                Mode::ConfirmDiscard => match key.code {
                    KeyCode::Char('d') if key.modifiers.is_empty() => return true,
                    KeyCode::Esc => self.mode = Mode::Edit,
                    _ => {}
                },
            },
            Event::Paste(paste) => match &mut self.mode {
                Mode::Edit => {
                    self.text.insert_str(paste);
                    self.message.clear();
                }
                Mode::Find(query) => query.extend(paste.chars().filter(|ch| !ch.is_control())),
                Mode::ConfirmDiscard => {}
            },
            // Each draw measures the terminal again, including after resize.
            _ => {}
        }
        false
    }

    fn edit_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Char('s'), KeyModifiers::CONTROL) => self.save(),
            (KeyCode::Char('q'), KeyModifiers::CONTROL) => {
                if !self.dirty() {
                    return true;
                }
                self.mode = Mode::ConfirmDiscard;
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
                    self.message.clear();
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
        let status_rows = if matches!(self.mode, Mode::Edit)
            && self.message.starts_with("Save failed.")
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
        let title_line = Line::from(format!("{} [{}]", self.base.title(), self.base.id())).bold();
        frame.render_widget(title_line, title);
        frame.render_widget(&self.text, body);

        let status_line = match &self.mode {
            Mode::Edit => {
                let state = if self.dirty() { "Modified" } else { "Clean" };
                if self.message.is_empty() {
                    Line::from(state)
                } else {
                    Line::from(format!("{state}  |  {}", self.message))
                }
            }
            Mode::Find(query) => Line::from(vec![
                Span::raw("Find: "),
                Span::raw(query),
                Span::styled(" ", Style::default().add_modifier(Modifier::REVERSED)),
            ]),
            Mode::ConfirmDiscard => Line::from("Unsaved changes. d Discard and quit   Esc Cancel"),
        };
        frame.render_widget(
            Paragraph::new(status_line).wrap(Wrap { trim: false }),
            status,
        );
        let keys = match self.mode {
            Mode::Find(_) => "Enter Find   Esc Cancel",
            _ => "Ctrl+S Save   Ctrl+F Find   F3 Next   Ctrl+Q Quit",
        };
        frame.render_widget(Line::from(keys), help);
    }
}
