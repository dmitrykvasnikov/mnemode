mod buffer;
mod input;
mod layout;
mod markup;
mod outline;
#[cfg(test)]
mod tests;

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

use mnemode::{
    DraftSession, Error, Library, Note, NoteEdit,
    markdown::{Markdown, Position, SourceMap, Span},
};
use ratatui::{Frame, layout::Rect, style::Style, text::Line};
use ratatui_textarea::{DataCursor, TextArea};

use buffer::{Buffer, Cursor, boundary};
use layout::{Display, Layout};
use markup::{Decoration, Labels};

pub(super) use input::{Clipboard, EditorCommand};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Styled,
    Raw,
    Read,
}

impl View {
    fn title(self) -> &'static str {
        match self {
            Self::Styled => "Styled edit",
            Self::Raw => "Raw edit",
            Self::Read => "Read only",
        }
    }
}

enum Mode {
    Edit,
    Find {
        replace: bool,
        origin: Cursor,
        top: usize,
        previous: String,
    },
    Replace(String),
    EditLabel {
        link: usize,
        text: String,
    },
    ConfirmDiscard,
}

const IDLE: Duration = Duration::from_secs(2);
const CHECK_INTERVAL: Duration = Duration::from_millis(400);

struct Review {
    disk: Buffer,
    disk_top: Cell<usize>,
    show_disk: bool,
    can_resume: bool,
}

pub(super) struct NoteEditor {
    pub(super) base: Note,
    text: Buffer,
    view: View,
    top: Cell<usize>,
    width: Cell<usize>,
    height: Cell<usize>,
    goal_column: Option<usize>,
    layout: RefCell<Option<Layout>>,
    projection: outline::Projection,
    outline_dirty: Cell<bool>,
    parsed: Markdown,
    labels: Labels,
    decoration: Decoration,
    mode: Mode,
    query: String,
    matches: Vec<Span>,
    match_index: Option<usize>,
    footnote_origin: Option<usize>,
    message: String,
    drafts: Option<DraftSession>,
    warning: Option<String>,
    review: Option<Review>,
    exact_save: bool,
    save_at: Option<Instant>,
    next_check: Instant,
}

