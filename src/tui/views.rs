use mnemode::{
    Error, Library,
    index::{self, FindResult, NoteKind},
    markdown::{Markdown, SourceMap},
};
use ratatui::{
    Frame,
    crossterm::event::KeyCode,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::Paragraph,
};
use ratatui_textarea::{DataCursor, TextArea};

use super::note::EditorCommand;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Home,
    Inbox,
    Recent,
    NewNote,
    Search,
    Saved,
    Scratch,
    ClearScratch,
    ConvertScratch,
    RecoverScratch,
    Back,
    Forward,
    Buffers,
    Modified,
    Previous,
    Next,
    LastUsed,
    Pin,
    Close,
    CloseOthers,
    Reopen,
    Sidebar,
    Inspector,
    Tabs,
    FocusMode,
    CycleFocus,
    OpenLibrary,
    CreateLibrary,
    Bookmarks,
    Tags,
    Missing,
    Broken,
    Trash,
    Tasks,
    Save,
    Editor(EditorCommand),
    Color,
    Quit,
}

impl Command {
    pub fn available(self, library: bool, note: bool, scratch: bool) -> bool {
        use Command::*;
        match self {
            OpenLibrary | CreateLibrary | Quit | Color => true,
            Save => note || scratch,
            Editor(_) => note,
            ClearScratch | ConvertScratch | RecoverScratch => scratch,
            _ => library,
        }
    }
}

pub(super) const COMMANDS: &[(Command, &str)] = {
    use Command::*;
    &[
        (Home, "Go to Home"),
        (Inbox, "Open Inbox"),
        (Recent, "Open Recent"),
        (NewNote, "New note"),
        (Search, "Search library"),
        (Saved, "Saved searches"),
        (Scratch, "Open Scratch"),
        (ClearScratch, "Clear Scratch"),
        (ConvertScratch, "Convert Scratch to note"),
        (RecoverScratch, "Recover Scratch as note"),
        (Back, "Go back"),
        (Forward, "Go forward"),
        (Buffers, "List buffers"),
        (Modified, "List modified buffers"),
        (Previous, "Previous buffer"),
        (Next, "Next buffer"),
        (LastUsed, "Last used buffer"),
        (Pin, "Toggle buffer pin"),
        (Close, "Close buffer"),
        (CloseOthers, "Close other buffers"),
        (Reopen, "Reopen last closed buffer"),
        (Sidebar, "Toggle navigation sidebar"),
        (Inspector, "Toggle inspector"),
        (Tabs, "Toggle tabs"),
        (FocusMode, "Toggle focus mode"),
        (CycleFocus, "Cycle focus"),
        (OpenLibrary, "Open library"),
        (CreateLibrary, "Create library"),
        (Bookmarks, "Open bookmarks"),
        (Tags, "Browse tags"),
        (Missing, "Missing notes"),
        (Broken, "Broken links"),
        (Trash, "Open Trash"),
        (Tasks, "Open Tasks"),
        (Save, "Save buffer"),
        (Editor(EditorCommand::Styled), "Styled edit"),
        (Editor(EditorCommand::Raw), "Raw edit"),
        (Editor(EditorCommand::Read), "Read only"),
        (Editor(EditorCommand::SelectAll), "Select all text"),
        (Editor(EditorCommand::Undo), "Undo edit"),
        (Editor(EditorCommand::Redo), "Redo edit"),
        (Editor(EditorCommand::Find), "Find in note"),
        (Editor(EditorCommand::NextMatch), "Next find match"),
        (Editor(EditorCommand::PreviousMatch), "Previous find match"),
        (Editor(EditorCommand::Replace), "Replace in note"),
        (Editor(EditorCommand::Copy), "Copy selection"),
        (Editor(EditorCommand::Cut), "Cut selection"),
        (Editor(EditorCommand::Paste), "Paste from in-app clipboard"),
        (Editor(EditorCommand::CopyBlock), "Copy code block"),
        (Editor(EditorCommand::Footnote), "Jump to footnote"),
        (Editor(EditorCommand::EditLabel), "Edit link label"),
        (
            Editor(EditorCommand::RefreshLabels),
            "Refresh displayed link titles",
        ),
        (Color, "Toggle editor color"),
        (Quit, "Quit"),
    ]
};

#[derive(Clone)]
pub(super) enum Target {
    Command(Command),
    Note(String),
    Saved(String),
    Tag(String),
    Cursor(DataCursor),
    Buffer(usize),
    None,
}

pub(super) struct Row {
    label: String,
    pub target: Target,
}

impl Row {
    pub fn new(label: impl Into<String>, target: Target) -> Self {
        Self {
            label: label.into(),
            target,
        }
    }

    fn note(title: &str, id: &str, path: &str) -> Self {
        Self::new(format!("{title} [{id}]  {path}"), Target::Note(id.into()))
    }

    fn text(label: impl Into<String>) -> Self {
        Self::new(label, Target::None)
    }

