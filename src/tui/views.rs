use mnemode::{
    Error, Library,
    index::{self, FindResult},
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

use super::{
    note::EditorCommand,
    workspace::{
        capture,
        knowledge::{self, Action, Jump, TaskOptions},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Home,
    Inbox,
    Recent,
    NewNote,
    Capture(capture::Command),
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
    Outline,
    FoldDepth,
    Tabs,
    FocusMode,
    CycleFocus,
    OpenLibrary,
    CreateLibrary,
    Tour,
    Health,
    Bookmarks,
    Tags,
    Missing,
    Broken,
    Trash,
    Tasks,
    ToggleTask,
    Save,
    Editor(EditorCommand),
    Knowledge(knowledge::Command),
    Color,
    Settings,
    KeyHelp,
    ReloadSettings,
    ResetUserSettings,
    ResetLibrarySettings,
    ExternalEdit,
    VimPrompt,
    Quit,
}

impl Command {
    pub fn available(self, library: bool, note: bool, scratch: bool) -> bool {
        use Command::*;
        match self {
            OpenLibrary | CreateLibrary | Tour | Quit | Color | Settings | KeyHelp
            | ReloadSettings | ResetUserSettings => true,
            ExternalEdit | VimPrompt | Capture(capture::Command::Save) => note,
            Save => note || scratch,
            Editor(_) | Outline | FoldDepth | ToggleTask => note,
            Knowledge(command) => library && (!command.needs_note() || note),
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
        (Capture(capture::Command::Quick), "Quick capture"),
        (Capture(capture::Command::Note), "Capture as note"),
        (Capture(capture::Command::Task), "Capture as task"),
        (Capture(capture::Command::Append), "Append to note"),
        (Capture(capture::Command::Template), "Use a template"),
        (Capture(capture::Command::Blank), "New blank note"),
        (Capture(capture::Command::Browse), "Browse templates"),
        (Capture(capture::Command::Save), "Save as template"),
        (
            Capture(capture::Command::Default),
            "Folder default template",
        ),
        (
            Capture(capture::Command::Destination),
            "Template destination",
        ),
        (
            Capture(capture::Command::QuickTarget),
            "Quick capture destination",
        ),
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
        (Outline, "Open outline"),
        (FoldDepth, "Fold to heading depth"),
        (Editor(EditorCommand::FoldSection), "Fold section"),
        (Editor(EditorCommand::UnfoldSection), "Unfold section"),
        (Editor(EditorCommand::FoldAll), "Fold all sections"),
        (Editor(EditorCommand::UnfoldAll), "Unfold all sections"),
        (Editor(EditorCommand::Narrow), "Narrow to section"),
        (Editor(EditorCommand::Widen), "Widen note"),
        (
            Editor(EditorCommand::ParentSection),
            "Jump to parent section",
        ),
        (
            Editor(EditorCommand::PreviousSection),
            "Jump to previous sibling section",
        ),
        (
            Editor(EditorCommand::NextSection),
            "Jump to next sibling section",
        ),
        (Editor(EditorCommand::SectionUp), "Move section up"),
        (Editor(EditorCommand::SectionDown), "Move section down"),
        (Editor(EditorCommand::Promote), "Promote section"),
        (Editor(EditorCommand::Demote), "Demote section"),
        (Tabs, "Toggle tabs"),
        (FocusMode, "Toggle focus mode"),
        (CycleFocus, "Cycle focus"),
        (OpenLibrary, "Open library"),
        (CreateLibrary, "Create library"),
        (Tour, "Keyboard tour"),
        (Health, "Check library health"),
        (Bookmarks, "Open bookmarks"),
        (Tags, "Browse tags"),
        (Missing, "Missing notes"),
        (Broken, "Broken links"),
        (Trash, "Open Trash"),
        (Tasks, "Open Tasks"),
        (ToggleTask, "Toggle task or checklist item"),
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
        (Settings, "Show effective settings"),
        (KeyHelp, "Show active key bindings"),
        (ReloadSettings, "Reload settings"),
        (ResetUserSettings, "Reset user settings"),
        (ResetLibrarySettings, "Reset library settings"),
        (ExternalEdit, "Edit in external editor"),
        (Quit, "Quit"),
    ]
};

#[derive(Clone)]
pub(super) enum Target {
    Command(Command),
    Note(String),
    Saved(String),
    Tag(String),
    Folder(String),
    Jump(Jump),
    Knowledge(Box<Action>),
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

    pub fn note(title: &str, id: &str, path: &str) -> Self {
        Self::new(format!("{title} [{id}]  {path}"), Target::Note(id.into()))
    }

    pub fn text(label: impl Into<String>) -> Self {
        Self::new(label, Target::None)
    }

    pub fn knowledge(label: impl Into<String>, action: Action) -> Self {
        Self::new(label, Target::Knowledge(Box::new(action)))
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

pub(super) enum ViewContext {
    Plain,
    Library(Command),
    Folder(String),
    Management(Command, String),
    Topic(String),
    Tasks(TaskOptions),
    Search {
        query: String,
        saved: Option<String>,
    },
}

pub(super) struct View {
    pub title: String,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub context: ViewContext,
}

impl View {
    pub fn new(title: impl Into<String>, rows: Vec<Row>) -> Self {
        Self {
            title: title.into(),
            rows,
            selected: 0,
            context: ViewContext::Plain,
        }
    }

    pub fn with_context(mut self, context: ViewContext) -> Self {
        self.context = context;
        self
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
            (Tour, "Keyboard tour"),
        ])
    };
    View::new("Home", rows)
}

pub(super) fn keyboard_tour(loaded: bool) -> View {
    let first = if loaded {
        "Home: use Up/Down and Enter to open Inbox or Tasks."
    } else {
        "Home: choose Create library or Open library, then enter its path."
    };
    View::new(
        "Keyboard tour",
        [
            first,
            "F1 opens the palette. Type part of a command and press Enter.",
            "Try Quick switcher for names or Search library for passages.",
            "Try Open Scratch for private text. F2 lists open buffers.",
            "Show active key bindings lists this profile's shortcuts.",
            "Toggle editor color keeps text labels and focus markers.",
            "Esc returns. Ctrl+Q saves pending work and requests exit.",
        ]
        .into_iter()
        .map(Row::text)
        .collect(),
    )
}

pub(super) fn health(library: &Library) -> Result<View, Error> {
    let report = index::doctor(library.path())?;
    let mut rows = vec![
        Row::text(format!("Index: {}", report.state.as_str())),
        Row::text(format!(
            "Active: {}  Templates: {}  Trash: {}  Files: {}",
            report.active, report.templates, report.trash, report.files
        )),
        Row::text(if report.complete {
            "Coverage: complete"
        } else {
            "Coverage: incomplete"
        }),
    ];
    if report.pending_recovery {
        rows.push(Row::text(
            "Recovery pending. See the recovery guide before repairs.",
        ));
    } else if report.state != index::State::Current {
        rows.push(Row::text(
            "To refresh the cache, run mnemode --library PATH index rebuild.",
        ));
    }
    rows.extend(report.issues.into_iter().map(|issue| {
        let detail = issue.detail.replace(char::is_control, " ");
        Row::text(format!("{:?}: {detail}", issue.path))
    }));
    Ok(View::new("Library health", rows))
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
            Target::Folder(folder.id),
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
                .map(knowledge::trash_row)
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
                .chain(knowledge::tag_actions())
                .collect(),
        ),
        Missing => ("Missing notes", knowledge::missing_rows(library)?),
        Broken => ("Broken links", knowledge::broken_rows(library)?),
        _ => unreachable!("command has no library view"),
    };
    Ok(View::new(title, rows).with_context(ViewContext::Library(command)))
}

pub(super) fn search(
    title: &str,
    query: String,
    saved: Option<String>,
    result: FindResult,
) -> View {
    let mut rows = vec![Row::knowledge("Search options", Action::SearchOptions)];
    if !result.report.complete {
        rows.push(Row::text("Partial coverage. Run doctor for details."));
    }
    if result.hits.is_empty() {
        rows.push(Row::text("No matching notes"));
    }
    for hit in result.hits {
        let path = format!("{} · {}", hit.folder_path, hit.title);
        if hit.passages.is_empty() {
            rows.push(Row::new(
                format!("{path}  {}", hit.preview),
                Target::Note(hit.id),
            ));
        } else {
            for passage in hit.passages {
                rows.push(Row::new(
                    format!(
                        "{path}  L{}:{}  {}",
                        passage.line + 1,
                        passage.column + 1,
                        passage.excerpt
                    ),
                    Target::Jump(Jump {
                        id: hit.id.clone(),
                        digest: hit.digest.clone(),
                        at: passage.span.start,
                    }),
                ));
            }
        }
    }
    let mut view = View::new(format!("Results · {title}"), rows)
        .with_context(ViewContext::Search { query, saved });
    if let Some(first_hit) = view
        .rows
        .iter()
        .position(|row| matches!(row.target, Target::Note(_) | Target::Jump(_)))
    {
        view.selected = first_hit;
    }
    view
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
        0 => return Ok(note.outline()),
        1 => knowledge::metadata_rows(library, id)?,
        2 => knowledge::related_rows(library, id)?,
        3 => knowledge::backlink_rows(library, id)?,
        4 => knowledge::reference_rows(library, id)?,
        5 => knowledge::attachment_inspector_rows(&note.base),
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
