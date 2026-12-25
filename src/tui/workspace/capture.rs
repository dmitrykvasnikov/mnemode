use super::{
    Content, DataCursor, Overlay, Position, Row, Target, View, Workspace, actions::edit_input,
};
use mnemode::{
    CaptureDestination, CapturePreview, CaptureRequest, Captured, Error, MergeChoices,
    TemplateChoice, TitleCollision, markdown::SourceMap,
};
use ratatui::{
    Frame,
    crossterm::event::{Event, KeyCode, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Clear, Paragraph, Wrap},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum Command {
    Quick,
    Note,
    Task,
    Append,
    Template,
    Blank,
    Browse,
    Save,
    Default,
    Destination,
    QuickTarget,
}

#[derive(Clone)]
pub(in crate::tui) struct Dialog {
    command: Command,
    fields: Vec<(&'static str, String)>,
    selected: usize,
    clipboard: Option<String>,
    clipboard_needed: bool,
    source: Option<String>,
    preview: Option<CapturePreview>,
    pub(super) collision: Option<Box<TitleCollision>>,
    scroll: u16,
}

const BODY: &str = "Markdown";
const TITLE: &str = "Title (optional)";
const FOLDER: &str = "Folder (optional)";
const TEMPLATE: &str = "Template ID, title or path";
const NOTE: &str = "Note ID, title or path";

impl Dialog {
    fn new(command: Command) -> Self {
        use Command::*;
        let fields: &[_] = match command {
            Quick | Task => &[BODY],
            Note => &[BODY, TITLE, FOLDER],
            Append => &[BODY, NOTE],
            Template => &[TEMPLATE, TITLE, FOLDER, BODY],
            Blank | Save => &[TITLE, FOLDER],
            Default => &["Folder", "Template (empty clears)"],
            Destination => &[TEMPLATE, "Destination (empty clears)"],
            QuickTarget => &["Note (empty resets to Inbox)"],
            Browse => unreachable!("catalog is a view"),
        };
        Self {
            command,
            fields: fields.iter().map(|&label| (label, String::new())).collect(),
            selected: 0,
            clipboard: None,
            clipboard_needed: false,
            source: None,
            preview: None,
            collision: None,
            scroll: 0,
        }
    }

    pub(super) fn request(&self) -> CaptureRequest<'_> {
        use Command::*;
        let value = |key| {
            self.fields
                .iter()
                .find(|(label, _)| *label == key)
                .map(|(_, value)| value.as_str())
                .unwrap_or_default()
        };
        let destination = match self.command {
            Quick => CaptureDestination::Quick,
            Task => CaptureDestination::Task,
            Append => CaptureDestination::Append(value(NOTE)),
            Note | Template | Blank => CaptureDestination::NewNote {
                title: nonempty(value(TITLE)),
                folder: nonempty(value(FOLDER)),
                template: match self.command {
                    Blank => TemplateChoice::Blank,
                    Template => TemplateChoice::Use(value(TEMPLATE)),
                    _ => TemplateChoice::Default,
                },
            },
            _ => unreachable!("command does not capture"),
        };
        CaptureRequest {
            destination,
            text: value(BODY),
            clipboard: self.clipboard.as_deref(),
        }
    }

    pub(super) fn help(&self) -> &'static str {
        if let Some(collision) = &self.collision {
            if collision.can_merge {
                "r Different title   m Review merge   Esc Cancel"
            } else {
                "r Different title   Esc Cancel"
            }
        } else if self.preview.is_some() {
            "Enter Save   Backspace Edit   ↑/↓ Scroll   Esc Cancel"
        } else if self.clipboard_needed {
            "Ctrl+B Read template clipboard   Enter Preview   Esc Cancel"
        } else {
            "Tab Next   Ctrl+V Clipboard   Ctrl+J New line   Esc Cancel"
        }
    }

    fn edit_field(&mut self, event: &Event) -> bool {
        let field = &mut self.fields[self.selected];
        if !edit_capture_field(field, event) {
            return false;
        }
        if matches!(field.0, TEMPLATE | FOLDER) {
            self.clipboard = None;
            self.clipboard_needed = false;
        }
        true
    }

    pub(super) fn render(&self, frame: &mut Frame, area: Rect, message: &str) -> Line<'static> {
        frame.render_widget(Clear, area);
        if let Some(collision) = &self.collision {
            let [heading, info, _] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(3),
                Constraint::Fill(1),
            ])
            .areas(area);
            frame.render_widget(Line::from("Title already exists").bold(), heading);
            frame.render_widget(
                Paragraph::new(format!(
                    "Existing note · {} · {} [{}]",
                    collision.folder_path, collision.title, collision.id
                ))
                .wrap(Wrap { trim: false }),
                info,
            );
            return Line::from(message.to_owned());
        }
        if let Some(preview) = &self.preview {
            let [heading, description, markdown] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(2),
                Constraint::Fill(1),
            ])
            .areas(area);
            frame.render_widget(Line::from("Capture preview").bold(), heading);
            let action = if preview.target.is_some() {
                "Append to"
            } else {
                "Create"
            };
            frame.render_widget(
                Paragraph::new(format!("{action} {} / {}", preview.folder, preview.title))
                    .wrap(Wrap { trim: false }),
                description,
            );
            frame.render_widget(
                Paragraph::new(preview.body.as_str())
                    .wrap(Wrap { trim: false })
                    .scroll((self.scroll, 0)),
                markdown,
            );
            return Line::from(message.to_owned());
        }

        let title = match self.command {
            Command::Quick => "Quick capture",
            Command::Note => "Capture as note",
            Command::Task => "Capture as task",
            Command::Append => "Append to note",
            Command::Template => "Use a template",
            Command::Blank => "New blank note",
            Command::Save => "Save as template",
            Command::Default => "Folder default template",
            Command::Destination => "Template destination",
            Command::QuickTarget => "Quick capture destination",
            Command::Browse => unreachable!("catalog is a view"),
        };
        let mut lines = vec![Line::from(title).bold()];
        for (index, (label, value)) in self.fields.iter().enumerate() {
            let active = index == self.selected;
            let shown = if *label == BODY {
                let excerpt = value.lines().rev().take(5).collect::<Vec<_>>();
                excerpt.into_iter().rev().collect::<Vec<_>>().join("\n")
            } else {
                value.to_owned()
            };
            lines.push(
                Line::from(format!("{} {label}", if active { ">" } else { " " })).style(
                    if active {
                        Style::new().bold()
                    } else {
                        Style::default()
                    },
                ),
            );
            lines.extend(
                shown
                    .split('\n')
                    .map(|line| Line::from(format!("  {line}"))),
            );
        }
        let height = usize::from(area.height);
        let scroll = lines.len().saturating_sub(height) as u16;
        frame.render_widget(
            Paragraph::new(lines)
                .scroll((scroll, 0))
                .wrap(Wrap { trim: false }),
            area,
        );
        if message.is_empty() {
            Line::from(
                if matches!(
                    self.command,
                    Command::Save | Command::Default | Command::Destination | Command::QuickTarget
                ) {
                    "Enter Save"
                } else {
                    "Enter Preview"
                },
            )
        } else {
            Line::from(message.to_owned())
        }
    }
}