    pub fn rank(&self, query: &str) -> u8 {
        let label = self.label.to_lowercase();
        let query = query.trim().to_lowercase();
        if query.is_empty() || label == query {
            0
        } else if label.starts_with(&query) {
            1
        } else if label.contains(&query) {
            2
        } else {
            3
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let label = self.label.to_lowercase();
        let mut chars = label.chars();
        query
            .to_lowercase()
            .chars()
            .all(|wanted| wanted.is_whitespace() || chars.any(|actual| actual == wanted))
    }
}

pub(super) struct View {
    pub title: String,
    pub rows: Vec<Row>,
    pub selected: usize,
}

impl View {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self {
            title: title.into(),
            rows,
            selected: 0,
        }
    }

    pub fn target(&self) -> Option<Target> {
        self.rows.get(self.selected).map(|row| row.target.clone())
    }

    pub fn move_selection(&mut self, key: KeyCode) {
        let last = self.rows.len().saturating_sub(1);
        self.selected = match key {
            KeyCode::Up => self.selected.saturating_sub(1),
            KeyCode::Down => self.selected.saturating_add(1),
            KeyCode::PageUp => self.selected.saturating_sub(10),
            KeyCode::PageDown => self.selected.saturating_add(10),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => self.selected,
        }
        .min(last);
    }

    pub fn render(&self, frame: &mut Frame, area: Rect, focused: bool) {
        if area.is_empty() {
            return;
        }
        let visible = usize::from(area.height);
        let start = (self.selected + 1).saturating_sub(visible);
        let lines: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
            .map(|(index, row)| {
                let selected = index == self.selected;
                let prefix = if selected && focused { "> " } else { "  " };
                let label = row.label.replace(|ch: char| ch.is_control(), " ");
                let line = Line::from(format!("{prefix}{label}"));
                if selected && focused {
                    line.style(Style::default().add_modifier(Modifier::REVERSED))
                } else {
                    line
                }
            })
            .collect();
        if lines.is_empty() {
            frame.render_widget(Line::from("  No entries"), area);
        } else {
            frame.render_widget(Paragraph::new(lines), area);
        }
    }
}

fn shortcuts(commands: &[(Command, &str)]) -> Vec<Row> {
    commands
        .iter()
        .map(|(cmd, label)| Row::new(*label, Target::Command(*cmd)))
        .collect()
}

pub(super) fn home(loaded: bool) -> View {
    use Command::*;
    let rows = if loaded {
        shortcuts(&[
            (Inbox, "Inbox"),
            (Recent, "Recent"),
            (Tasks, "Tasks"),
            (Missing, "Missing notes"),
            (Saved, "Saved searches"),
            (NewNote, "New note"),
        ])
    } else {
        shortcuts(&[
            (OpenLibrary, "Open library"),
            (CreateLibrary, "Create library"),
        ])
    };
    View::new("Home", rows)
}

pub(super) fn sidebar(library: &Library) -> Result<View, Error> {
    use Command::*;
    let mut rows = shortcuts(&[
        (Home, "Home"),
        (Bookmarks, "Bookmarks"),
        (Tags, "Tags"),
        (Broken, "Broken links"),
        (Trash, "Trash"),
    ]);
    for folder in library.tree(None)? {
        let indent = " ".repeat(folder.depth);
        rows.push(Row::new(
            format!("{indent}{}", folder.path),
            folder.overview.map(Target::Note).unwrap_or(Target::None),
        ));
        rows.extend(folder.notes.iter().map(|note| {
            Row::new(
                format!("{indent}  {}", note.title()),
                Target::Note(note.id().into()),
            )
        }));
    }
    Ok(View::new("Navigation", rows))
}

pub(super) fn library_view(library: &Library, command: Command) -> Result<View, Error> {
    use Command::*;
    let (title, rows) = match command {
        Recent => (
            "Recent",
            library
                .quick_switch("")?
                .iter()
                .map(|note| Row::note(&note.title, &note.id, &note.folder_path))
                .collect(),
        ),
        Bookmarks => (
            "Bookmarks",
            library
                .bookmarks()?
                .into_iter()
                .map(|bookmark| match bookmark.note {
                    Some(note) => Row::note(&note.title, &note.id, &note.folder_path),
                    None => Row::text(format!("Unavailable [{}]", bookmark.id)),
                })
                .collect(),
        ),
        Saved => (
            "Saved searches",
            library
                .saved_searches()?
                .into_iter()
                .map(|search| {
                    Row::new(
                        format!("{}  {}", search.name, search.query),
                        Target::Saved(search.id),
                    )
                })
                .collect(),
        ),
        Trash => (
            "Trash",
            library
                .trashed_notes()?
                .into_iter()
                .map(|note| Row::text(format!("{} [{}]", note.title, note.id)))
                .collect(),
        ),
        Tags => (
            "Tags",
            index::refresh(library.path())?
                .facets
                .into_iter()
                .map(|facet| {
                    Row::new(
                        format!("{}  ({})", facet.tag, facet.count),
                        Target::Tag(facet.tag),
                    )
                })
                .collect(),
        ),
        Tasks => (
            "Tasks",
            index::refresh(library.path())?
                .notes
                .into_iter()
                .filter(|note| note.kind == NoteKind::Active && !note.data.tasks.is_empty())
                .map(|note| {
                    Row::new(
                        format!(
                            "{}  ({} open)",
                            note.data.title,
                            note.data
                                .tasks
                                .iter()
                                .filter(|task| !task.completed)
                                .count()
                        ),
                        Target::Note(note.data.id),
                    )
                })
                .collect(),
        ),
        Missing => (
            "Missing notes",
            index::refresh(library.path())?
                .references()
                .missing()
                .iter()
                .map(|topic| {
                    Row::new(
                        format!("{}  ({} sources)", topic.topic, topic.source_count),
                        Target::Note(topic.occurrences[0].source.id.into()),
                    )
                })
                .collect(),
        ),
        Broken => (
            "Broken links",
            index::refresh(library.path())?
                .references()
                .broken()
                .iter()
                .map(|link| {
                    Row::new(
                        format!("{}  in {}", link.label, link.source.title),
                        Target::Note(link.source.id.into()),
                    )
                })
                .collect(),
        ),
        _ => unreachable!("command has no library view"),
    };
    Ok(View::new(title, rows))
}

