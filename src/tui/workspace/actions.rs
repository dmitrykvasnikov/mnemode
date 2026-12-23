use super::*;
use crate::tui::{
    keymap::{Action, Resolution},
    note::EditorCommand,
};
use mnemode::{
    Error,
    settings::{self, Profile},
};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

impl Workspace {
    pub(super) fn available(&self, command: Command) -> bool {
        if matches!(&self.active().content, Content::Note(note) if note.modal())
            && !matches!(
                command,
                Command::Tour
                    | Command::Settings
                    | Command::KeyHelp
                    | Command::ReloadSettings
                    | Command::ResetUserSettings
                    | Command::ResetLibrarySettings
                    | Command::Quit
            )
        {
            return false;
        }
        if matches!(&self.active().content, Content::Note(note) if note.reviewing())
            && matches!(
                command,
                Command::Save
                    | Command::Editor(_)
                    | Command::VimPrompt
                    | Command::Outline
                    | Command::FoldDepth
                    | Command::ToggleTask
            )
        {
            return false;
        }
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

    pub(super) fn dispatch(&mut self, command: Command) -> bool {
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
            Recent | Saved | Bookmarks | Tags | Missing | Broken | Trash => {
                if self.flush() {
                    let result = views::library_view(self.library(), command);
                    self.show_view(result);
                }
            }
            Tasks => self.open_tasks(),
            ToggleTask => self.toggle_note_task(),
            NewNote => self.prompt(command, "Note title"),
            Capture(command) => self.capture_command(command),
            Search => self.search_dialog(String::new(), None),
            Knowledge(command) => self.knowledge_command(command),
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
            Outline => {
                self.inspector_tab = 0;
                self.inspector = Some(View::new("", Vec::new()));
                self.update_inspector();
                self.focus_mode = false;
                self.focus = Focus::Inspector;
            }
            FoldDepth => self.prompt(command, "Heading depth (1–6)"),
            Tabs if self.overrides.tabs.is_some() => {
                self.message = "Tabs set by --tabs for this run".into()
            }
            Tabs => match self.library().set_terminal_tabs(!self.tabs) {
                Ok(()) => {
                    self.tabs = !self.tabs;
                    self.settings.tabs.value = self.tabs;
                    self.settings.tabs.origin = settings::Origin::Library;
                }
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
            Tour => {
                self.overlay = Some(Overlay::Help(views::keyboard_tour(self.library.is_some())))
            }
            Health => match views::health(self.library()) {
                Ok(view) => self.overlay = Some(Overlay::Help(view)),
                Err(error) => self.message = format!("Health check failed. {error}"),
            },
            Color => {
                self.color = !self.color;
                self.color_override = Some(self.color);
                self.message = if self.color {
                    "Editor color on"
                } else {
                    "Editor color off"
                }
                .into();
            }
            Settings | KeyHelp => self.preferences_view(command == KeyHelp),
            ReloadSettings => self.reload_settings(),
            ResetUserSettings | ResetLibrarySettings => {
                self.overlay = Some(Overlay::ResetSettings {
                    local: command == ResetLibrarySettings,
                });
            }
            ExternalEdit => self.request_external_edit(),
            VimPrompt => self.prompt(command, ":"),
            Editor(command) => {
                let jump = matches!(
                    command,
                    EditorCommand::ParentSection
                        | EditorCommand::PreviousSection
                        | EditorCommand::NextSection
                );
                let origin = jump.then(|| self.location());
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
                    if let Some(origin) = origin
                        && let Position::Text(DataCursor(row, column)) = origin.position
                        && let DataCursor(new_row, new_column) = note.cursor()
                        && (row, column) != (new_row, new_column)
                    {
                        Self::push_history(&mut self.back, origin);
                        self.forward.clear();
                    }
                }
                if self.inspector_tab == 0 {
                    self.update_inspector();
                }
            }
            Save | Quit => {
                let library = self.library.as_ref();
                if let Content::Note(note) = &mut self
                    .buffers
                    .get_mut(&self.active)
                    .expect("active buffer")
                    .content
                {
                    self.focus = Focus::Main;
                    if command == Quit && (note.modal() || note.reviewing()) {
                        return self.note_event(Event::Key(KeyEvent::new(
                            KeyCode::Char('q'),
                            KeyModifiers::CONTROL,
                        )));
                    }
                    self.message.clear();
                    let library = library.expect("note belongs to library");
                    if command == Quit {
                        return note.request_quit(library);
                    }
                    note.save(library, false);
                    return false;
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

    pub(super) fn show_view(&mut self, result: Result<View, Error>) {
        match result {
            Ok(view) => self.open_content(Content::View(view)),
            Err(error) => self.message = format!("Read failed. {error}"),
        }
    }

    fn run_prompt(&mut self, command: Command, input: &str) -> bool {
        if input.trim().is_empty() {
            return false;
        }
        use Command::*;
        match command {
            OpenLibrary | CreateLibrary => self.request_library(command, input),
            NewNote if self.flush() => {
                if let Err(error) = self.create_default_note(input, None) {
                    self.message = format!("New note failed. {error}");
                }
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
            FoldDepth => {
                if let Ok(depth @ 1..=6) = input.trim().parse::<u8>() {
                    self.focus = Focus::Main;
                    self.message.clear();
                    if let Content::Note(note) = &mut self.active_mut().content {
                        note.fold_depth(Some(depth));
                    }
                    if self.inspector_tab == 0 {
                        self.update_inspector();
                    }
                } else {
                    self.message = "Enter a heading depth between 1 and 6".into();
                }
            }
            VimPrompt => match input.trim() {
                "w" => return self.dispatch(Save),
                "q" | "wq" => return self.dispatch(Quit),
                "b" | "buffers" => return self.dispatch(Buffers),
                _ => self.message = "Vim commands available: w, q, wq, b".into(),
            },
            _ => {}
        }
        false
    }

    pub(super) fn follow(&mut self, target: Target) -> bool {
        match target {
            Target::Command(command) => return self.dispatch(command),
            Target::Note(id) => match self.library().read_note(&id) {
                Ok(note) => self.open_note(note),
                Err(error) => self.message = format!("Open failed. {error}"),
            },
            Target::Saved(id) => self.open_saved_search(&id),
            Target::Tag(tag) => self.run_tag_search(&tag),
            Target::Folder(id) => self.open_folder(&id),
            Target::Jump(jump) => self.jump(jump),
            Target::Knowledge(action) => self.knowledge_action(*action),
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
            note.handle(library, event)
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
        match overlay {
            Overlay::Knowledge(dialog) => return self.handle_knowledge(*dialog, event),
            Overlay::Capture(dialog) => {
                self.handle_capture(dialog, event);
                return false;
            }
            _ => {}
        }
        match &mut overlay {
            Overlay::Knowledge(_) | Overlay::Capture(_) => unreachable!(),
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
                    return self.run_prompt(*command, input);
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
            Overlay::Help(view) => {
                if let Event::Key(key) = event {
                    view.move_selection(key.code);
                }
            }
            Overlay::ResetSettings { local } => {
                if matches!(event, Event::Key(key) if key.code == KeyCode::Enter) {
                    self.reset_settings(*local);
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
        if matches!(&event, Event::Key(key) if key.code == KeyCode::F(1) && key.modifiers.is_empty())
        {
            self.prefix = None;
            self.picker(Picker::Palette);
            return false;
        }
        if matches!(&self.active().content, Content::Note(note) if note.modal()) {
            return self.note_event(event);
        }
        let reviewing = matches!(&self.active().content, Content::Note(note) if note.reviewing());
        if reviewing
            && matches!(&event, Event::Key(key) if matches!((key.code, key.modifiers),
            (KeyCode::Char('d' | 'n' | 'q'), KeyModifiers::CONTROL)
                | (KeyCode::Char('r'), KeyModifiers::NONE)
                | (KeyCode::Tab, _)))
        {
            return self.note_event(event);
        }
        let note = self.focus == Focus::Main
            && matches!(&self.active().content, Content::Note(note) if !note.reviewing());
        let vim = note && self.settings.profile.value == Profile::Vim;
        let normal = vim && self.vim_mode != VimMode::Insert;
        if let Event::Key(key) = &event {
            use Command::*;
            let prefix = self.prefix.take();
            match (key.code, key.modifiers) {
                (KeyCode::Char('q'), KeyModifiers::CONTROL) => return self.dispatch(Quit),
                (KeyCode::Esc, _) if vim => {
                    self.vim_mode = VimMode::Normal;
                    return self.note_event(event);
                }
                _ => {}
            }
            match self.keys.resolve(*key, prefix, note, normal) {
                Resolution::Command(action) => return self.key_action(action),
                Resolution::Prefix => {
                    self.prefix = Some(Stroke::of(*key));
                    return false;
                }
                Resolution::None if prefix.is_some() => return false,
                Resolution::None => {}
            }
            if !note
                && matches!(
                    (key.code, key.modifiers),
                    (KeyCode::Char('s'), KeyModifiers::CONTROL)
                )
            {
                return self.dispatch(Save);
            }
        }
        if self.focus != Focus::Main || matches!(self.active().content, Content::View(_)) {
            if let Event::Key(key) = event {
                return match (self.settings.profile.value, key.code, key.modifiers) {
                    (Profile::Emacs, KeyCode::Char('n'), KeyModifiers::CONTROL)
                    | (Profile::Vim, KeyCode::Char('j'), KeyModifiers::NONE) => {
                        self.list_key(KeyCode::Down)
                    }
                    (Profile::Emacs, KeyCode::Char('p'), KeyModifiers::CONTROL)
                    | (Profile::Vim, KeyCode::Char('k'), KeyModifiers::NONE) => {
                        self.list_key(KeyCode::Up)
                    }
                    (_, code, KeyModifiers::NONE) => self.list_key(code),
                    _ => false,
                };
            }
            return false;
        }
        match &mut self.active_mut().content {
            Content::Note(_) => {
                if normal
                    && !matches!(event, Event::Key(key) if matches!(key.code,
                    KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down |
                    KeyCode::Home | KeyCode::End | KeyCode::PageUp | KeyCode::PageDown))
                {
                    return false;
                }
                return self.note_event(event);
            }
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

    fn key_action(&mut self, action: Action) -> bool {
        match action {
            Action::Command(command) => self.dispatch(command),
            Action::Key(code) => {
                let selection = if self.vim_mode == VimMode::Visual
                    && matches!(
                        code,
                        KeyCode::Home
                            | KeyCode::End
                            | KeyCode::Up
                            | KeyCode::Down
                            | KeyCode::Left
                            | KeyCode::Right
                    ) {
                    KeyModifiers::SHIFT
                } else {
                    KeyModifiers::NONE
                };
                self.note_event(Event::Key(KeyEvent::new(code, selection)))
            }
            Action::Insert | Action::Append | Action::Select => {
                self.note_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
                if matches!(action, Action::Append) {
                    self.note_event(Event::Key(KeyEvent::new(
                        KeyCode::Right,
                        KeyModifiers::NONE,
                    )));
                }
                self.vim_mode = match action {
                    Action::Select if self.vim_mode == VimMode::Visual => VimMode::Normal,
                    Action::Select => VimMode::Visual,
                    _ => VimMode::Insert,
                };
                false
            }
            Action::VimPrompt => {
                self.vim_mode = VimMode::Normal;
                self.dispatch(Command::VimPrompt)
            }
        }
    }

    fn list_key(&mut self, key: KeyCode) -> bool {
        if self.focus == Focus::Main && self.task_key(key) {
            return false;
        }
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

pub(super) fn edit_input(input: &mut String, event: &Event) -> bool {
    match event {
        Event::Key(KeyEvent {
            code: KeyCode::Char('u'),
            modifiers: KeyModifiers::CONTROL,
            ..
        }) => !std::mem::take(input).is_empty(),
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
