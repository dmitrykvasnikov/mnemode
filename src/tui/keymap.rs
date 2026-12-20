use mnemode::settings::{Origin, Profile, Settings};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::Serialize;

use super::{note::EditorCommand, views::Command, workspace::knowledge};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Command(Command),
    Key(KeyCode),
    Insert,
    Append,
    Select,
    VimPrompt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stroke(KeyCode, KeyModifiers);

impl Stroke {
    pub(super) fn of(key: KeyEvent) -> Self {
        match key.code {
            KeyCode::Char(ch) if ch.is_ascii_uppercase() => Self(
                KeyCode::Char(ch.to_ascii_lowercase()),
                key.modifiers | KeyModifiers::SHIFT,
            ),
            // Punctuation already describes the shifted symbol.
            KeyCode::Char(ch) if ch.is_ascii_punctuation() => {
                Self(key.code, key.modifiers - KeyModifiers::SHIFT)
            }
            _ => Self(key.code, key.modifiers),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('+').peekable();
        let mut modifiers = KeyModifiers::NONE;
        while let Some(part) = parts.next() {
            let lower = part.to_ascii_lowercase();
            if parts.peek().is_some() {
                let modifier = match lower.as_str() {
                    "ctrl" => KeyModifiers::CONTROL,
                    "alt" => KeyModifiers::ALT,
                    "shift" => KeyModifiers::SHIFT,
                    _ => return None,
                };
                if modifiers.contains(modifier) {
                    return None;
                }
                modifiers.insert(modifier);
            } else {
                let code = if lower.len() == 1 && lower.as_bytes()[0].is_ascii_graphic() {
                    KeyCode::Char(lower.chars().next()?)
                } else if let Some(number) = lower.strip_prefix('f') {
                    KeyCode::F(
                        number
                            .parse::<u8>()
                            .ok()
                            .filter(|number| (1..=12).contains(number))?,
                    )
                } else {
                    return None;
                };
                return Some(Self::of(KeyEvent::new(code, modifiers)));
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Navigation,
    Editor,
    Normal,
    Recovery,
}

#[derive(Clone, Serialize)]
struct Binding {
    action: &'static str,
    keys: String,
    scope: Scope,
    origin: Origin,
    #[serde(skip)]
    handler: Option<Action>,
    #[serde(skip)]
    strokes: Vec<Stroke>,
}

pub(crate) struct Keymap {
    bindings: Vec<Binding>,
    pub diagnostics: Vec<String>,
}

pub(super) enum Resolution {
    Command(Action),
    Prefix,
    None,
}

impl Keymap {
    pub(crate) fn build(settings: &Settings) -> Self {
        let defaults = bindings(settings.profile.value);
        let mut effective = defaults.clone();
        let mut diagnostics = Vec::new();
        for (scope, overrides) in [
            (Scope::Navigation, &settings.navigation_keys),
            (Scope::Editor, &settings.editor_keys),
        ] {
            for (name, setting) in overrides {
                let Some(binding) = defaults.iter().find(|binding| {
                    binding.action == name
                        && (binding.scope == scope
                            || (scope == Scope::Editor
                                && binding.scope == Scope::Normal
                                && !matches!(
                                    binding.handler,
                                    Some(
                                        Action::Insert
                                            | Action::Append
                                            | Action::Select
                                            | Action::VimPrompt
                                    )
                                )))
                }) else {
                    diagnostics.push(format!(
                        "Unknown or reserved binding {name:?} ({:?})",
                        setting.origin
                    ));
                    continue;
                };
                let stroke = match &setting.value {
                    Some(key) => match Stroke::parse(key) {
                        Some(stroke) if customizable(stroke) => Some((stroke, key)),
                        _ => {
                            diagnostics.push(format!(
                                "Invalid or reserved key {key:?} for {name} ({:?})",
                                setting.origin
                            ));
                            continue;
                        }
                    },
                    None => None,
                };
                effective.retain(|entry| {
                    entry.action != name
                        || (entry.scope != Scope::Editor
                            && entry.scope != Scope::Normal
                            && entry.scope != scope)
                });
                let (keys, strokes) = stroke.map_or_else(
                    || ("Unbound".into(), Vec::new()),
                    |(stroke, key)| (key.clone(), vec![stroke]),
                );
                effective.push(Binding {
                    origin: setting.origin,
                    keys,
                    strokes,
                    // A modified Vim shortcut can be used in both modes.
                    scope,
                    ..binding.clone()
                });
            }
        }
        for (index, first) in effective.iter().enumerate() {
            for second in &effective[index + 1..] {
                if first.strokes.is_empty() || second.strokes.is_empty() {
                    continue;
                }
                if first.strokes.starts_with(&second.strokes)
                    || second.strokes.starts_with(&first.strokes)
                {
                    diagnostics.push(format!(
                        "Key collision {} ({:?}) and {} ({:?}) on {} / {}",
                        first.action,
                        first.origin,
                        second.action,
                        second.origin,
                        first.keys,
                        second.keys,
                    ));
                }
            }
        }
        if !diagnostics.is_empty() {
            diagnostics.push("Using profile bindings. Review overrides or reset settings.".into());
            effective = defaults;
        }
        Self {
            bindings: effective,
            diagnostics,
        }
    }

    pub(crate) fn report(&self) -> serde_json::Value {
        serde_json::to_value(&self.bindings).expect("key binding report")
    }

    pub(crate) fn help(&self) -> impl Iterator<Item = String> + '_ {
        self.bindings.iter().map(|binding| {
            let scope = match binding.scope {
                Scope::Navigation => "Workspace",
                Scope::Editor => "Note",
                Scope::Normal => "Vim normal",
                Scope::Recovery => "Fixed",
            };
            format!(
                "{:<15} {:<20} {} [{:?}]",
                scope, binding.keys, binding.action, binding.origin
            )
        })
    }

    pub(super) fn primary(&self, action: &str) -> Option<&str> {
        self.bindings
            .iter()
            .find(|binding| binding.action == action && !binding.strokes.is_empty())
            .map(|binding| binding.keys.as_str())
    }

    pub(super) fn resolve(
        &self,
        key: KeyEvent,
        prefix: Option<Stroke>,
        note: bool,
        normal: bool,
    ) -> Resolution {
        let stroke = Stroke::of(key);
        for binding in &self.bindings {
            if !(binding.scope == Scope::Navigation
                || (note && binding.scope == Scope::Editor)
                || (normal && binding.scope == Scope::Normal))
            {
                continue;
            }
            match (prefix, binding.strokes.as_slice()) {
                (None, [one]) if *one == stroke => {
                    return Resolution::Command(binding.handler.expect("active binding"));
                }
                (None, [one, _]) if *one == stroke => return Resolution::Prefix,
                (Some(prefix), [one, two]) if *one == prefix && *two == stroke => {
                    return Resolution::Command(binding.handler.expect("active binding"));
                }
                _ => {}
            }
        }
        Resolution::None
    }
}

fn customizable(Stroke(code, modifiers): Stroke) -> bool {
    match code {
        KeyCode::F(1) => false,
        KeyCode::F(_) => true,
        KeyCode::Char(ch) => {
            // Restrict custom control keys to those reliably distinct from
            // Escape, Tab, Backspace, Enter and paste in a plain Linux PTY.
            (modifiers == KeyModifiers::CONTROL
                && ch.is_ascii_lowercase()
                && !matches!(ch, 'h' | 'i' | 'j' | 'm' | 'q'))
                || modifiers == KeyModifiers::ALT
        }
        _ => false,
    }
}

fn bindings(profile: Profile) -> Vec<Binding> {
    use Action::Key;
    use Command::{
        Back, Buffers, CycleFocus, Editor, Forward, Knowledge, Next, OpenLibrary, Previous, Save,
        Search,
    };
    use KeyCode::*;
    use Scope::{Editor as NoteScope, Navigation, Normal, Recovery};
    let mut result = Vec::new();
    let mut add = |scope, action, keys: &str, handler| {
        result.push(Binding {
            action,
            keys: keys.into(),
            scope,
            origin: Origin::Default,
            handler,
            strokes: handler.map_or_else(Vec::new, |_| {
                keys.split(' ')
                    .map(|part| Stroke::parse(part).expect("built-in key"))
                    .collect()
            }),
        });
    };
    add(Recovery, "command-palette", "F1", None);
    add(Recovery, "quit", "Ctrl+Q", None);
    add(Recovery, "cancel", "Esc", None);
    add(
        Recovery,
        "compare-draft-and-disk",
        "Tab (in recovery)",
        None,
    );
    add(Recovery, "keep-both", "Ctrl+N (in recovery)", None);
    add(Recovery, "resume-draft", "r (in recovery)", None);
    add(Recovery, "discard-draft", "Ctrl+D (in recovery)", None);
    add(Recovery, "move-or-select", "Arrows / Shift+Arrows", None);
    add(
        Recovery,
        "line-or-document-ends",
        "Home/End, Ctrl+Home/End",
        None,
    );
    add(Recovery, "delete-text", "Backspace / Delete", None);
    add(Recovery, "save-scratch", "Ctrl+S (in Scratch)", None);

    for (name, keys, command) in [
        ("buffers", "F2", Buffers),
        ("back", "F4", Back),
        ("forward", "F5", Forward),
        ("focus", "F6", CycleFocus),
        ("open-library", "Ctrl+L", OpenLibrary),
        (
            "switcher",
            if profile == Profile::Emacs {
                "Alt+P"
            } else {
                "Ctrl+P"
            },
            Knowledge(knowledge::Command::Switch),
        ),
        ("search-library", "Alt+F", Search),
        (
            "quick-capture",
            "Alt+1",
            Command::Capture(super::workspace::capture::Command::Quick),
        ),
        (
            "capture-note",
            "Alt+2",
            Command::Capture(super::workspace::capture::Command::Note),
        ),
        (
            "capture-task",
            "Alt+3",
            Command::Capture(super::workspace::capture::Command::Task),
        ),
        (
            "capture-append",
            "Alt+4",
            Command::Capture(super::workspace::capture::Command::Append),
        ),
        (
            "capture-template",
            "Alt+5",
            Command::Capture(super::workspace::capture::Command::Template),
        ),
        ("next-buffer", "Alt+N", Next),
        ("previous-buffer", "Alt+B", Previous),
    ] {
        add(Navigation, name, keys, Some(Action::Command(command)));
    }
    if profile == Profile::Emacs {
        for keys in ["Ctrl+X B", "Ctrl+X Ctrl+B"] {
            add(Navigation, "buffers", keys, Some(Action::Command(Buffers)));
        }
    }
    add(
        NoteScope,
        "save",
        if profile == Profile::Emacs {
            "Ctrl+X Ctrl+S"
        } else {
            "Ctrl+S"
        },
        Some(Action::Command(Save)),
    );
    for (name, keys, action) in [
        (
            "find",
            if profile == Profile::Emacs {
                "Ctrl+S"
            } else {
                "Ctrl+F"
            },
            EditorCommand::Find,
        ),
        ("next-match", "F3", EditorCommand::NextMatch),
        ("previous-match", "Shift+F3", EditorCommand::PreviousMatch),
        (
            "undo",
            if profile == Profile::Emacs {
                "Alt+U"
            } else {
                "Ctrl+Z"
            },
            EditorCommand::Undo,
        ),
        (
            "redo",
            if profile == Profile::Vim {
                "Ctrl+R"
            } else {
                "Alt+R"
            },
            EditorCommand::Redo,
        ),
        ("copy", "Ctrl+C", EditorCommand::Copy),
        (
            "cut",
            if profile == Profile::Emacs {
                "Ctrl+W"
            } else {
                "Ctrl+X"
            },
            EditorCommand::Cut,
        ),
        ("paste", "Ctrl+V", EditorCommand::Paste),
        ("select-all", "Alt+A", EditorCommand::SelectAll),
        ("replace", "Alt+H", EditorCommand::Replace),
    ] {
        add(NoteScope, name, keys, Some(Action::Command(Editor(action))));
    }
    add(
        NoteScope,
        "outline",
        "Alt+O",
        Some(Action::Command(Command::Outline)),
    );
    if profile == Profile::Vim {
        for (name, keys, handler) in [
            ("insert", "i", Action::Insert),
            ("append", "a", Action::Append),
            ("select", "v", Action::Select),
            ("vim-command", ":", Action::VimPrompt),
            ("line-start", "0", Key(Home)),
            ("line-end", "$", Key(End)),
            ("left", "h", Key(Left)),
            ("down", "j", Key(Down)),
            ("up", "k", Key(Up)),
            ("right", "l", Key(Right)),
            ("delete", "x", Key(Delete)),
            ("undo", "u", Action::Command(Editor(EditorCommand::Undo))),
            ("find", "/", Action::Command(Editor(EditorCommand::Find))),
        ] {
            add(Normal, name, keys, Some(handler));
        }
    } else {
        for (name, keys, code) in [
            ("line-start", "Ctrl+A", Home),
            ("left", "Ctrl+B", Left),
            ("line-end", "Ctrl+E", End),
            ("down", "Ctrl+N", Down),
            ("delete", "Ctrl+D", Delete),
        ] {
            add(NoteScope, name, keys, Some(Key(code)));
        }
        if profile == Profile::Emacs {
            add(NoteScope, "right", "Ctrl+F", Some(Key(Right)));
            add(NoteScope, "up", "Ctrl+P", Some(Key(Up)));
            add(
                NoteScope,
                "copy",
                "Alt+W",
                Some(Action::Command(Editor(EditorCommand::Copy))),
            );
        } else {
            add(
                NoteScope,
                "undo",
                "Ctrl+U",
                Some(Action::Command(Editor(EditorCommand::Undo))),
            );
        }
        add(
            NoteScope,
            "paste",
            "Ctrl+Y",
            Some(Action::Command(Editor(EditorCommand::Paste))),
        );
        add(
            NoteScope,
            "redo",
            "Ctrl+R",
            Some(Action::Command(Editor(EditorCommand::Redo))),
        );
    }
    result
}
