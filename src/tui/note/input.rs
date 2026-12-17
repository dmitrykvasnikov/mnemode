use std::{io, mem};

use crossterm::clipboard::CopyToClipboard;
use mnemode::{
    Library,
    markdown::{NativeTarget, SourceEdit, SourceMap, Span, escape_link_text},
};
use ratatui::crossterm::{
    event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    Mode, NoteEditor, View,
    buffer::{Buffer, boundary},
    layout::{Layout, intersects},
    markup::{self, Decoration},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorCommand {
    Styled,
    Raw,
    Read,
    SelectAll,
    Undo,
    Redo,
    Find,
    NextMatch,
    PreviousMatch,
    Replace,
    Copy,
    Cut,
    Paste,
    CopyBlock,
    Footnote,
    EditLabel,
    RefreshLabels,
}

#[derive(Default)]
pub(crate) struct Clipboard {
    text: Option<String>,
}

impl Clipboard {
    fn copy(&mut self, text: String) -> &'static str {
        let sent = std::env::var_os("MNEMODE_OSC52").is_some_and(|value| value == "1")
            && text.len() <= 65_536
            && execute!(io::stdout(), CopyToClipboard::to_clipboard_from(&text)).is_ok();
        self.text = Some(text);
        if sent {
            "Clipboard request sent. Ctrl+V for in-app copy"
        } else {
            "In-app clipboard. Ctrl+V to paste"
        }
    }
}

