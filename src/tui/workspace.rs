mod actions;
pub(super) mod capture;
pub(super) mod knowledge;
mod preferences;
mod render;

use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use knowledge::Dialog;
use mnemode::{
    Library, Note,
    external::{EditCopy, Editor},
    index,
    settings::{Overrides, Settings},
};
use ratatui_textarea::{DataCursor, TextArea};

use super::{
    keymap::{Keymap, Stroke},
    note::{Clipboard, NoteEditor, textarea},
    views::{self, COMMANDS, Command, INSPECTOR_TABS, Row, Target, View},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum VimMode {
    #[default]
    Normal,
    Insert,
    Visual,
}

const HOME: usize = 0;
const HISTORY_LIMIT: usize = 200;
const CLOSED_LIMIT: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Main,
    Navigation,
    Inspector,
}

#[derive(Clone, Copy)]
enum Position {
    Text(DataCursor),
    Row(usize),
}

#[derive(Clone, Copy)]
struct Location {
    buffer: usize,
    position: Position,
}

struct ScratchBuffer {
    saved: String,
    text: TextArea<'static>,
}

impl ScratchBuffer {
    fn new(saved: String) -> Self {
        Self {
            text: textarea(&saved),
            saved,
        }
    }

    fn dirty(&self) -> bool {
        self.saved
            .split('\n')
            .ne(self.text.lines().iter().map(String::as_str))
    }
}

enum Content {
    Note(Box<NoteEditor>),
    Scratch(Box<ScratchBuffer>),
    View(View),
}

struct Buffer {
    content: Content,
    pinned: bool,
}

impl Buffer {
    fn title(&self) -> &str {
        match &self.content {
            Content::Note(note) => note.base.title(),
            Content::Scratch(_) => "Scratch",
            Content::View(view) => &view.title,
        }
    }

    fn dirty(&self) -> bool {
        match &self.content {
            Content::Note(note) => note.dirty(),
            Content::Scratch(scratch) => scratch.dirty(),
            Content::View(_) => false,
        }
    }

    fn position(&self) -> Position {
        match &self.content {
            Content::Note(note) => Position::Text(note.cursor()),
            Content::Scratch(scratch) => Position::Text(scratch.text.cursor()),
            Content::View(view) => Position::Row(view.selected),
        }
    }

    fn restore(&mut self, position: Position) {
        match (&mut self.content, position) {
            (Content::Note(note), Position::Text(cursor)) => note.restore_cursor(cursor),
            (Content::Scratch(scratch), Position::Text(cursor)) => {
                views::move_cursor(&mut scratch.text, cursor)
            }
            (Content::View(view), Position::Row(row)) => {
                view.selected = row.min(view.rows.len().saturating_sub(1))
            }
            _ => {}
        }
    }
}

enum Closed {
    Note(String, Position, bool),
    Scratch(Position, bool),
    View(View, bool),
}

#[derive(Clone, Copy)]
enum Picker {
    Palette,
    Buffers { modified: bool },
}

impl Picker {
    fn title(self) -> &'static str {
        match self {
            Self::Palette => "Command palette",
            Self::Buffers { modified: false } => "Open buffers",
            Self::Buffers { modified: true } => "Modified buffers",
        }
    }
}

enum Overlay {
    Picker {
        picker: Picker,
        query: String,
        selected: usize,
    },
    Prompt {
        command: Command,
        input: String,
        label: &'static str,
    },
    Confirm(Pending),
    Knowledge(Box<Dialog>),
    Capture(Box<capture::Dialog>),
    Help(View),
    ResetSettings {
        local: bool,
    },
}

enum Pending {
    Close,
    Switch(Library),
}

pub(super) struct Workspace {
    library: Option<Library>,
    overrides: Overrides,
    settings: Settings,
    keys: Keymap,
    prefix: Option<Stroke>,
    vim_mode: VimMode,
    external_edit: Option<(Editor, EditCopy)>,
    buffers: BTreeMap<usize, Buffer>,
    next_id: usize,
    active: usize,
    recent: Vec<usize>,
    back: VecDeque<Location>,
    forward: VecDeque<Location>,
    closed: VecDeque<Closed>,
    transfers: Vec<String>,
    navigation: Option<View>,
    inspector: Option<View>,
    inspector_tab: usize,
    tabs: bool,
    focus_mode: bool,
    focus: Focus,
    color: bool,
    color_override: Option<bool>,
    clipboard: Clipboard,
    attachment_openers: Vec<std::process::Child>,
    overlay: Option<Overlay>,
    message: String,
}

