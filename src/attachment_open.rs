use mnemode::{Error, Library, Note};
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
};

pub(crate) fn open(library: &Library, note: &Note, number: usize) -> Result<Child, Error> {
    let path = library.attachment_open_path(note, number)?;
    let unavailable = || Error::Invalid {
        path: None,
        detail: "Opening an attachment requires a desktop session and xdg-open.".into(),
    };
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err(unavailable());
    }
    let program = env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute() && !dir.starts_with(library.path()))
        .map(|dir| dir.join("xdg-open"))
        .find_map(|candidate| {
            let target = fs::canonicalize(candidate).ok()?;
            (!target.starts_with(library.path())
                && fs::metadata(&target)
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0))
            .then_some(target)
        })
        .ok_or_else(unavailable)?;
    Command::new(&program)
        .arg(path)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|source| Error::Io {
            action: "launch system opener",
            path: program,
            source,
        })
}