pub(super) fn search(title: &str, result: FindResult) -> View {
    let mut rows: Vec<_> = result
        .hits
        .into_iter()
        .map(|hit| {
            let passage = hit
                .passages
                .first()
                .map_or_else(|| hit.preview.as_str(), |passage| passage.excerpt.as_str());
            Row::new(
                format!("{} [{}]  {}  {passage}", hit.title, hit.id, hit.folder_path),
                Target::Note(hit.id),
            )
        })
        .collect();
    if !result.report.complete {
        rows.insert(0, Row::text("Partial coverage. Run doctor for details."));
    }
    View::new(format!("Results · {title}"), rows)
}

pub(super) const INSPECTOR_TABS: &[&str] = &[
    "Outline",
    "Properties",
    "Related",
    "Backlinks",
    "References",
    "Attachments",
];

pub(super) fn inspector(
    library: &Library,
    tab: usize,
    note: &super::note::NoteEditor,
) -> Result<View, Error> {
    let id = note.base.id();
    let rows = match tab {
        0 => {
            let body = note.visible_body();
            let markdown = Markdown::parse(body);
            let map = SourceMap::new(body);
            markdown
                .headings
                .iter()
                .filter_map(|heading| {
                    let position = map.position(heading.title.start)?;
                    Some(Row::new(
                        &body[heading.title.clone()],
                        Target::Cursor(DataCursor(position.line, 0)),
                    ))
                })
                .collect()
        }
        1 => library
            .inspect_metadata(id, 0)?
            .properties
            .into_iter()
            .map(|(name, value)| {
                Row::text(format!(
                    "{name} = {}",
                    serde_json::to_value(value).expect("serializable property")
                ))
            })
            .collect(),
        2 => library
            .related_notes(id)?
            .into_iter()
            .map(|target| match library.read_note(&target) {
                Ok(note) => Row::note(note.title(), &target, ""),
                Err(_) => Row::text(format!("Unavailable [{target}]")),
            })
            .collect(),
        3 => index::refresh(library.path())?
            .references()
            .backlinks(id)?
            .sources
            .iter()
            .map(|entry| {
                Row::note(
                    entry.source.title,
                    entry.source.id,
                    entry.source.folder_path.unwrap_or(""),
                )
            })
            .collect(),
        4 => library
            .external_references(id)?
            .into_iter()
            .map(|reference| Row::text(format!("{}  {}", reference.title, reference.url)))
            .collect(),
        5 => library
            .inspect_metadata(id, 0)?
            .managed
            .into_iter()
            .map(Row::text)
            .collect(),
        _ => unreachable!("inspector tab"),
    };
    Ok(View::new(INSPECTOR_TABS[tab], rows))
}

pub(super) fn move_cursor(text: &mut TextArea<'_>, DataCursor(row, column): DataCursor) {
    use ratatui_textarea::CursorMove;
    if text.cursor() == DataCursor(row, column) {
        return;
    }
    let row = row.min(text.lines().len() - 1);
    let column = column.min(text.lines()[row].chars().count());
    let jump_row = row.min(usize::from(u16::MAX)) as u16;
    let jump_column = column.min(usize::from(u16::MAX)) as u16;
    // Jump accepts u16 coordinates. Finish longer positions with editor moves.
    text.move_cursor(CursorMove::Jump(jump_row, 0));
    for _ in usize::from(jump_row)..row {
        text.move_cursor(CursorMove::Down);
    }
    if row <= usize::from(u16::MAX) {
        text.move_cursor(CursorMove::Jump(jump_row, jump_column));
    }
    for _ in text.cursor().1..column {
        text.move_cursor(CursorMove::Forward);
    }
}