impl NoteEditor {
    pub(in crate::tui) fn handle(
        &mut self,
        library: &Library,
        clipboard: &mut Clipboard,
        event: Event,
    ) -> bool {
        if matches!(&event, Event::Key(key) if key.kind == KeyEventKind::Release) {
            return false;
        }
        let mode = mem::replace(&mut self.mode, Mode::Edit);
        match mode {
            Mode::ConfirmDiscard => match event {
                Event::Key(key) if key.code == KeyCode::Char('d') && key.modifiers.is_empty() => {
                    return self.clear_draft();
                }
                Event::Key(key) if key.code == KeyCode::Char('k') && self.warning.is_none() => {
                    return self.keep_draft();
                }
                Event::Key(key) if key.code == KeyCode::Esc => {}
                _ => self.mode = mode,
            },
            Mode::Find {
                replace,
                origin,
                top,
                previous,
            } => match event {
                Event::Key(key) if key.code == KeyCode::Esc => {
                    self.query = previous;
                    self.text.cursor = origin;
                    self.top.set(top);
                    self.update_matches();
                    self.message.clear();
                }
                Event::Key(key) if key.code == KeyCode::Enter => {
                    self.message = if self.match_index.is_some() {
                        "Match"
                    } else {
                        "No match"
                    }
                    .into();
                    if replace {
                        self.mode = Mode::Replace(String::new());
                    }
                }
                _ => {
                    if edit_input(&mut self.query, &event) {
                        self.text.cursor = origin;
                        self.update_matches();
                        self.find_next(false, true);
                    } else if let Event::Key(key) = event
                        && key.code == KeyCode::F(3)
                    {
                        self.find_next(key.modifiers.contains(KeyModifiers::SHIFT), false);
                    }
                    self.mode = Mode::Find {
                        replace,
                        origin,
                        top,
                        previous,
                    };
                }
            },
            Mode::Replace(mut text) => {
                match event {
                    Event::Key(key) if key.code == KeyCode::Esc => return false,
                    Event::Key(key) if key.code == KeyCode::Enter => {
                        self.replace_matches(library, &text, false)
                    }
                    Event::Key(key)
                        if key.code == KeyCode::Char('a')
                            && key.modifiers == KeyModifiers::CONTROL =>
                    {
                        self.replace_matches(library, &text, true);
                        return false;
                    }
                    Event::Key(key) if key.code == KeyCode::F(3) => {
                        self.find_next(key.modifiers.contains(KeyModifiers::SHIFT), false);
                    }
                    _ => {
                        edit_input(&mut text, &event);
                    }
                }
                if !self.reviewing() {
                    self.mode = Mode::Replace(text);
                }
            }
            Mode::EditLabel { link, mut text } => match event {
                Event::Key(key) if key.code == KeyCode::Esc => {}
                Event::Key(key) if key.code == KeyCode::Enter => {
                    self.apply_label(library, link, &text)
                }
                _ => {
                    edit_input(&mut text, &event);
                    self.mode = Mode::EditLabel { link, text };
                }
            },
            Mode::Edit if self.review.is_some() => {
                if let Event::Key(key) = event {
                    return self.review_key(library, key);
                }
            }
            Mode::Edit => match event {
                Event::Key(key) => return self.edit_key(library, clipboard, key),
                Event::Paste(text) => {
                    self.insert(library, &text);
                }
                _ => {}
            },
        }
        false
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
                match library.copy_draft(&self.base, &self.text.source) {
                    Ok(copy) => {
                        self.clear_draft();
                        self.review = None;
                        self.text = Buffer::new(self.base.body().to_owned());
                        self.reparse();
                        self.refresh(library);
                        self.message = format!("Copied draft to {}", copy.id());
                    }
                    Err(error) => self.message = format!("Copy failed. {error}"),
                }
            }
            (code, KeyModifiers::NONE) if movement(code) => {
                let buffer = if review.show_disk {
                    &mut review.disk
                } else {
                    &mut self.text
                };
                let layout = Layout::new(&buffer.source, &Decoration::default(), self.width.get());
                let at = destination(
                    buffer,
                    &layout,
                    key,
                    self.height.get(),
                    &mut self.goal_column,
                );
                buffer.cursor.move_to(at, false);
            }
            _ => {}
        }
        false
    }

    fn edit_key(&mut self, library: &Library, clipboard: &mut Clipboard, key: KeyEvent) -> bool {
        use EditorCommand::*;
        use KeyCode::*;
        let command = match (key.code, key.modifiers) {
            (Char('s'), KeyModifiers::CONTROL) => {
                self.save(library, false);
                None
            }
            (Char('q'), KeyModifiers::CONTROL) => {
                if self.save(library, false) {
                    return true;
                }
                if self.review.is_none() {
                    self.mode = Mode::ConfirmDiscard;
                }
                None
            }
            (Char('f'), KeyModifiers::CONTROL) => Some(Find),
            (F(3), KeyModifiers::NONE) => Some(NextMatch),
            (F(3), KeyModifiers::SHIFT) => Some(PreviousMatch),
            (Char('z' | 'u'), KeyModifiers::CONTROL) => Some(Undo),
            (Char('r'), KeyModifiers::CONTROL) => Some(Redo),
            (Char('c'), KeyModifiers::CONTROL) => Some(Copy),
            (Char('x'), KeyModifiers::CONTROL) => Some(Cut),
            (Char('v' | 'y'), KeyModifiers::CONTROL) => Some(Paste),
            (Char('a' | 'b' | 'e' | 'n' | 'p'), modifiers)
                if (modifiers - KeyModifiers::SHIFT) == KeyModifiers::CONTROL =>
            {
                let code = match key.code {
                    Char('a') => Home,
                    Char('b') => Left,
                    Char('e') => End,
                    Char('n') => Down,
                    _ => Up,
                };
                self.move_cursor(KeyEvent::new(code, modifiers & KeyModifiers::SHIFT));
                None
            }
            (Esc, _) => {
                self.text.cursor.anchor = None;
                self.query.clear();
                self.update_matches();
                self.message.clear();
                None
            }
            (code, modifiers)
                if movement(code)
                    && (modifiers - (KeyModifiers::SHIFT | KeyModifiers::CONTROL)).is_empty() =>
            {
                self.move_cursor(key);
                None
            }
            (Backspace | Delete, KeyModifiers::NONE) | (Char('h' | 'd'), KeyModifiers::CONTROL) => {
                if self.view == View::Read {
                    self.message = "Read only. Choose Styled edit or Raw edit".into();
                } else {
                    let at = self.text.cursor.at;
                    let range = self.text.cursor.selection().unwrap_or_else(|| {
                        let forward = matches!(key.code, Delete | Char('d'));
                        let other = self.with_layout(|layout| layout.step(at, forward));
                        at.min(other)..at.max(other)
                    });
                    self.edit(library, &[(range, "")], true, "");
                }
                None
            }
            (Enter, KeyModifiers::NONE) => {
                let source = &self.text.source;
                let at = self.text.cursor.at;
                let newline = source[at..]
                    .find(['\r', '\n'])
                    .map(|next| newline_at(source, at + next))
                    .or_else(|| {
                        source[..at].rfind(['\r', '\n']).map(|pos| {
                            if pos > 0 && source.as_bytes()[pos - 1..=pos] == *b"\r\n" {
                                "\r\n"
                            } else {
                                newline_at(source, pos)
                            }
                        })
                    })
                    .unwrap_or("\n");
                self.insert(library, newline);
                None
            }
            (Tab, KeyModifiers::NONE) => {
                self.insert(library, "\t");
                None
            }
            (Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) if !ch.is_control() => {
                self.insert(library, ch.encode_utf8(&mut [0; 4]));
                None
            }
            _ => None,
        };
        if let Some(command) = command {
            self.command(library, clipboard, command);
        }
        false
    }

    pub(in crate::tui) fn command(
        &mut self,
        library: &Library,
        clipboard: &mut Clipboard,
        command: EditorCommand,
    ) {
        use EditorCommand::*;
        if self.review.is_some() {
            return;
        }
        if matches!(command, Replace | Undo | Redo | Cut | Paste | EditLabel) && !self.writable() {
            return;
        }
        self.message.clear();
        match command {
            Styled | Raw | Read => {
                self.view = match command {
                    Styled => View::Styled,
                    Raw => View::Raw,
                    _ => View::Read,
                };
                self.decorate();
                self.goal_column = None;
            }
            RefreshLabels => self.refresh_labels(library),
            SelectAll => {
                self.text.cursor.anchor = Some(0);
                self.text.cursor.at = self.text.source.len();
            }
            Find | Replace => {
                let previous = mem::take(&mut self.query);
                self.update_matches();
                self.mode = Mode::Find {
                    replace: command == Replace,
                    origin: self.text.cursor,
                    top: self.top.get(),
                    previous,
                };
            }
            NextMatch | PreviousMatch => self.find_next(command == PreviousMatch, false),
            Undo | Redo => {
                if self.text.undo(command == Undo) {
                    self.changed(library);
                } else {
                    self.message = if command == Undo {
                        "Nothing to undo"
                    } else {
                        "Nothing to redo"
                    }
                    .into();
                }
            }
            Copy | Cut => {
                if let Some(range) = self.text.cursor.selection() {
                    let text = self.text.source[range.clone()].to_owned();
                    if command == Copy || self.edit(library, &[(range, "")], true, "Cut") {
                        self.message = clipboard.copy(text).into();
                    }
                } else {
                    self.message = "Select text with Shift+arrows".into();
                }
            }
            Paste => {
                if let Some(text) = &clipboard.text {
                    if self.insert(library, text) {
                        self.message = "Pasted from in-app clipboard".into();
                    }
                } else {
                    self.message =
                        "In-app clipboard empty. Use your terminal's paste shortcut".into();
                }
            }
            CopyBlock => {
                self.message =
                    match markup::code_at(&self.parsed, &self.text.source, self.text.cursor.at) {
                        Some(text) => clipboard.copy(text),
                        None => "Place the cursor in a code block",
                    }
                    .into();
            }
            Footnote => self.footnote(),
            EditLabel => self.edit_label(),
        }
    }

    fn writable(&mut self) -> bool {
        if self.view == View::Read {
            self.message = "Read only. Choose Styled edit or Raw edit".into();
            return false;
        }
        true
    }

    fn with_layout<T>(&self, action: impl FnOnce(&Layout) -> T) -> T {
        let mut layout = self.layout.borrow_mut();
        let width = self.width.get();
        let layout =
            layout.get_or_insert_with(|| Layout::new(&self.text.source, &self.decoration, width));
        action(layout)
    }

    fn move_cursor(&mut self, key: KeyEvent) {
        let extend = key.modifiers.contains(KeyModifiers::SHIFT);
        let width = self.width.get();
        let layout = self
            .layout
            .get_mut()
            .get_or_insert_with(|| Layout::new(&self.text.source, &self.decoration, width));
        let at = if !extend
            && matches!(key.code, KeyCode::Left | KeyCode::Right)
            && let Some(selection) = self.text.cursor.selection()
        {
            if key.code == KeyCode::Left {
                selection.start
            } else {
                selection.end
            }
        } else {
            destination(
                &self.text,
                layout,
                key,
                self.height.get(),
                &mut self.goal_column,
            )
        };
        self.text.cursor.move_to(at, extend);
    }

    fn insert(&mut self, library: &Library, text: &str) -> bool {
        if !self.writable() {
            return false;
        }
        let at = self.text.cursor.at;
        let range = self.text.cursor.selection().unwrap_or(at..at);
        self.edit(library, &[(range, text)], true, "")
    }

    fn edit(
        &mut self,
        library: &Library,
        edits: &[(Span, &str)],
        allow_full_link: bool,
        message: &str,
    ) -> bool {
        let previous = &self.text.source;
        let mut applied = Vec::new();
        for (range, value) in edits {
            match self.safe_replacement(range, value, allow_full_link) {
                Ok(replacement) => applied.push((range.clone(), replacement)),
                Err(error) => {
                    self.message = error.into();
                    return false;
                }
            }
        }
        let patches: Vec<_> = applied
            .iter()
            .map(|(range, text)| SourceEdit {
                span: range.clone(),
                expected: &previous[range.clone()],
                replacement: text,
            })
            .collect();
        let Ok(next) = SourceMap::new(previous).apply(&patches) else {
            self.message = "Edit crosses a source boundary".into();
            return false;
        };
        let Some((first, text)) = applied.first() else {
            return false;
        };
        if self.text.edit(next.into_owned(), first.start + text.len()) {
            self.changed(library);
            self.message = message.into();
            return true;
        }
        false
    }

    fn safe_replacement(
        &self,
        range: &Span,
        replacement: &str,
        allow_full_link: bool,
    ) -> Result<String, &'static str> {
        let source = &self.text.source;
        if boundary(source, range.start) != range.start || boundary(source, range.end) != range.end
        {
            return Err("Match crosses a character boundary");
        }
        for link in &self.decoration.links {
            if range.is_empty() {
                if range.start <= link.range.start || range.start >= link.range.end {
                    continue;
                }
            } else if !intersects(range, &link.range)
                || (allow_full_link
                    && range.start <= link.range.start
                    && link.range.end <= range.end)
            {
                continue;
            }
            return markup::label_edit(source, link, range, replacement);
        }
        Ok(replacement.to_owned())
    }

    pub(super) fn update_matches(&mut self) {
        self.matches = self.decoration.matches(&self.text.source, &self.query);
        self.match_index = self
            .matches
            .iter()
            .position(|span| span.contains(&self.text.cursor.at));
    }

    fn find_next(&mut self, backwards: bool, include: bool) {
        self.match_index = if self.matches.is_empty() {
            None
        } else {
            let at = self.text.cursor.at;
            let index = if backwards {
                self.matches
                    .partition_point(|span| span.start < at)
                    .checked_sub(1)
                    .unwrap_or(self.matches.len() - 1)
            } else {
                self.matches.partition_point(|span| {
                    if include {
                        span.start < at
                    } else {
                        span.start <= at
                    }
                }) % self.matches.len()
            };
            let at = self.matches[index].start;
            let at = self.with_layout(|layout| layout.snap(at));
            self.text.cursor.move_to(at, false);
            self.goal_column = None;
            Some(index)
        };
        self.message = match (self.match_index, self.query.is_empty()) {
            (Some(_), _) => "Match",
            (_, true) => "Ctrl+F to enter a find query",
            _ => "No match",
        }
        .into();
    }

    fn replace_matches(&mut self, library: &Library, text: &str, all: bool) {
        let Some(index) = self.match_index else {
            self.message = "No match to replace".into();
            return;
        };
        let matches = if all {
            &self.matches[..]
        } else {
            &self.matches[index..=index]
        };
        let edits = matches
            .iter()
            .map(|range| (range.clone(), text))
            .collect::<Vec<_>>();
        let count = edits.len();
        if self.edit(library, &edits, false, "Replaced") {
            if !all && !self.matches.is_empty() {
                self.find_next(false, true);
            }
            self.message = format!("Replaced {count}");
        }
    }

    fn edit_label(&mut self) {
        let at = self.text.cursor.at;
        if let Some((link, target)) =
            self.parsed
                .native_links
                .iter()
                .enumerate()
                .find(|(_, link)| {
                    matches!(link.target, NativeTarget::Note { .. }) && link.span.contains(&at)
                })
        {
            self.mode = Mode::EditLabel {
                link,
                text: target.label.as_ref().map_or_else(
                    || self.text.source[target.target_span.clone()].to_owned(),
                    |label| label.text.clone(),
                ),
            };
        } else {
            self.message = "Place the cursor on a native link".into();
        }
    }

    fn apply_label(&mut self, library: &Library, index: usize, text: &str) {
        if text.trim().is_empty() {
            self.message = "A link label needs text".into();
            return;
        }
        let link = &self.parsed.native_links[index];
        let mut body = self.text.source.clone();
        let range = link.target_span.end..link.span.end - 2;
        let replacement = format!("|{}", escape_link_text(text));
        let at = range.start + 1;
        body.replace_range(range, &replacement);
        if self.text.edit(body, at) {
            self.changed(library);
            self.message = "Updated fixed link label".into();
        }
    }

    fn footnote(&mut self) {
        let at = self.text.cursor.at;
        for group in &self.parsed.footnotes {
            let definition = &self.parsed.nodes[group.definition].span;
            let references = group
                .references
                .iter()
                .map(|&index| &self.parsed.nodes[index].span);
            if let Some(reference) = references.clone().find(|range| range.contains(&at)) {
                self.footnote_origin = Some(reference.start);
                self.text.cursor.move_to(definition.start, false);
                self.message = "Footnote definition".into();
                return;
            }
            if definition.contains(&at)
                && let Some(first) = references.clone().next()
            {
                let origin = self.footnote_origin.take().filter(|&origin| {
                    references
                        .clone()
                        .any(|reference| reference.start == origin)
                });
                self.text
                    .cursor
                    .move_to(origin.unwrap_or(first.start), false);
                self.message = "Footnote reference".into();
                return;
            }
        }
        self.message = "No linked footnote at the cursor".into();
    }
}

