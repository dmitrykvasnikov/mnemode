use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    io::{self, Read},
    num::NonZeroUsize,
    os::unix::fs::MetadataExt,
    path::PathBuf,
};

use rustix::fs::OFlags;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{preference_scope, private_root, read_choice, write_choice};
use crate::{
    Error, Library,
    domain::random_hex_id,
    format::companion::CheckedJson,
    store::{Directory, io_error},
};

const FILE: &str = "settings.json";

#[derive(Clone, Copy, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Default,
    Emacs,
    Vim,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Default,
    Environment,
    User,
    Library,
    Flag,
}

#[derive(Serialize)]
pub struct Setting<T> {
    pub value: T,
    pub origin: Origin,
}

impl<T> Setting<T> {
    fn new(value: T, origin: Origin) -> Self {
        Self { value, origin }
    }

    fn apply(&mut self, value: Option<T>, origin: Origin) {
        if let Some(value) = value {
            *self = Self::new(value, origin);
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Overrides {
    pub profile: Option<Profile>,
    pub color: Option<bool>,
    pub tabs: Option<bool>,
    pub revision_limit: Option<NonZeroUsize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Editor {
    program: String,
    #[serde(default)]
    args: Vec<String>,
}

pub struct EditorCommand {
    pub(crate) program: OsString,
    pub(crate) args: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Layer {
    format: u32,
    library_id: Option<String>,
    profile: Option<Profile>,
    color: Option<bool>,
    tabs: Option<bool>,
    revision_limit: Option<NonZeroUsize>,
    editor: Option<Editor>,
    #[serde(default)]
    navigation_keys: BTreeMap<String, Option<String>>,
    #[serde(default)]
    editor_keys: BTreeMap<String, Option<String>>,
}

pub type Bindings = BTreeMap<String, Setting<Option<String>>>;

pub struct Settings {
    pub profile: Setting<Profile>,
    pub color: Setting<bool>,
    pub tabs: Setting<bool>,
    pub revision_limit: Setting<NonZeroUsize>,
    pub editor: Setting<Option<EditorCommand>>,
    pub navigation_keys: Bindings,
    pub editor_keys: Bindings,
    pub diagnostics: Vec<String>,
    pub user_path: Option<PathBuf>,
    pub library_path: Option<PathBuf>,
}

impl Settings {
    pub fn load(library: Option<&Library>, flags: Overrides) -> Self {
        let monochrome = env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
            || env::var_os("TERM").is_some_and(|value| value == "dumb");
        let editor = ["VISUAL", "EDITOR"]
            .into_iter()
            .find_map(|name| env::var_os(name).filter(|value| !value.is_empty()));
        let mut settings = Self {
            profile: Setting::new(Profile::Default, Origin::Default),
            color: Setting::new(
                !monochrome,
                if monochrome {
                    Origin::Environment
                } else {
                    Origin::Default
                },
            ),
            tabs: Setting::new(false, Origin::Default),
            revision_limit: Setting::new(crate::app::DEFAULT_REVISION_LIMIT, Origin::Default),
            editor: match editor {
                Some(program) => Setting::new(
                    Some(EditorCommand {
                        program,
                        args: Vec::new(),
                    }),
                    Origin::Environment,
                ),
                None => Setting::new(None, Origin::Default),
            },
            navigation_keys: Bindings::new(),
            editor_keys: Bindings::new(),
            diagnostics: Vec::new(),
            user_path: config_base()
                .ok()
                .map(|path| path.join("mnemode").join(FILE)),
            library_path: None,
        };
        settings.read_layer(user_directory(library, false), None);
        if let Some(library) = library {
            match read_choice(library.path(), library.id(), "terminal-tabs") {
                Ok(value) => settings.tabs.apply(value, Origin::Library),
                Err(error) => settings.diagnostics.push(error.to_string()),
            }
            let dir = library_directory(library, false);
            settings.library_path = dir
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|dir| dir.path.join(FILE));
            settings.read_layer(dir, Some(library.id()));
        }
        settings.profile.apply(flags.profile, Origin::Flag);
        settings.color.apply(flags.color, Origin::Flag);
        settings.tabs.apply(flags.tabs, Origin::Flag);
        settings
            .revision_limit
            .apply(flags.revision_limit, Origin::Flag);
        settings
    }

    fn read_layer(&mut self, dir: Result<Option<Directory>, Error>, library_id: Option<&str>) {
        let layer =
            match dir.and_then(|dir| dir.map(|dir| read_config(&dir, library_id)).transpose()) {
                Ok(Some(Some(layer))) => layer,
                Ok(_) => return,
                Err(error) => {
                    self.diagnostics.push(error.to_string());
                    return;
                }
            };
        let origin = if library_id.is_some() {
            Origin::Library
        } else {
            Origin::User
        };
        self.profile.apply(layer.profile, origin);
        self.color.apply(layer.color, origin);
        self.tabs.apply(layer.tabs, origin);
        self.revision_limit.apply(layer.revision_limit, origin);
        if let Some(Editor { program, args }) = layer.editor {
            self.editor = Setting::new(
                Some(EditorCommand {
                    program: program.into(),
                    args,
                }),
                origin,
            );
        }
        self.navigation_keys.extend(
            layer
                .navigation_keys
                .into_iter()
                .map(|(key, value)| (key, Setting::new(value, origin))),
        );
        self.editor_keys.extend(
            layer
                .editor_keys
                .into_iter()
                .map(|(key, value)| (key, Setting::new(value, origin))),
        );
    }

    pub fn values(&self) -> Value {
        json!({
            "profile": self.profile,
            "color": self.color,
            "tabs": self.tabs,
            "revision_limit": self.revision_limit,
            "editor": {
                "value": self.editor.value.as_ref().map(|editor| json!({
                    "program": editor.program.to_string_lossy(),
                    "args": editor.args,
                })),
                "origin": self.editor.origin,
            },
        })
    }

    pub fn lines(&self, session_color: Option<bool>) -> Vec<String> {
        let mut values = self.values();
        if let Some(color) = session_color {
            values["color"] = json!({"value": color, "origin": "session"});
        }
        let mut lines = values
            .as_object()
            .expect("settings object")
            .iter()
            .map(|(name, field)| {
                let origin = field["origin"].as_str().expect("setting origin");
                format!("{name} = {}  [{origin}]", field["value"])
            })
            .collect::<Vec<_>>();
        for (label, path) in [
            ("User file", &self.user_path),
            ("Library file", &self.library_path),
        ] {
            if let Some(path) = path {
                lines.push(format!(
                    "{label}  {}",
                    path.display().to_string().escape_debug()
                ));
            }
        }
        lines
    }
}

pub(super) fn config_base() -> Result<PathBuf, Error> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })
        .ok_or_else(|| {
            Error::invalid(
                None,
                "set an absolute XDG_CONFIG_HOME or HOME for user settings",
            )
        })
}

fn user_directory(library: Option<&Library>, create: bool) -> Result<Option<Directory>, Error> {
    let base = match config_base() {
        Ok(base) => base,
        Err(_) if !create => return Ok(None),
        Err(error) => return Err(error),
    };
    private_root(&base, library.map(Library::path), create)
}

fn library_directory(library: &Library, create: bool) -> Result<Option<Directory>, Error> {
    preference_scope(library.path(), library.id(), create)
}

pub(super) fn check_local(dir: &Directory, id: &str) -> Result<(), Error> {
    read_config(dir, Some(id)).map(|_| ())
}

fn read_config(dir: &Directory, library_id: Option<&str>) -> Result<Option<Layer>, Error> {
    let path = dir.path.join(FILE);
    let (mut file, meta) = match dir.open_regular(FILE.as_ref(), OFlags::RDONLY) {
        Ok(open) => open,
        Err(error) if error.is_io(io::ErrorKind::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if meta.mode() & 0o022 != 0 {
        return Err(Error::invalid(
            Some(&path),
            "settings must be writable only by the user",
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|err| io_error("read settings", &path, err))?;
    let CheckedJson(raw) = serde_json::from_slice(&bytes)
        .map_err(|err| Error::invalid(Some(&path), err.to_string()))?;
    let has_editor = raw.get("editor").is_some();
    let layer: Layer =
        serde_json::from_value(raw).map_err(|err| Error::invalid(Some(&path), err.to_string()))?;
    if layer.format != 1 || layer.library_id.as_deref() != library_id {
        return Err(Error::invalid(
            Some(&path),
            "expected format 1 and the correct library scope",
        ));
    }
    if library_id.is_some() && has_editor {
        return Err(Error::invalid(
            Some(&path),
            "editor commands belong in trusted user settings",
        ));
    }
    if let Some(editor) = &layer.editor {
        validate_program(editor.program.as_ref())
            .map_err(|error| Error::invalid(Some(&path), error))?;
        if editor.args.iter().any(|arg| arg.contains('\0')) {
            return Err(Error::invalid(
                Some(&path),
                "editor arguments cannot contain NUL",
            ));
        }
    }
    Ok(Some(layer))
}

pub(super) fn validate_program(program: &std::ffi::OsStr) -> Result<(), &'static str> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = program.as_bytes();
    if bytes.is_empty()
        || bytes.contains(&0)
        || bytes.starts_with(b"-")
        || (!std::path::Path::new(program).is_absolute() && bytes.contains(&b'/'))
    {
        return Err("editor program must be an absolute path or an executable name");
    }
    Ok(())
}

fn select_directory(
    library: Option<&Library>,
    local: bool,
    create: bool,
) -> Result<Option<Directory>, Error> {
    match (local, library) {
        (false, _) => user_directory(library, create),
        (true, Some(library)) => library_directory(library, create),
        (true, None) => Err(Error::invalid(None, "select a library for local settings")),
    }
}

/// Return the user or library settings filename, creating its private directory if needed.
pub fn path(library: Option<&Library>, local: bool) -> Result<PathBuf, Error> {
    Ok(select_directory(library, local, true)?
        .expect("creating settings directory")
        .path
        .join(FILE))
}

fn settings_lock(dir: &Directory) -> Result<std::fs::File, Error> {
    let (file, _) = dir.open_regular("choices.lock".as_ref(), OFlags::CREATE | OFlags::RDWR)?;
    file.lock()
        .map_err(|err| io_error("lock settings", &dir.path, err))?;
    Ok(file)
}

/// Retain settings under unique backup names before restoring inherited defaults.
pub fn reset(library: Option<&Library>, local: bool) -> Result<Vec<PathBuf>, Error> {
    let Some(dir) = select_directory(library, local, false)? else {
        return Ok(Vec::new());
    };
    let _lock = settings_lock(&dir)?;
    let mut backups = Vec::new();
    for name in [FILE, "terminal-tabs"]
        .into_iter()
        .take(if local { 2 } else { 1 })
    {
        if dir.exists(name.as_ref())? {
            let backup = format!("{name}.reset-{}.bak", random_hex_id()?);
            dir.rename_absent(name.as_ref(), backup.as_ref())?;
            dir.sync()?;
            backups.push(dir.path.join(backup));
        }
    }
    Ok(backups)
}

/// Persist a tab toggle in the application-owned preference file.
pub(crate) fn set_tabs(library: &Library, visible: bool) -> Result<(), Error> {
    if let Some(dir) = library_directory(library, false)?
        && read_config(&dir, Some(library.id()))?.is_some_and(|layer| layer.tabs.is_some())
    {
        return Err(Error::invalid(
            Some(&dir.path.join(FILE)),
            "edit tabs in this file and reload settings",
        ));
    }
    write_choice(library.path(), library.id(), "terminal-tabs", visible)
}