pub(super) fn textarea(body: &str) -> TextArea<'static> {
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
        let review = recovered.as_ref().map(|_| Review {
            disk: Buffer::new(base.body().to_owned()),
            disk_top: Cell::new(0),
            show_disk: false,
            can_resume: drafts
                .as_ref()
                .is_some_and(|session| session.matches_base(&base)),
        });
        let exact_save = recovered.is_some();
        let source = recovered.unwrap_or_else(|| base.body().to_owned());
        let parsed = Markdown::parse(&source);
        let source_len = source.len();
        let labels = Labels::default();
        Self {
            base,
            text: Buffer::new(source),
            view: View::Styled,
            top: Cell::new(0),
            width: Cell::new(80),
            height: Cell::new(20),
            goal_column: None,
            layout: RefCell::new(None),
            projection: outline::Projection {
                range: 0..source_len,
                hidden: Vec::new(),
            },
            outline_dirty: Cell::new(true),
            parsed,
            labels,
            decoration: Decoration::default(),
            mode: Mode::Edit,
            query: String::new(),
            matches: Vec::new(),
            match_index: None,
            footnote_origin: None,
            message: String::new(),
            drafts,
            warning,
            review,
            exact_save,
            save_at: None,
            next_check: Instant::now() + CHECK_INTERVAL,
        }
    }

    pub(super) fn transfer_selection(&self) -> Option<Span> {
        self.text
            .cursor
            .selection()
            .filter(|span| self.projection.allows(span))
            .map(|span| {
                let base = self.base.body_range().start;
                base + span.start..base + span.end
            })
    }

    pub(super) fn section_byte(&self) -> Option<usize> {
        let parsed = self.base.markdown();
        let at = self.base.body_range().start + self.text.cursor.at;
        let index = parsed.section_at(at, self.base.source().len())?;
        Some(parsed.nodes[parsed.headings[index].node].span.start)
    }

    pub(super) fn task_at_cursor(&self) -> Option<(usize, mnemode::TaskEdit)> {
        use mnemode::{
            TaskEdit,
            markdown::{NodeKind, TaskKind},
        };
        if self.view == View::Read || self.reviewing() || self.dirty() {
            return None;
        }
        let source = self.base.source();
        let at = self.base.body_range().start + self.text.cursor.at;
        let map = SourceMap::new(source);
        let line = map.position(at)?.line;
        let on_line = |byte| {
            map.position(byte)
                .is_some_and(|position| position.line == line)
        };
        let parsed = self.base.markdown();
        if let Some(task) = parsed.tasks.iter().find(|task| {
            on_line(task.marker.start)
                || matches!(task.kind, TaskKind::Section { heading }
                if on_line(parsed.headings[heading].marker.start))
        }) {
            let action = if task.completed {
                TaskEdit::Reopen
            } else {
                TaskEdit::Complete
            };
            return Some((task.marker.start, action));
        }
        parsed.nodes.iter().find_map(|node| match node.kind {
            NodeKind::Checkbox(completed) if on_line(node.span.start) => {
                let action = if completed {
                    TaskEdit::Uncheck
                } else {
                    TaskEdit::Check
                };
                Some((node.span.end - 2, action))
            }
            _ => None,
        })
    }

    pub(super) fn cursor(&self) -> DataCursor {
        let position = SourceMap::new(&self.text.source)
            .position(self.text.cursor.at)
            .expect("editor cursor is a source boundary");
        DataCursor(position.line, position.column)
    }

    pub(super) fn restore_cursor(&mut self, DataCursor(row, column): DataCursor) {
        let source = &self.text.source;
        let map = SourceMap::new(source);
        let at = map
            .offset(Position { line: row, column })
            .unwrap_or_else(|| {
                map.offset(Position {
                    line: row,
                    column: 0,
                })
                .map_or(source.len(), |start| {
                    let line = source[start..].split(['\n', '\r']).next().unwrap_or("");
                    start + line.len()
                })
            });
        self.reveal(at);
    }

    pub(super) fn visible_body(&self) -> &str {
        match &self.review {
            Some(review) if review.show_disk => &review.disk.source,
            _ => &self.text.source,
        }
    }

    pub(super) fn render(&self, frame: &mut Frame, area: Rect, focused: bool, color: bool) {
        if area.is_empty() {
            return;
        }
        let width = usize::from(area.width);
        self.width.set(width);
        self.height.set(usize::from(area.height));
        let focused = focused && !self.modal();
        if let Some(review) = &self.review {
            let (buffer, top) = if review.show_disk {
                (&review.disk, &review.disk_top)
            } else {
                (&self.text, &self.top)
            };
            let layout = Layout::new(&buffer.source, &Decoration::default(), width);
            let mut first_row = top.get();
            layout.render(
                frame,
                area,
                &mut first_row,
                Display {
                    cursor: buffer.cursor,
                    matches: &[],
                    focused,
                    color,
                },
            );
            top.set(first_row);
            return;
        }
        let mut layout = self.layout.borrow_mut();
        if layout.as_ref().is_none_or(|layout| layout.width != width) {
            *layout = Some(Layout::projected(
                &self.text.source,
                &self.decoration,
                width,
                &self.projection,
            ));
        }
        let mut top = self.top.get();
        layout.as_ref().expect("display layout").render(
            frame,
            area,
            &mut top,
            Display {
                cursor: self.text.cursor,
                matches: &self.matches,
                focused,
                color,
            },
        );
        self.top.set(top);
    }

    pub(super) fn dirty(&self) -> bool {
        self.base.body() != self.text.source
    }

    pub(super) fn accept_external(&mut self, library: &Library, body: String) -> bool {
        let cursor = self.cursor();
        if body != self.text.source {
            self.text.edit(body, 0);
            self.text.structure = Default::default();
            self.changed(library);
            self.restore_cursor(cursor);
        }
        self.commit_body(library, false)
    }

    pub(super) fn refresh_labels(&mut self, library: &Library) {
        self.labels.refresh(library, &self.parsed, true);
        self.decorate();
    }

    fn decorate(&mut self) {
        self.decoration = Decoration::new(&self.text.source, &self.parsed, &self.labels, self.view);
        self.project();
    }

    fn reparse(&mut self) {
        self.exact_save = false;
        self.parsed = Markdown::parse(&self.text.source);
        self.decorate();
        self.footnote_origin = None;
    }

    fn changed(&mut self, library: &Library) {
        self.message.clear();
        self.parsed = Markdown::parse(&self.text.source);
        self.labels.refresh(library, &self.parsed, false);
        self.decorate();
        self.footnote_origin = None;
        self.goal_column = None;
        let dirty = self.dirty();
        self.exact_save &= dirty;
        self.save_at = dirty.then(|| Instant::now() + IDLE);
        if let Some(session) = &mut self.drafts {
            let result = if dirty {
                session.checkpoint(&self.base, &self.text.source)
            } else {
                session.clear()
            };
            self.warning = result.err().map(|error| error.to_string());
        }
    }

    pub(super) fn tick(&mut self, library: &Library) {
        let now = Instant::now();
        if self.review.is_some()
            || matches!(self.mode, Mode::ConfirmDiscard | Mode::EditLabel { .. })
        {
            self.next_check = now + CHECK_INTERVAL;
            return;
        }
        if self.save_at.is_some_and(|deadline| deadline <= now) {
            self.save(library, true);
        } else if now >= self.next_check {
            if let Some(result) = library.poll_note(&self.base).transpose() {
                self.apply_refresh(library, result);
            }
        } else {
            return;
        }
        // A slow read or save must not make another poll immediately due.
        self.next_check = Instant::now() + CHECK_INTERVAL;
    }

    pub(super) fn refresh(&mut self, library: &Library) {
        self.apply_refresh(library, library.read_note(self.base.id()));
    }

    fn apply_refresh(&mut self, library: &Library, result: Result<Note, Error>) {
        match result {
            Ok(note) if self.base.digest() != note.digest() => {
                if self.dirty() {
                    self.review = Some(Review {
                        disk: Buffer::new(note.body().to_owned()),
                        disk_top: Cell::new(0),
                        show_disk: false,
                        can_resume: false,
                    });
                    self.mode = Mode::Edit;
                    self.save_at = None;
                    self.outline_dirty.set(true);
                    self.message.clear();
                } else {
                    if note.body() != self.text.source {
                        let cursor = self.cursor();
                        self.text = Buffer::new(note.body().to_owned());
                        self.reparse();
                        self.restore_cursor(cursor);
                        self.mode = Mode::Edit;
                    }
                    self.base = note;
                    self.refresh_labels(library);
                    self.message = "Reloaded disk changes".into();
                }
            }
            Err(error) => self.message = format!("Read failed. {error}"),
            Ok(note) => self.base = note,
        }
    }

    fn clear_draft(&mut self) -> bool {
        if let Some(session) = &mut self.drafts {
            self.warning = session.clear().err().map(|error| error.to_string());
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

    pub(super) fn request_quit(&mut self, library: &Library) -> bool {
        if self.save(library, false) {
            return true;
        }
        if self.review.is_none() {
            self.mode = Mode::ConfirmDiscard;
        }
        false
    }

    pub(super) fn save(&mut self, library: &Library, idle: bool) -> bool {
        if !self.dirty() {
            self.save_at = None;
            self.message = "No changes to save".into();
            return true;
        }
        self.commit_body(library, idle)
    }

    fn commit_body(&mut self, library: &Library, idle: bool) -> bool {
        self.save_at = None;
        let body = &self.text.source;
        let saved = if self.exact_save {
            library.edit_body_exact(&self.base, body, idle)
        } else if idle {
            library.autosave(&self.base, body)
        } else {
            library.edit_note(
                &self.base,
                NoteEdit {
                    body: Some(body),
                    title: None,
                },
            )
        };
        match saved {
            Ok(note) => {
                if body != note.body() {
                    self.sync_saved_labels(note.body());
                }
                self.base = note;
                self.exact_save = false;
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

    fn sync_saved_labels(&mut self, after: &str) {
        // The shared save operation refreshes automatic fallback ranges in place.
        // Fold its result into the current history state and relocate byte cursors.
        let new = Markdown::parse(after);
        let before = &self.text.source;
        let edits: Vec<_> = self
            .parsed
            .native_links
            .iter()
            .zip(&new.native_links)
            .filter_map(|(old, new)| {
                Some((
                    old.label.as_ref()?.span.clone(),
                    new.label.as_ref()?.span.clone(),
                ))
            })
            .filter(|(old, new)| before[old.clone()] != after[new.clone()])
            .collect();
        let relocate = |at: usize| {
            let mut shift = 0;
            for (old, new) in &edits {
                if at < old.start {
                    break;
                }
                if at < old.end {
                    return boundary(after, new.start + (at - old.start).min(new.len()));
                }
                shift = new.end as isize - old.end as isize;
            }
            boundary(after, at.saturating_add_signed(shift))
        };
        self.text.cursor.at = relocate(self.text.cursor.at);
        self.text.cursor.anchor = self.text.cursor.anchor.map(relocate);
        if let Mode::Find { origin, .. } = &mut self.mode {
            origin.at = relocate(origin.at);
            origin.anchor = origin.anchor.map(relocate);
        }
        self.footnote_origin = self.footnote_origin.map(relocate);
        self.text.structure.relocate(relocate);
        self.text.source = after.to_owned();
        self.parsed = new;
        self.decorate();
    }

    pub(super) fn deadline(&self) -> Instant {
        if self.review.is_some()
            || matches!(self.mode, Mode::ConfirmDiscard | Mode::EditLabel { .. })
        {
            return self.next_check;
        }
        self.save_at
            .map_or(self.next_check, |at| at.min(self.next_check))
    }

    pub(super) fn read_only(&self) -> bool {
        self.view == View::Read
    }

    pub(super) fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub(super) fn modal(&self) -> bool {
        !matches!(self.mode, Mode::Edit)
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
                } else {
                    let state = if self.dirty() { "Modified" } else { "Clean" };
                    format!("{}  |  {state}", self.view.title())
                };
                if self.review.is_none() && self.text.structure.narrowed() {
                    status.push_str("  |  Narrowed");
                }
                if !self.message.is_empty() {
                    status.push_str(&format!("  |  {}", self.message));
                }
                if let Some(warning) = &self.warning {
                    status.push_str(&format!("  |  Unprotected draft. {warning}"));
                }
                Line::from(status)
            }
            Mode::Find { .. } => {
                let tally = self.match_index.map_or_else(
                    || {
                        if self.query.is_empty() {
                            String::new()
                        } else {
                            "  |  No match".into()
                        }
                    },
                    |index| format!("  |  {}/{}", index + 1, self.matches.len()),
                );
                Line::from(format!("Find: {}{tally}", self.query))
            }
            Mode::Replace(text) => Line::from(format!("Replace with: {text}  |  {}", self.message)),
            Mode::EditLabel { text, .. } => Line::from(format!("Fixed link label: {text}")),
            Mode::ConfirmDiscard => Line::from(format!(
                "Unsaved changes. d Discard and quit   Esc Cancel  {}",
                self.message
            )),
        }
    }

    pub(super) fn help(&self, width: u16) -> &'static str {
        let keys = match self.mode {
            Mode::Find { replace: false, .. } => {
                "Enter Find   F3 Next   Shift+F3 Previous   Esc Cancel"
            }
            Mode::Find { replace: true, .. } => {
                "Enter Replacement   F3 Next   Shift+F3 Previous   Esc Cancel"
            }
            Mode::Replace(_) => "Enter Replace one   Ctrl+A Replace all   F3 Next   Esc Finish",
            Mode::EditLabel { .. } => "Enter Apply   Ctrl+U Clear label   Esc Cancel",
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
        };
        if keys.len() <= usize::from(width) {
            return keys;
        }
        match self.mode {
            Mode::ConfirmDiscard => "Esc Return",
            Mode::Edit if self.warning.is_some() => "Tab View  Ctrl+N Copy",
            Mode::Edit if self.review.as_ref().is_some_and(|r| r.can_resume) => {
                "r Resume  Ctrl+Q Keep"
            }
            Mode::Edit => "Tab View  Ctrl+Q Keep",
            _ => "Enter Apply  Esc Cancel",
        }
    }
}
