use super::*;
use mnemode::{Error, index};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

impl Workspace {
    pub(super) fn available(&self, command: Command) -> bool {
        if command == Command::RecoverScratch && !self.active().dirty() {
            return false;
        }
        command.available(
            self.library.is_some(),
            matches!(self.active().content, Content::Note(_)),
            matches!(self.active().content, Content::Scratch(_)),
        )
    }

    fn prompt(&mut self, command: Command, label: &'static str) {
        self.overlay = Some(Overlay::Prompt {
            command,
            input: String::new(),
            label,
        });
    }

    fn dispatch(&mut self, command: Command) -> bool {
        if !self.available(command) {
            return false;
        }
        use Command::*;
        match command {
            Home => self.go(HOME),
            Inbox => match self.library().inbox() {
                Ok(note) => self.open_note(note),
                Err(error) => self.message = format!("Open failed. {error}"),
            },
            Recent | Saved | Bookmarks | Tags | Missing | Broken | Trash | Tasks => {
                if self.flush() {
                    let result = views::library_view(self.library(), command);
                    self.show_view(result);
                }
            }
            NewNote => self.prompt(command, "Note title"),
            Search => self.prompt(command, "Search library"),
            Scratch => self.open_scratch(),
            ClearScratch => {
                if let Content::Scratch(scratch) = &mut self.active_mut().content {
                    scratch.text.select_all();
                    scratch.text.cut();
                }
                self.save_scratch();
            }
            ConvertScratch => self.prompt(command, "Convert Scratch to note"),
            RecoverScratch => self.prompt(command, "Recovered Scratch note title"),
            Back => self.history(true),
            Forward => self.history(false),
            Buffers | Modified => self.picker(Picker::Buffers {
                modified: command == Modified,
            }),
            Previous | Next => {
                let id = if command == Previous {
                    self.buffers
                        .range(..self.active)
                        .next_back()
                        .or(self.buffers.last_key_value())
                } else {
                    self.buffers
                        .range((self.active + 1)..)
                        .next()
                        .or(self.buffers.first_key_value())
                }
                .map(|(&id, _)| id);
                if let Some(id) = id {
                    self.go(id);
                }
            }
            LastUsed => {
                if let Some(&id) = self.recent.get(1) {
                    self.go(id);
                }
            }
            Pin => {
                let buffer = self.active_mut();
                buffer.pinned = !buffer.pinned;
                self.message = if buffer.pinned {
                    "Pinned buffer"
                } else {
                    "Unpinned buffer"
                }
                .into();
            }
            Close if self.active == HOME => self.message = "Home is always available".into(),
            Close => {
                if self.flush() {
                    self.close();
                } else if matches!(self.active().content, Content::Note(_)) {
                    self.overlay = Some(Overlay::Confirm(Pending::Close));
                }
            }
            CloseOthers => {
                // Leaving a buffer flushes it. Any blocked buffer is still active.
                let ids = self
                    .buffers
                    .iter()
                    .filter_map(|(&id, buffer)| {
                        (id != HOME && id != self.active && !buffer.pinned).then_some(id)
                    })
                    .collect::<Vec<_>>();
                for id in ids {
                    self.remove(id);
                }
                self.message = "Closed other unpinned buffers".into();
            }
            Reopen => self.reopen(),
            Sidebar => {
                if self.navigation.take().is_some() {
                    if self.focus == Focus::Navigation {
                        self.focus = Focus::Main;
                    }
                } else {
                    match views::sidebar(self.library()) {
                        Ok(view) => {
                            self.navigation = Some(view);
                            self.focus_mode = false;
                        }
                        Err(error) => self.message = format!("Navigation read failed. {error}"),
                    }
                }
            }
            Inspector => {
                if self.inspector.take().is_some() {
                    if self.focus == Focus::Inspector {
                        self.focus = Focus::Main;
                    }
                } else {
                    self.inspector = Some(View::new("", Vec::new()));
                    self.update_inspector();
                    self.focus_mode = false;
                }
            }
            Tabs => match self.library().set_terminal_tabs(!self.tabs) {
                Ok(()) => self.tabs = !self.tabs,
                Err(error) => self.message = format!("Tab setting failed. {error}"),
            },
            FocusMode => {
                self.focus_mode = !self.focus_mode;
                self.focus = Focus::Main;
                self.message = if self.focus_mode {
                    "Focus mode on"
                } else {
                    "Focus mode off"
                }
                .into();
            }
            CycleFocus => {
                self.focus = match self.focus {
                    Focus::Main if !self.focus_mode && self.navigation.is_some() => {
                        // Refresh the tree when returning to it after edits.
                        match views::sidebar(self.library()) {
                            Ok(mut view) => {
                                let previous = self.navigation.as_ref().expect("navigation open");
                                view.selected =
                                    previous.selected.min(view.rows.len().saturating_sub(1));
                                self.navigation = Some(view);
                            }
                            Err(error) => self.message = format!("Navigation read failed. {error}"),
                        }
                        Focus::Navigation
                    }
                    Focus::Main | Focus::Navigation
                        if !self.focus_mode && self.inspector.is_some() =>
                    {
                        self.update_inspector();
                        Focus::Inspector
                    }
                    _ => Focus::Main,
                };
            }
            OpenLibrary => self.prompt(command, "Open library"),
            CreateLibrary => self.prompt(command, "Create library"),
            Color => {
                self.color = !self.color;
                self.message = if self.color {
                    "Editor color on"
                } else {
                    "Editor color off"
                }
                .into();
            }
            Editor(command) => {
                let library = self.library.as_ref().expect("note belongs to library");
                if let Content::Note(note) = &mut self
                    .buffers
                    .get_mut(&self.active)
                    .expect("active buffer")
                    .content
                {
                    self.focus = Focus::Main;
                    self.message.clear();
                    note.command(library, &mut self.clipboard, command);
                }
            }
            Save | Quit => {
                let key = match command {
                    Save => KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
                    _ => KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL),
                };
                if matches!(self.active().content, Content::Note(_)) {
                    self.focus = Focus::Main;
                    return self.note_event(Event::Key(key));
                }
                if command == Quit {
                    return self.flush();
                }
                if command == Save {
                    self.save_scratch();
                }
            }
        }
        false
    }

    fn show_view(&mut self, result: Result<View, Error>) {
        match result {
            Ok(view) => self.open_content(Content::View(view)),
            Err(error) => self.message = format!("Read failed. {error}"),
        }
    }

    fn run_prompt(&mut self, command: Command, input: &str) {
        if input.trim().is_empty() {
            return;
        }
        use Command::*;
        match command {
            OpenLibrary | CreateLibrary => self.request_library(command, input),
            NewNote if self.flush() => match self.library().create_note(input, None, "") {
                Ok(note) => self.open_note(note),
                Err(error) => self.message = format!("New note failed. {error}"),
            },
            Search if self.flush() => {
                let result = self
                    .library()
                    .search(input, Default::default())
                    .map(|result| views::search(input, result));
                self.show_view(result);
            }
            ConvertScratch if self.flush() => {
                let Content::Scratch(scratch) = &self.active().content else {
                    unreachable!()
                };
                match self.library().convert_scratch(&scratch.saved, input) {
                    Ok(note) => {
                        if let Content::Scratch(scratch) = &mut self.active_mut().content {
                            **scratch = ScratchBuffer::new(String::new());
                        }
                        self.open_note(note);
                        self.message = "Converted Scratch".into();
                    }
                    Err(error) => self.message = format!("Convert failed. {error}"),
                }
            }
            RecoverScratch => self.recover_scratch(input),
            _ => {}
        }
    }

    fn follow(&mut self, target: Target) -> bool {
        match target {
            Target::Command(command) => return self.dispatch(command),
            Target::Note(id) => match self.library().read_note(&id) {
                Ok(note) => self.open_note(note),
                Err(error) => self.message = format!("Open failed. {error}"),
            },
            Target::Saved(id) if self.flush() => {
                let result = self
                    .library()
                    .run_search(&id, Default::default())
                    .map(|result| views::search("Saved search", result));
                self.show_view(result);
            }
            Target::Tag(tag) if self.flush() => {
                let result = index::filter(
                    self.library().path(),
                    index::MetadataFilter {
                        tags: &[&tag],
                        ..Default::default()
                    },
                )
                .map(|result| {
                    View::new(
                        format!("Tag · {tag}"),
                        result
                            .notes
                            .into_iter()
                            .map(|note| {
                                Row::new(
                                    format!("{} [{}]", note.data.title, note.data.id),
                                    Target::Note(note.data.id),
                                )
                            })
                            .collect(),
                    )
                });
                self.show_view(result);
            }
            Target::Cursor(cursor) => {
                if matches!(&self.active().content, Content::Note(note) if !note.reviewing()) {
                    self.remember();
                    self.active_mut().restore(Position::Text(cursor));
                    self.focus = Focus::Main;
                }
            }
            Target::Buffer(id) => self.go(id),
            _ => {}
        }
        false
    }

    fn note_event(&mut self, event: Event) -> bool {
        let library = self.library.as_ref().expect("note belongs to library");
        if let Content::Note(note) = &mut self
            .buffers
            .get_mut(&self.active)
            .expect("active buffer")
            .content
        {
            self.message.clear();
            note.handle(library, &mut self.clipboard, event)
        } else {
            false
        }
    }

    fn handle_overlay(&mut self, mut overlay: Overlay, event: Event) -> bool {
        if let Event::Key(key) = &event
            && key.code == KeyCode::Esc
        {
            return false;
        }
        match &mut overlay {
            Overlay::Picker {
                picker,
                query,
                selected,
            } => {
                if let Event::Key(KeyEvent { code, .. }) = &event {
                    let mut view = self.picker_view(*picker, query, *selected);
                    match code {
                        KeyCode::Enter => {
                            if let Some(target) = view.target() {
                                return self.follow(target);
                            }
                        }
                        KeyCode::Up
                        | KeyCode::Down
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                        | KeyCode::Home
                        | KeyCode::End => {
                            view.move_selection(*code);
                            *selected = view.selected;
                        }
                        _ => {
                            if edit_input(query, &event) {
                                *selected = 0;
                            }
                        }
                    }
                } else if edit_input(query, &event) {
                    *selected = 0;
                }
            }
            Overlay::Prompt { command, input, .. } => {
                if matches!(
                    event,
                    Event::Key(KeyEvent {
                        code: KeyCode::Enter,
                        ..
                    })
                ) {
                    self.run_prompt(*command, input);
                    return false;
                }
                edit_input(input, &event);
            }
            Overlay::Confirm(_) => {
                if matches!(
                    event,
                    Event::Key(KeyEvent {
                        code: KeyCode::Char('k'),
                        modifiers: KeyModifiers::NONE,
                        ..
                    })
                ) && let Content::Note(note) = &mut self.active_mut().content
                    && note.keep_draft()
                {
                    if let Overlay::Confirm(pending) = overlay {
                        match pending {
                            Pending::Close => self.close(),
                            Pending::Switch(library) => match library.inbox() {
                                Ok(_) => self.switch_to(library),
                                Err(error) => self.message = format!("Open failed. {error}"),
                            },
                        }
                    }
                    return false;
                }
            }
        }
        self.overlay = Some(overlay);
        false
    }

    pub fn handle(&mut self, event: Event) -> bool {
        if matches!(
            event,
            Event::Key(KeyEvent {
                kind: KeyEventKind::Release,
                ..
            })
        ) {
            return false;
        }
        if let Some(overlay) = self.overlay.take() {
            return self.handle_overlay(overlay, event);
        }
        if matches!(&self.active().content, Content::Note(note) if note.modal()) {
            return self.note_event(event);
        }
        if let Event::Key(key) = &event {
            use Command::*;
            let command = match (key.code, key.modifiers) {
                (KeyCode::F(1), KeyModifiers::NONE) => {
                    self.picker(Picker::Palette);
                    return false;
                }
                (KeyCode::F(2), KeyModifiers::NONE) => Some(Buffers),
                (KeyCode::F(4), KeyModifiers::NONE) => Some(Back),
                (KeyCode::F(5), KeyModifiers::NONE) => Some(Forward),
                (KeyCode::F(6), KeyModifiers::NONE) => Some(CycleFocus),
                (KeyCode::Char('l'), KeyModifiers::CONTROL) => Some(OpenLibrary),
                (KeyCode::Char('q'), KeyModifiers::CONTROL) => Some(Quit),
                (KeyCode::Char('s'), KeyModifiers::CONTROL) => Some(Save),
                _ => None,
            };
            if let Some(command) = command {
                return self.dispatch(command);
            }
        }
        if self.focus != Focus::Main || matches!(self.active().content, Content::View(_)) {
            if let Event::Key(KeyEvent {
                code,
                modifiers: KeyModifiers::NONE,
                ..
            }) = event
            {
                return self.list_key(code);
            }
            return false;
        }
        match &mut self.active_mut().content {
            Content::Note(_) => return self.note_event(event),
            Content::Scratch(scratch) => {
                let changed = match event {
                    Event::Key(key) => scratch.text.input(key),
                    Event::Paste(text) => scratch.text.insert_str(text),
                    _ => false,
                };
                if changed {
                    self.save_scratch();
                }
            }
            Content::View(_) => unreachable!(),
        }
        false
    }

    fn list_key(&mut self, key: KeyCode) -> bool {
        if self.focus == Focus::Inspector && matches!(key, KeyCode::Left | KeyCode::Right) {
            let count = INSPECTOR_TABS.len();
            self.inspector_tab =
                (self.inspector_tab + if key == KeyCode::Left { count - 1 } else { 1 }) % count;
            self.update_inspector();
            return false;
        }
        let view = match self.focus {
            Focus::Navigation => self.navigation.as_mut(),
            Focus::Inspector => self.inspector.as_mut(),
            Focus::Main => match &mut self.active_mut().content {
                Content::View(view) => Some(view),
                _ => None,
            },
        };
        if let Some(view) = view {
            if key == KeyCode::Enter {
                if let Some(target) = view.target() {
                    return self.follow(target);
                }
            } else {
                view.move_selection(key);
            }
        }
        false
    }
}

fn edit_input(input: &mut String, event: &Event) -> bool {
    match event {
        Event::Key(KeyEvent {
            code: KeyCode::Backspace,
            ..
        }) => input.pop().is_some(),
        Event::Key(KeyEvent {
            code: KeyCode::Char(ch),
            modifiers: KeyModifiers::NONE | KeyModifiers::SHIFT,
            ..
        }) => {
            input.push(*ch);
            true
        }
        Event::Paste(paste) => {
            input.extend(paste.chars().filter(|ch| !ch.is_control()));
            true
        }
        _ => false,
    }
}
