//! A foreground editor receives an isolated copy of a note body.
use rustix::fs::OFlags;
use std::{
    env, fs,
    io::Read,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};

use super::{
    preference_scope,
    settings::{EditorCommand, validate_program},
};
use crate::{
    Error, Library, Note,
    domain::random_hex_id,
    store::{Directory, io_error},
};

const BODY: &str = "Note body.md";
const BASE: &str = "base.md";

pub struct Editor {
    program: PathBuf,
    invocation: PathBuf,
    args: Vec<String>,
}

impl Editor {
    /// Resolve only a trusted setting against absolute PATH entries outside the library.
    pub fn resolve(command: Option<&EditorCommand>, library: &Library) -> Result<Self, Error> {
        let command = command.ok_or_else(|| {
            Error::invalid(
                None,
                "configure an editor in user settings or set VISUAL or EDITOR",
            )
        })?;
        validate_program(&command.program).map_err(|message| Error::invalid(None, message))?;
        let name = Path::new(&command.program);
        let candidates = if name.is_absolute() {
            vec![name.to_owned()]
        } else {
            env::var_os("PATH")
                .into_iter()
                .flat_map(|path| {
                    env::split_paths(&path)
                        .filter(|dir| dir.is_absolute())
                        .map(|dir| dir.join(name))
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        for path in candidates {
            if path.starts_with(library.path()) {
                continue;
            }
            if let Ok(target) = fs::canonicalize(&path)
                && !target.starts_with(library.path())
                && fs::metadata(&target)
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            {
                return Ok(Self {
                    program: target,
                    invocation: path,
                    args: command.args.clone(),
                });
            }
        }
        Err(Error::invalid(
            Some(name),
            "editor executable unavailable outside the library",
        ))
    }
}

pub struct EditCopy {
    root: Directory,
    dir: Directory,
    session: String,
}

impl EditCopy {
    /// Durably stage both the checked base and the editable body before starting the child.
    pub fn prepare(note: &Note, body: &str) -> Result<Self, Error> {
        let scope = preference_scope(note.library_path(), note.library_id(), true)?
            .expect("creating private scope");
        let root = scope.private_child("external-edits")?;
        scope.sync()?;
        let session = random_hex_id()?;
        let dir = root.mkdir(&session)?;
        dir.write_new(BASE.as_ref(), note.source().as_bytes(), None)?;
        dir.write_new(BODY.as_ref(), body.as_bytes(), None)?;
        dir.sync()?;
        root.sync()?;
        Ok(Self { root, dir, session })
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path.join(BODY)
    }

    /// The caller restores normal terminal modes before running this method.
    pub fn run(&self, editor: &Editor) -> Result<String, Error> {
        let status = Command::new(&editor.program)
            .arg0(&editor.invocation)
            .args(&editor.args)
            .arg(self.path())
            .current_dir(&self.dir.path)
            .status()
            .map_err(|err| io_error("launch editor", &editor.program, err))?;
        let synced = self.sync_body();
        if !status.success() {
            let mut detail = format!("editor exited with {status}");
            if let Err(error) = synced {
                detail.push_str(&format!(". {error}"));
            }
            return Err(Error::invalid(Some(&editor.program), detail));
        }
        let mut body = String::new();
        synced?
            .read_to_string(&mut body)
            .map_err(|err| io_error("read UTF-8 editor copy", &self.path(), err))?;
        Ok(body)
    }

    fn sync_body(&self) -> Result<fs::File, Error> {
        let (file, _) = self.dir.open_regular(BODY.as_ref(), OFlags::RDONLY)?;
        file.sync_all()
            .map_err(|err| io_error("sync editor copy", &self.path(), err))?;
        self.dir.sync()?;
        Ok(file)
    }

    /// Retire a copy only after its content is accounted for.
    pub fn retire(self) -> Result<(), Error> {
        self.dir.remove(BODY, false)?;
        self.dir.remove(BASE, false)?;
        self.root.remove(&self.session, true)?;
        self.root.sync()
    }
}
