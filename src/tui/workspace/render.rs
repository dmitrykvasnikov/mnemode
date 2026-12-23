use super::{Content, Focus, Overlay, Pending, VimMode, Workspace};
use crate::tui::views::ViewContext;
use mnemode::settings::Profile;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
};

impl Workspace {
    pub fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        let message_width = Line::from(self.message.as_str()).width();
        let detailed_status = self.message.contains("failed.")
            || message_width > usize::from(area.width)
            || (self.overlay.is_none()
                && matches!(&self.active().content, Content::Note(note)
                    if note.status().width() + message_width > usize::from(area.width)));
        let status_rows = if detailed_status {
            // Leave room for the editor even when the status needs to wrap.
            area.height.saturating_sub(5).clamp(1, 3)
        } else {
            1
        };
        let [title, tabs, body, status, help] = Layout::vertical([
            Constraint::Length(u16::from(area.height >= 5)),
            Constraint::Length(u16::from(self.tabs && !self.focus_mode && area.height >= 8)),
            Constraint::Fill(1),
            Constraint::Length(status_rows),
            Constraint::Length(u16::from(area.height >= 5)),
        ])
        .areas(area);

        let caption = match &self.active().content {
            Content::Note(note) => format!("{} [{}]", note.base.title(), note.base.id()),
            _ => self.active().title().into(),
        };
        let library = self
            .library
            .as_ref()
            .map(|library| library.path().display().to_string())
            .unwrap_or_else(|| "No library selected".into());
        frame.render_widget(Line::from(format!("{caption}  |  {library}")).bold(), title);
        if !tabs.is_empty() {
            let titles = self
                .buffers
                .iter()
                .map(|(&id, buffer)| {
                    let pin = if buffer.pinned { " [Pinned]" } else { "" };
                    let dirty = if buffer.dirty() { " *" } else { "" };
                    let text = format!(" {}{pin}{dirty} ", buffer.title());
                    if id == self.active {
                        Span::styled(text, Style::default().add_modifier(Modifier::REVERSED))
                    } else {
                        Span::raw(text)
                    }
                })
                .collect::<Vec<_>>();
            frame.render_widget(Line::from(titles), tabs);
        }

        // At narrow widths the focused pane uses the whole body. Resize never
        // rewrites the logical focus or removes a buffer.
        let main = if body.width >= 76 && body.height >= 6 && !self.focus_mode {
            let [nav, main, inspector] = Layout::horizontal([
                Constraint::Length(if self.navigation.is_some() { 21 } else { 0 }),
                Constraint::Fill(1),
                Constraint::Length(if self.inspector.is_some() { 23 } else { 0 }),
            ])
            .areas(body);
            self.render_sidebar(frame, nav, Focus::Navigation);
            self.render_sidebar(frame, inspector, Focus::Inspector);
            self.render_main(frame, main);
            main
        } else {
            match self.focus {
                Focus::Main => self.render_main(frame, body),
                focus => self.render_sidebar(frame, body, focus),
            }
            body
        };

