use super::Directory;
use crate::{Error, domain::random_hex_id};
use std::{ffi::OsStr, path::Path};

impl Directory {
    pub(super) fn export_path(&self, path: &str) -> Result<Self, Error> {
        path.split('/')
            .try_fold(self.child(".")?, |dir, name| dir.ensure_child(name))
    }

    pub(crate) fn publish_export<'a>(
        &self,
        name: &OsStr,
        directories: impl IntoIterator<Item = &'a str>,
        payloads: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Result<(), Error> {
        let stage_name = format!(".mn-export-{}.new", random_hex_id()?);
        let stage = self.mkdir(&stage_name)?;
        let prepare = || {
            for path in directories {
                stage.export_path(path)?.sync()?;
            }
            for (path, bytes) in payloads {
                let (parent, name) = path.rsplit_once('/').unwrap_or(("", &path));
                let dir = if parent.is_empty() {
                    stage.child(".")?
                } else {
                    stage.export_path(parent)?
                };
                dir.write_new(name.as_ref(), &bytes, None)?;
                dir.sync()?;
            }
            stage.sync()?;
            if self.child(&stage_name)?.identity()? != stage.identity()? {
                return Err(Error::conflict("export staging directory changed"));
            }
            self.rename_absent(stage_name.as_ref(), name)
        };
        prepare().map_err(|error| {
            Error::conflict(format!(
                "Export could not publish {:?}: {error}. Review incomplete staging at {:?}",
                self.path.join(Path::new(name)),
                stage.path
            ))
        })?;
        self.sync()
    }
}