fn newline_at(source: &str, at: usize) -> &'static str {
    if source[at..].starts_with("\r\n") {
        "\r\n"
    } else if source[at..].starts_with('\r') {
        "\r"
    } else {
        "\n"
    }
}

fn edit_input(text: &mut String, event: &Event) -> bool {
    match event {
        Event::Key(key) if key.code == KeyCode::Backspace => {
            if let Some((at, _)) = text.grapheme_indices(true).next_back() {
                text.truncate(at);
            }
        }
        Event::Key(key)
            if key.code == KeyCode::Char('u') && key.modifiers == KeyModifiers::CONTROL =>
        {
            text.clear()
        }
        Event::Key(key) if matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) => {
            if let KeyCode::Char(ch) = key.code
                && !ch.is_control()
            {
                text.push(ch);
            } else {
                return false;
            }
        }
        Event::Paste(paste) => text.extend(paste.chars().filter(|ch| !ch.is_control())),
        _ => return false,
    }
    true
}

fn movement(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Left
            | KeyCode::Right
    )
}

fn destination(
    buffer: &Buffer,
    layout: &Layout,
    key: KeyEvent,
    height: usize,
    goal: &mut Option<usize>,
) -> usize {
    let source = &buffer.source;
    let at = buffer.cursor.at;
    let page = height.saturating_sub(1).max(1) as isize;
    let delta = match key.code {
        KeyCode::Up => -1,
        KeyCode::Down => 1,
        KeyCode::PageUp => -page,
        KeyCode::PageDown => page,
        _ => 0,
    };
    if delta != 0 {
        return layout.vertical(at, delta, goal);
    }
    *goal = None;
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let next = match key.code {
        KeyCode::Home if control => 0,
        KeyCode::End if control => source.len(),
        KeyCode::Home => at - source[..at].rsplit(['\r', '\n']).next().unwrap_or("").len(),
        KeyCode::End => at + source[at..].split(['\r', '\n']).next().unwrap_or("").len(),
        KeyCode::Left if control => word_boundary(source, at, false),
        KeyCode::Right if control => return layout.snap_forward(word_boundary(source, at, true)),
        KeyCode::Left => layout.step(at, false),
        KeyCode::Right => layout.step(at, true),
        _ => at,
    };
    layout.snap(next)
}

fn word_boundary(source: &str, at: usize, forward: bool) -> usize {
    let words = source.unicode_word_indices();
    if forward {
        words
            .map(|(start, word)| start + word.len())
            .find(|&end| end > at)
            .unwrap_or(source.len())
    } else {
        words
            .map(|(start, _)| start)
            .take_while(|&start| start < at)
            .last()
            .unwrap_or(0)
    }
}