impl Workspace {
    pub fn new(library: Option<Library>, overrides: Overrides) -> Self {
        let home = Buffer {
            content: Content::View(views::home(library.is_some())),
            pinned: false,
        };
        let settings = Settings::load(library.as_ref(), overrides);
        let mut workspace = Self {
            library: library
                .map(|library| library.with_revision_limit(settings.revision_limit.value)),
            overrides,
            keys: Keymap::build(&settings),
            tabs: settings.tabs.value,
            color: settings.color.value,
            color_override: None,
            settings,
            prefix: None,
            vim_mode: VimMode::Normal,
            external_edit: None,
            buffers: BTreeMap::from([(HOME, home)]),
            next_id: 1,
            active: HOME,
            recent: vec![HOME],
            back: VecDeque::new(),
            forward: VecDeque::new(),
            closed: VecDeque::new(),
            transfers: vec![],
            navigation: None,
            inspector: None,
            inspector_tab: 0,
            focus_mode: false,
            focus: Focus::Main,
            clipboard: Clipboard::default(),
            attachment_openers: Vec::new(),
            overlay: None,
            message: String::new(),
        };
        workspace.report_invalid_settings();
        workspace
    }

    fn library(&self) -> &Library {
        self.library.as_ref().expect("library command")
    }

    fn active(&self) -> &Buffer {
        &self.buffers[&self.active]
    }

    fn active_mut(&mut self) -> &mut Buffer {
        self.buffers.get_mut(&self.active).expect("active buffer")
    }

    pub fn deadline(&self) -> Instant {
        if let Content::Note(note) = &self.active().content {
            return note.deadline();
        }
        Instant::now() + Duration::from_millis(400)
    }

