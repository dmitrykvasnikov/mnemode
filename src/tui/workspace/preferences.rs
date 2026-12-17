use super::*;
use mnemode::{Error, settings};

impl Workspace {
    pub(super) fn report_invalid_settings(&mut self) {
        if !self.settings.diagnostics.is_empty() || !self.keys.diagnostics.is_empty() {
            self.message = "Invalid settings. F1 Show effective settings or Reset settings".into();
        }
    }

    pub(super) fn reload_settings(&mut self) {
        self.settings = Settings::load(self.library.as_ref(), self.overrides);
        self.keys = Keymap::build(&self.settings);
        self.color_override = None;
        self.color = self.settings.color.value;
        self.tabs = self.settings.tabs.value;
        self.prefix = None;
        self.vim_mode = VimMode::Normal;
        self.library = self
            .library
            .take()
            .map(|library| library.with_revision_limit(self.settings.revision_limit.value));
        self.message = "Reloaded settings".into();
        self.report_invalid_settings();
    }

    pub(super) fn preferences_view(&mut self, keys: bool) {
        let title = if keys {
            "Active key bindings"
        } else {
            "Effective settings"
        };
        let mut rows = Vec::new();
        if keys {
            rows.extend(self.keys.help().map(Row::text));
            if self.settings.profile.value == settings::Profile::Vim {
                rows.push(Row::text(
                    "Vim commands   :w Save   :q Quit   :wq Save and quit   :b Buffers",
                ));
            }
        } else {
            rows.extend(
                self.settings
                    .lines(self.color_override)
                    .into_iter()
                    .map(Row::text),
            );
        }
        rows.extend(
            self.settings
                .diagnostics
                .iter()
                .chain(&self.keys.diagnostics)
                .map(|error| Row::text(format!("Settings warning  {}", error.escape_debug()))),
        );
        self.overlay = Some(Overlay::Help(View::new(title, rows)));
    }

    pub(super) fn reset_settings(&mut self, local: bool) {
        match settings::reset(self.library.as_ref(), local) {
            Ok(backups) => {
                self.reload_settings();
                if self.settings.diagnostics.is_empty() && self.keys.diagnostics.is_empty() {
                    self.message = backups.first().map_or_else(
                        || "No settings to reset".into(),
                        |path| format!("Settings reset. Backup {}", path.display()),
                    );
                }
            }
            Err(error) => self.message = format!("Reset failed. {error}"),
        }
    }

    pub(super) fn request_external_edit(&mut self) {
        let Content::Note(note) = &self.active().content else {
            return;
        };
        if note.reviewing() || note.modal() || note.read_only() {
            self.message = "Open an editable note outside draft review".into();
            return;
        }
        let result = Editor::resolve(self.settings.editor.value.as_ref(), self.library()).and_then(
            |editor| {
                let copy = EditCopy::prepare(&note.base, note.visible_body())?;
                Ok((editor, copy))
            },
        );
        match result {
            Ok(task) => self.external_edit = Some(task),
            Err(error) => self.message = format!("External edit failed. {error}"),
        }
    }

    pub(crate) fn take_external_edit(&mut self) -> Option<(Editor, EditCopy)> {
        self.external_edit.take()
    }

    pub(crate) fn finish_external_edit(&mut self, copy: EditCopy, result: Result<String, Error>) {
        let path = copy.path();
        let saved = match result {
            Ok(body) => {
                let library = self.library.as_ref().expect("note belongs to library");
                let buffer = self.buffers.get_mut(&self.active).expect("active editor");
                let Content::Note(note) = &mut buffer.content else {
                    unreachable!()
                };
                note.accept_external(library, body)
            }
            Err(error) => {
                self.message = format!("External edit failed. {error}. Copy {}", path.display());
                return;
            }
        };
        self.message = if saved {
            match copy.retire() {
                Ok(()) => String::new(),
                Err(error) => format!("Editor copy cleanup failed. {error}"),
            }
        } else {
            format!("External copy kept at {}", path.display())
        };
    }
}