        let focus = match self.focus {
            Focus::Main => "Editor",
            Focus::Navigation => "Navigation",
            Focus::Inspector => "Inspector",
        };
        let mut line = match &self.active().content {
            Content::Note(note) => note.status(),
            Content::Scratch(scratch) => Line::from(if scratch.dirty() {
                "Scratch modified"
            } else {
                "Scratch clean"
            }),
            Content::View(view) if matches!(view.context, ViewContext::Tasks(_)) => Line::default(),
            Content::View(_) => Line::from("Read only"),
        };
        if !self.message.is_empty() {
            line.push_span(format!("  |  {}", self.message));
        }
        if self.prefix.is_some() {
            line.push_span("  |  Ctrl+X …");
        }
        if self.overlay.is_none()
            && self.focus == Focus::Main
            && self.settings.profile.value == Profile::Vim
            && matches!(&self.active().content, Content::Note(note) if !note.modal() && !note.reviewing())
        {
            let mode = match self.vim_mode {
                VimMode::Normal => "Normal",
                VimMode::Insert => "Insert",
                VimMode::Visual => "Visual",
            };
            line = Line::from(format!("Vim {mode}  |  {line}"));
        }
        if self.overlay.is_none()
            && (self.focus != Focus::Main || !matches!(self.active().content, Content::Note(_)))
        {
            line = Line::from(format!("Focus: {focus}  |  {line}"));
        }
        if let Some(overlay) = &self.overlay {
            match overlay {
                Overlay::Picker {
                    picker,
                    query,
                    selected,
                } => {
                    let view = self.picker_view(*picker, query, *selected);
                    let [heading, rows] =
                        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(main);
                    frame.render_widget(Clear, main);
                    frame.render_widget(
                        Line::from(format!("{}: {query}", view.title)).bold(),
                        heading,
                    );
                    view.render(frame, rows, true);
                    line = Line::from("Enter Select   Esc Return");
                }
                Overlay::Prompt { label, input, .. } => {
                    line = if *label == ":" {
                        Line::from(format!(":{input}"))
                    } else {
                        Line::from(format!("{label}: {input}"))
                    };
                }
                Overlay::Knowledge(dialog) => {
                    let overlay_area = if body.height >= 6 { body } else { main };
                    line = dialog.render(frame, overlay_area, &self.message);
                }
                Overlay::Capture(dialog) => {
                    line = dialog.render(frame, body, &self.message);
                }
                Overlay::Confirm(pending) => {
                    let action = match pending {
                        Pending::Close => "Close paused.",
                        Pending::Switch(_) => "Switch paused.",
                    };
                    line = Line::from(format!("{action} {line}"));
                }
                Overlay::Help(view) => {
                    let [heading, rows] =
                        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(body);
                    frame.render_widget(Clear, body);
                    frame.render_widget(Line::from(view.title.as_str()).bold(), heading);
                    view.render(frame, rows, true);
                    line = Line::from(
                        "F1 offers Reload settings and Reset settings after closing this view",
                    );
                }
                Overlay::ResetSettings { local } => {
                    let scope = if *local { "library" } else { "user" };
                    line = Line::from(format!("Reset {scope} settings and keep a backup?"));
                }
            }
        }
        frame.render_widget(Paragraph::new(line).wrap(Wrap { trim: false }), status);
        let hints;
        let keys = match &self.overlay {
            Some(Overlay::Picker { .. }) => "Type to filter   Up/Down Select",
            Some(Overlay::Prompt { .. } | Overlay::ResetSettings { .. }) => {
                "Enter Confirm   Esc Return"
            }
            Some(Overlay::Help(_)) => "Up/Down Scroll   Esc Return",
            Some(Overlay::Knowledge(dialog)) => dialog.help(),
            Some(Overlay::Capture(dialog)) => dialog.help(),
            Some(Overlay::Confirm(_)) => "k Keep verified draft   Esc Cancel",
            None => match &self.active().content {
                Content::Note(note) if note.modal() || note.reviewing() => note.help(area.width),
                Content::Note(_) if self.focus == Focus::Main => {
                    let mut text = String::from("F1 Commands");
                    for (action, label) in [
                        ("buffers", "Buffers"),
                        ("focus", "Focus"),
                        ("save", "Save"),
                        ("find", "Find"),
                    ] {
                        if let Some(key) = self.keys.primary(action) {
                            text.push_str(&format!("  {key} {label}"));
                        }
                    }
                    text.push_str("  Ctrl+Q Quit");
                    hints = text;
                    hints.as_str()
                }
                _ if self.focus == Focus::Inspector => {
                    "Left/Right Inspector sections  F1 Commands  F6 Focus  Ctrl+Q Quit"
                }
                Content::Scratch(_) => {
                    "F1 Commands  F2 Buffers  F6 Focus  Ctrl+S Save  Ctrl+Q Quit"
                }
                Content::View(view)
                    if self.focus == Focus::Main
                        && matches!(view.context, ViewContext::Tasks(_)) =>
                {
                    "Enter Source  Space Toggle  c Completed  f Filters  r Refresh"
                }
                _ => "Enter Open  F1 Commands  F2 Buffers  F6 Focus  Ctrl+Q Quit",
            },
        };
        let key_line = if (area.width < 53 || keys.len() > usize::from(area.width))
            && self.overlay.is_none()
            && !matches!(&self.active().content, Content::Note(note) if note.modal() || note.reviewing())
        {
            if area.width < 34 {
                "F1 Commands  Ctrl+Q Quit"
            } else {
                "F1 Commands  F6 Focus  Ctrl+Q Quit"
            }
        } else if self.overlay.is_some() && keys.len() > usize::from(area.width) {
            "Esc Return"
        } else {
            keys
        };
        frame.render_widget(Line::from(key_line), help);
    }

    fn render_main(&self, frame: &mut Frame, area: Rect) {
        match &self.active().content {
            Content::Note(note) => note.render(
                frame,
                area,
                self.focus == Focus::Main && self.overlay.is_none(),
                self.color,
            ),
            Content::Scratch(scratch) => frame.render_widget(&scratch.text, area),
            Content::View(view) => view.render(
                frame,
                area,
                self.focus == Focus::Main && self.overlay.is_none(),
            ),
        }
    }

    fn render_sidebar(&self, frame: &mut Frame, area: Rect, focus: Focus) {
        if area.is_empty() {
            return;
        }
        let view = if focus == Focus::Navigation {
            &self.navigation
        } else {
            &self.inspector
        };
        if let Some(view) = view {
            let [header, list] =
                Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
            let focused = self.focus == focus && self.overlay.is_none();
            let title = if focus == Focus::Inspector {
                format!(
                    "{} {}{}",
                    if focused { ">" } else { " " },
                    view.title,
                    "  ◀ ▶"
                )
            } else {
                format!("{} {}", if focused { ">" } else { " " }, view.title)
            };
            frame.render_widget(Line::from(title).bold(), header);
            view.render(frame, list, focused);
        }
    }
}