    pub fn tick(&mut self) {
        self.attachment_openers
            .retain_mut(|child| match child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    if !status.success() {
                        self.message = format!(
                            "System opener failed ({status}). Check the desktop file association."
                        );
                    }
                    false
                }
                Err(error) => {
                    self.message = format!("Could not check the system opener. {error}");
                    false
                }
            });
        if let (Some(library), Content::Note(note)) = (
            &self.library,
            &mut self
                .buffers
                .get_mut(&self.active)
                .expect("active buffer")
                .content,
        ) {
            note.tick(library);
        }
        if self.inspector.is_some()
            && self.inspector_tab == 0
            && matches!(&self.active().content, Content::Note(note) if note.outline_changed())
        {
            self.update_inspector();
        }
    }

    fn location(&self) -> Location {
        Location {
            buffer: self.active,
            position: self.active().position(),
        }
    }

    fn remember(&mut self) {
        let location = self.location();
        Self::push_history(&mut self.back, location);
        self.forward.clear();
    }

    fn push_history(history: &mut VecDeque<Location>, location: Location) {
        if history.len() == HISTORY_LIMIT {
            history.pop_front();
        }
        history.push_back(location);
    }

    fn insert(&mut self, content: Content) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.buffers.insert(
            id,
            Buffer {
                content,
                pinned: false,
            },
        );
        id
    }

    fn activate(&mut self, id: usize) {
        self.activate_with_query(id, None);
    }

    fn activate_with_query(&mut self, id: usize, query: Option<&str>) {
        self.active = id;
        let returning = self.recent.contains(&id);
        self.recent.retain(|entry| *entry != id);
        self.recent.insert(0, id);
        self.focus = Focus::Main;
        self.vim_mode = VimMode::Normal;
        self.message.clear();
        let library = self.library.as_ref().expect("activating a library buffer");
        match &mut self.buffers.get_mut(&id).expect("open buffer").content {
            Content::Note(note) => {
                if !note.reviewing() {
                    note.refresh(library);
                }
                note.refresh_labels(library);
                // Private history is optional for opening and editing a note.
                let _ = library.open_switch_note(note.base.id(), query);
            }
            Content::Scratch(scratch) if !scratch.dirty() => match library.read_scratch() {
                Ok(body) if body != scratch.saved => {
                    let cursor = scratch.text.cursor();
                    **scratch = ScratchBuffer::new(body);
                    views::move_cursor(&mut scratch.text, cursor);
                    self.message = "Reloaded Scratch changes".into();
                }
                Err(error) => self.message = format!("Scratch read failed. {error}"),
                _ => {}
            },
            _ => {}
        }
        if returning {
            self.refresh_returned_view();
        }
        self.update_inspector();
    }

    fn flush(&mut self) -> bool {
        if !self.active().dirty() {
            return true;
        }
        let library = self
            .library
            .as_ref()
            .expect("dirty buffer belongs to a library");
        match &mut self
            .buffers
            .get_mut(&self.active)
            .expect("active buffer")
            .content
        {
            Content::Note(note) => !note.reviewing() && note.save(library, false),
            Content::Scratch(_) => self.save_scratch(),
            Content::View(_) => true,
        }
    }

    fn go(&mut self, id: usize) {
        if id == self.active {
            self.focus = Focus::Main;
        } else if self.flush() {
            self.remember();
            self.activate(id);
        }
    }

    fn history(&mut self, back: bool) {
        let destination = (if back { &self.back } else { &self.forward })
            .back()
            .copied();
        let Some(destination) = destination else {
            self.message = if back {
                "No earlier location"
            } else {
                "No later location"
            }
            .into();
            return;
        };
        if destination.buffer != self.active && !self.flush() {
            return;
        }
        let location = self.location();
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        from.pop_back();
        Self::push_history(to, location);
        if destination.buffer != self.active {
            self.activate(destination.buffer);
        }
        self.active_mut().restore(destination.position);
        self.focus = Focus::Main;
    }

    fn note_id(&self, target: &str) -> Option<usize> {
        self.buffers.iter().find_map(|(&id, buffer)| {
            matches!(&buffer.content, Content::Note(note) if note.base.id() == target).then_some(id)
        })
    }

    fn open_note(&mut self, note: Note) {
        if let Some(id) = self.note_id(note.id()) {
            self.go(id);
        } else if self.flush() {
            self.open_content(Content::Note(Box::new(NoteEditor::new(note))));
        }
    }

    fn open_content(&mut self, content: Content) {
        let id = self.insert(content);
        self.remember();
        self.activate(id);
    }

    fn open_scratch(&mut self) {
        let existing = self
            .buffers
            .iter()
            .find_map(|(&id, buffer)| matches!(buffer.content, Content::Scratch(_)).then_some(id));
        if let Some(id) = existing {
            self.go(id);
        } else if self.flush() {
            match self.library().read_scratch() {
                Ok(body) => self.open_content(Content::Scratch(Box::new(ScratchBuffer::new(body)))),
                Err(error) => self.message = format!("Scratch read failed. {error}"),
            }
        }
    }

    fn save_scratch(&mut self) -> bool {
        let Content::Scratch(scratch) = &self.active().content else {
            unreachable!()
        };
        if !scratch.dirty() {
            return true;
        }
        let body = scratch.text.lines().join("\n");
        match self.library().save_scratch(&scratch.saved, &body) {
            Ok(()) => {
                if let Content::Scratch(scratch) = &mut self.active_mut().content {
                    scratch.saved = body;
                }
                self.message = "Scratch saved".into();
                true
            }
            Err(error) => {
                self.message = format!("Scratch save failed. {error}");
                false
            }
        }
    }

    fn recover_scratch(&mut self, title: &str) {
        let Content::Scratch(scratch) = &self.active().content else {
            unreachable!()
        };
        let body = scratch.text.lines().join("\n");
        match self.library().create_note(title, None, &body) {
            Ok(note) => match self.library().read_scratch() {
                Ok(disk) => {
                    if let Content::Scratch(scratch) = &mut self.active_mut().content {
                        **scratch = ScratchBuffer::new(disk);
                    }
                    self.open_note(note);
                    self.message = "Recovered Scratch as a note".into();
                }
                Err(error) => {
                    self.message = format!(
                        "Recovered as note {}. Scratch read failed. {error}",
                        note.id()
                    )
                }
            },
            Err(error) => self.message = format!("Scratch recovery failed. {error}"),
        }
    }

    fn switch_to(&mut self, library: Library) {
        let refresh = index::refresh_if_present(library.path());
        *self = Self::new(Some(library), self.overrides);
        match refresh {
            Err(error) => self.message = format!("Index refresh failed. {error}"),
            Ok(()) if self.message.is_empty() => self.message = "Switched library".into(),
            Ok(()) => {}
        }
    }

    fn request_library(&mut self, command: Command, path: &str) {
        if command == Command::CreateLibrary && !self.flush() {
            return;
        }
        let library = match command {
            Command::CreateLibrary => Library::create(path),
            _ => Library::open(path),
        };
        match library {
            Ok(library)
                if self
                    .library
                    .as_ref()
                    .is_some_and(|active| active.same_local_library(&library)) =>
            {
                self.message = "This library is already open".into();
            }
            Ok(library) if self.flush() => self.switch_to(library),
            Ok(library) if matches!(self.active().content, Content::Note(_)) => {
                self.overlay = Some(Overlay::Confirm(Pending::Switch(library)));
            }
            Ok(_) => {}
            Err(error) => self.message = format!("Open failed. {error}"),
        }
    }

    fn remove(&mut self, id: usize) {
        let buffer = self.buffers.remove(&id).expect("closing an open buffer");
        let position = buffer.position();
        let closed = match buffer.content {
            Content::Note(note) => Closed::Note(note.base.id().into(), position, buffer.pinned),
            Content::Scratch(_) => Closed::Scratch(position, buffer.pinned),
            Content::View(view) => Closed::View(view, buffer.pinned),
        };
        self.recent.retain(|entry| *entry != id);
        self.back.retain(|entry| entry.buffer != id);
        self.forward.retain(|entry| entry.buffer != id);
        if self.closed.len() == CLOSED_LIMIT {
            self.closed.pop_front();
        }
        self.closed.push_back(closed);
    }

    fn close(&mut self) {
        self.remove(self.active);
        self.activate(self.recent[0]);
        self.message = "Closed buffer".into();
    }

    fn reopen(&mut self) {
        if !self.flush() {
            return;
        }
        let Some(closed) = self.closed.pop_back() else {
            self.message = "No closed buffer".into();
            return;
        };
        let mut position = None;
        let (content, pinned) = match &closed {
            Closed::Note(id, cursor, pinned) => {
                if let Some(open) = self.note_id(id) {
                    self.go(open);
                    return;
                }
                match self.library().read_note(id) {
                    Ok(note) => {
                        position = Some(*cursor);
                        (Content::Note(Box::new(NoteEditor::new(note))), *pinned)
                    }
                    Err(error) => {
                        self.closed.push_back(closed);
                        self.message = format!("Reopen failed. {error}");
                        return;
                    }
                }
            }
            Closed::Scratch(cursor, pinned) => {
                if self
                    .buffers
                    .values()
                    .any(|buffer| matches!(buffer.content, Content::Scratch(_)))
                {
                    self.open_scratch();
                    return;
                }
                match self.library().read_scratch() {
                    Ok(body) => {
                        position = Some(*cursor);
                        (
                            Content::Scratch(Box::new(ScratchBuffer::new(body))),
                            *pinned,
                        )
                    }
                    Err(error) => {
                        self.closed.push_back(closed);
                        self.message = format!("Reopen failed. {error}");
                        return;
                    }
                }
            }
            Closed::View(_, pinned) => {
                let pinned = *pinned;
                let Closed::View(view, _) = closed else {
                    unreachable!()
                };
                (Content::View(view), pinned)
            }
        };
        self.open_content(content);
        self.refresh_returned_view();
        if let Some(position) = position {
            self.active_mut().restore(position);
        }
        self.active_mut().pinned = pinned;
    }

    fn update_inspector(&mut self) {
        if self.inspector.is_none() {
            return;
        }
        let title = INSPECTOR_TABS[self.inspector_tab];
        let view = match &self.active().content {
            Content::Note(note) => views::inspector(self.library(), self.inspector_tab, note)
                .unwrap_or_else(|error| {
                    View::new(
                        title,
                        vec![Row::new(format!("Read failed. {error}"), Target::None)],
                    )
                }),
            _ => View::new(
                title,
                vec![Row::new("Open a note to inspect it", Target::None)],
            ),
        };
        self.inspector = Some(view);
    }

    fn picker(&mut self, picker: Picker) {
        self.overlay = Some(Overlay::Picker {
            picker,
            query: String::new(),
            selected: 0,
        });
    }

    fn picker_view(&self, picker: Picker, query: &str, selected: usize) -> View {
        let mut rows = match picker {
            Picker::Palette => COMMANDS
                .iter()
                .chain(knowledge::COMMANDS)
                .filter(|(cmd, _)| self.available(*cmd))
                .map(|(cmd, label)| Row::new(*label, Target::Command(*cmd)))
                .collect::<Vec<_>>(),
            Picker::Buffers { modified } => self
                .recent
                .iter()
                .filter(|&&id| !modified || self.buffers[&id].dirty())
                .map(|&id| {
                    let buffer = &self.buffers[&id];
                    let label = match &buffer.content {
                        Content::Note(note) => {
                            format!("{} [{}]", note.base.title(), note.base.id())
                        }
                        _ => buffer.title().to_owned(),
                    };
                    let pin = if buffer.pinned { "  Pinned" } else { "" };
                    let dirty = if buffer.dirty() { "  Modified" } else { "" };
                    Row::new(format!("{label}{pin}{dirty}"), Target::Buffer(id))
                })
                .collect(),
        };
        // Rank complete labels and substrings ahead of looser subsequences,
        // keeping MRU order among buffer matches of the same kind.
        rows.retain(|row| row.matches(query));
        rows.sort_by_key(|row| row.rank(query));
        let mut view = View::new(picker.title(), rows);
        view.selected = selected.min(view.rows.len().saturating_sub(1));
        view
    }
}