fn nonempty(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}

impl Workspace {
    pub(super) fn capture_command(&mut self, command: Command) {
        if command == Command::Browse {
            if self.flush() {
                let view = self.library().templates().map(|templates| {
                    let rows = templates
                        .into_iter()
                        .map(|template| {
                            Row::new(
                                format!("{}/{} [{}]", template.folder, template.title, template.id),
                                Target::Note(template.id),
                            )
                        })
                        .collect::<Vec<_>>();
                    View::new(
                        "Templates",
                        if rows.is_empty() {
                            vec![Row::text("No templates in this library")]
                        } else {
                            rows
                        },
                    )
                });
                self.show_view(view);
            }
            return;
        }
        let mut dialog = Dialog::new(command);
        if command == Command::Save
            && let Content::Note(note) = &self.active().content
        {
            dialog.source = Some(note.base.id().into());
            dialog.fields[0].1 = note.base.title().into();
        }
        if command == Command::Append
            && let Content::Note(note) = &self.active().content
        {
            dialog.fields[1].1 = note.base.id().into();
        }
        self.message.clear();
        self.overlay = Some(Overlay::Capture(Box::new(dialog)));
    }

    pub(in crate::tui::workspace) fn create_default_note(
        &mut self,
        title: &str,
        folder: Option<&str>,
    ) -> Result<(), Error> {
        let destination = CaptureDestination::NewNote {
            title: Some(title),
            folder,
            template: TemplateChoice::Default,
        };
        let request = CaptureRequest {
            destination,
            text: "",
            clipboard: None,
        };
        match self.library().capture_to(request, None) {
            Ok(captured) => self.show_capture(captured),
            Err(error @ (Error::ClipboardRequired | Error::TitleCollision(_))) => {
                let mut dialog = Dialog::new(Command::Note);
                dialog.fields[1].1 = title.into();
                dialog.fields[2].1 = folder.unwrap_or_default().into();
                match error {
                    Error::TitleCollision(collision) => dialog.collision = Some(collision),
                    _ => {
                        dialog.clipboard_needed = true;
                        self.message = error.to_string();
                    }
                }
                self.overlay = Some(Overlay::Capture(Box::new(dialog)));
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn show_capture(&mut self, captured: Captured) {
        let current = self.note_id(captured.note.id()) == Some(self.active);
        let id = captured.note.id().to_owned();
        let location = captured
            .cursor
            .and_then(|at| SourceMap::new(captured.note.body()).position(at));
        if !self.active().dirty() {
            self.open_note(captured.note);
            if current {
                self.activate(self.active);
            }
            if let Some(location) = location {
                self.active_mut()
                    .restore(Position::Text(DataCursor(location.line, location.column)));
            }
        }
        self.message = format!("Captured in {id}");
    }

    pub(super) fn handle_capture(&mut self, mut dialog: Box<Dialog>, event: Event) {
        let result = self.capture_event(&mut dialog, event);
        match result {
            Ok(true) => return,
            Ok(false) => {}
            Err(Error::TitleCollision(collision)) => {
                dialog.preview = None;
                dialog.collision = Some(collision);
                self.message.clear();
            }
            Err(error) => self.message = format!("Capture failed. {error}"),
        }
        self.overlay = Some(Overlay::Capture(dialog));
    }

    fn capture_event(&mut self, dialog: &mut Dialog, event: Event) -> Result<bool, Error> {
        let key = match &event {
            Event::Key(key) => Some(*key),
            _ => None,
        };
        if let Some(collision) = &dialog.collision {
            match key.map(|key| (key.code, key.modifiers)) {
                Some((KeyCode::Char('r'), KeyModifiers::NONE)) => {
                    dialog.collision = None;
                    dialog.selected = dialog
                        .fields
                        .iter()
                        .position(|(label, _)| *label == TITLE)
                        .expect("capture with a note title");
                    dialog.fields[dialog.selected].1.clear();
                    self.message.clear();
                }
                Some((KeyCode::Char('m'), KeyModifiers::NONE)) if collision.can_merge => {
                    self.review_capture_merge(
                        std::rc::Rc::new(dialog.clone()),
                        MergeChoices::default(),
                    )?;
                    return Ok(true);
                }
                _ => {}
            }
            return Ok(false);
        }
        if let Some(preview) = &dialog.preview {
            match key.map(|key| key.code) {
                Some(KeyCode::Enter) => {
                    if let Some(target) = &preview.target
                        && let Some(buffer) = self.note_id(target)
                        && self.buffers[&buffer].dirty()
                    {
                        return Err(Error::Conflict {
                            detail: "Save the destination buffer before appending.".into(),
                        });
                    }
                    let expected = dialog.preview.take().expect("visible preview").expected;
                    let captured = self
                        .library()
                        .capture_to(dialog.request(), Some(&expected))?;
                    self.show_capture(captured);
                    return Ok(true);
                }
                Some(KeyCode::Up) => dialog.scroll = dialog.scroll.saturating_sub(1),
                Some(KeyCode::Down) => dialog.scroll = dialog.scroll.saturating_add(1),
                Some(KeyCode::Backspace) => {
                    dialog.preview = None;
                    self.message.clear();
                }
                _ => {}
            }
            return Ok(false);
        }
        match key.map(|key| (key.code, key.modifiers)) {
            Some((KeyCode::Enter, KeyModifiers::NONE)) => return self.submit_capture(dialog),
            Some((KeyCode::Tab, _)) => {
                dialog.selected = (dialog.selected + 1) % dialog.fields.len()
            }
            Some((KeyCode::BackTab, _)) => {
                dialog.selected = (dialog.selected + dialog.fields.len() - 1) % dialog.fields.len()
            }
            Some((KeyCode::Char('b'), KeyModifiers::CONTROL)) if dialog.clipboard_needed => {
                let request = CaptureRequest {
                    clipboard: None,
                    ..dialog.request()
                };
                match self.library().preview_capture(request) {
                    Err(Error::ClipboardRequired) => {
                        dialog.clipboard = Some(self.capture_clipboard()?);
                        self.message = "Clipboard ready for preview".into();
                    }
                    result => {
                        result?;
                        self.message.clear();
                    }
                }
                dialog.clipboard_needed = false;
            }
            Some((KeyCode::Char('v'), KeyModifiers::CONTROL)) => {
                let text = self.capture_clipboard()?;
                dialog.edit_field(&Event::Paste(text));
                self.message.clear();
            }
            _ => {
                if dialog.edit_field(&event) {
                    self.message.clear();
                }
            }
        }
        Ok(false)
    }

    fn capture_clipboard(&self) -> Result<String, Error> {
        if let Some(text) = self.clipboard.text().filter(|text| !text.trim().is_empty()) {
            return Ok(text.into());
        }
        crate::clipboard::read().map_err(|detail| Error::Invalid {
            path: None,
            detail: detail.into(),
        })
    }

    fn submit_capture(&mut self, dialog: &mut Dialog) -> Result<bool, Error> {
        use Command::*;
        let value = |index: usize| dialog.fields[index].1.as_str();
        match dialog.command {
            Save => {
                if !self.flush() {
                    return Ok(true);
                }
                let note = self.library().save_as_template(
                    dialog.source.as_deref().expect("template copy source"),
                    nonempty(value(0)),
                    nonempty(value(1)),
                )?;
                self.open_note(note);
                self.message = "Saved template copy".into();
            }
            Default => {
                self.library()
                    .set_default_template(value(0), nonempty(value(1)))?;
                self.message = "Saved folder default".into();
            }
            Destination => {
                self.library()
                    .set_template_destination(value(0), nonempty(value(1)))?;
                self.message = "Saved template destination".into();
            }
            QuickTarget => {
                self.library().set_capture_target(nonempty(value(0)))?;
                self.message = "Saved quick capture destination".into();
            }
            _ => {
                match self.library().preview_capture(dialog.request()) {
                    Ok(preview) => {
                        dialog.preview = Some(preview);
                        dialog.scroll = 0;
                        self.message.clear();
                    }
                    Err(Error::ClipboardRequired) => {
                        dialog.clipboard_needed = true;
                        self.message = Error::ClipboardRequired.to_string();
                    }
                    Err(error) => return Err(error),
                }
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn edit_capture_field(field: &mut (&str, String), event: &Event) -> bool {
    if field.0 == BODY {
        if let Event::Paste(text) = event {
            field.1.extend(
                text.chars()
                    .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t')),
            );
            return true;
        }
        if matches!(event, Event::Key(key) if key.code == KeyCode::Char('j') && key.modifiers == KeyModifiers::CONTROL)
        {
            field.1.push('\n');
            return true;
        }
    }
    edit_input(&mut field.1, event)
}
