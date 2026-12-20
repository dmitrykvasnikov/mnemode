//! A managed object is its own recovery image. Move the one verified inode
//! between two fixed names, without loading a potentially large file into RAM.
use super::{Directory, history::Change};
use crate::{Error, domain::valid_digest};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ManagedMove {
    Install(String),
    Trash(String),
    Restore(String),
    Purge(String),
}

impl ManagedMove {
    pub fn key(&self) -> &str {
        match self {
            Self::Install(key) | Self::Trash(key) | Self::Restore(key) | Self::Purge(key) => key,
        }
    }

    pub(super) fn changes(&self) -> Vec<Change> {
        let key = self.key();
        let live = format!("files/{key}");
        let trash = format!("trash/files/{key}");
        let (from, to) = match self {
            Self::Install(_) => {
                return vec![Change {
                    path: live,
                    before: None,
                    after: Some(key.into()),
                }];
            }
            Self::Trash(_) => (live, Some(trash)),
            Self::Restore(_) => (trash, Some(live)),
            Self::Purge(_) => (trash, None),
        };
        let mut changes = vec![Change {
            path: from,
            before: Some(key.into()),
            after: None,
        }];
        if let Some(path) = to {
            changes.push(Change {
                path,
                before: None,
                after: Some(key.into()),
            });
        }
        changes
    }

    // Only canonical pairs are valid. A single removal is legal exclusively
    // in a dedicated file purge, never alongside authored changes.
    pub(super) fn split(changes: &[Change]) -> Result<(&[Change], Vec<Self>), Error> {
        let invalid = || Error::conflict("invalid managed file transaction");
        let start = changes
            .iter()
            .position(|c| c.path.starts_with("files/") || c.path.starts_with("trash/files/"))
            .unwrap_or(changes.len());
        let (content, mut tail) = changes.split_at(start);
        let mut moves = Vec::new();
        let mut seen = BTreeSet::new();
        while let Some(first) = tail.first() {
            let key = first
                .before
                .as_ref()
                .or(first.after.as_ref())
                .ok_or_else(invalid)?;
            if !seen.insert(key) || !valid_digest(key) {
                return Err(invalid());
            }
            let movement = if first.before.is_none() {
                Self::Install(key.clone())
            } else if changes.len() == 1 {
                Self::Purge(key.clone())
            } else if first.path.starts_with("files/") {
                Self::Trash(key.clone())
            } else {
                Self::Restore(key.clone())
            };
            tail = tail
                .strip_prefix(movement.changes().as_slice())
                .ok_or_else(invalid)?;
            moves.push(movement);
        }
        if content.is_empty() && !matches!(&moves[..], [Self::Restore(_) | Self::Purge(_)]) {
            return Err(invalid());
        }
        Ok((content, moves))
    }

    pub(super) fn open<'a>(
        &'a self,
        root: &Directory,
        journal: &Directory,
        create: bool,
    ) -> Result<ManagedSlot<'a>, Error> {
        let key = self.key();
        if !valid_digest(key) {
            return Err(Error::conflict("invalid managed digest"));
        }
        let trash = || root.child("trash")?.child("files");
        let (from, to) = match self {
            Self::Install(_) => (
                journal.child(".")?,
                if create {
                    root.ensure_child("files")?
                } else {
                    root.child("files")?
                },
            ),
            Self::Trash(_) => (
                root.child("files")?,
                if create {
                    root.ensure_child("trash")?.ensure_child("files")?
                } else {
                    trash()?
                },
            ),
            Self::Restore(_) => (
                trash()?,
                if create {
                    root.ensure_child("files")?
                } else {
                    root.child("files")?
                },
            ),
            Self::Purge(_) => (trash()?, journal.child(".")?),
        };
        if from.identity()? == to.identity()? {
            return Err(Error::conflict("aliased managed directories"));
        }
        Ok(ManagedSlot {
            from,
            to,
            key,
            purge: matches!(self, Self::Purge(_)),
        })
    }
}

pub(super) struct ManagedSlot<'a> {
    from: Directory,
    to: Directory,
    key: &'a str,
    purge: bool,
}

impl ManagedSlot<'_> {
    fn conflict(&self) -> Error {
        Error::conflict(format!(
            "missing, duplicated or damaged managed attachment {}. Compare {} and {}",
            self.key,
            self.from.path.display(),
            self.to.path.display()
        ))
    }

    pub(super) fn inspect(&self, committed: bool) -> Result<bool, Error> {
        let (dir, moved) = match (
            self.from.exists(self.key.as_ref())?,
            self.to.exists(self.key.as_ref())?,
        ) {
            // The marker follows a synced move into the journal. A new
            // object at the old name is outside the reviewed purge.
            (true, false) if self.purge && committed => return Err(self.conflict()),
            (true, false) => (&self.from, false),
            (false, true) => (&self.to, true),
            (false, false) if self.purge && committed => return Ok(true),
            _ => return Err(self.conflict()),
        };
        if dir.file_checksum(self.key)? != self.key {
            return Err(self.conflict());
        }
        Ok(moved)
    }

    pub(super) fn select(&self, after: bool, committed: bool) -> Result<(), Error> {
        let moved = self.inspect(committed)?;
        if moved != after {
            let (from, to) = if after {
                (&self.from, &self.to)
            } else {
                (&self.to, &self.from)
            };
            from.move_to(self.key, to, self.key)?;
            #[cfg(test)]
            super::crash_tests::barrier("managed-moved");
        } else {
            self.from.sync()?;
            self.to.sync()?;
        }
        self.verify(after, committed)
    }

    pub(super) fn verify(&self, after: bool, committed: bool) -> Result<(), Error> {
        if self.inspect(committed)? != after {
            return Err(self.conflict());
        }
        Ok(())
    }

    pub(super) fn reclaim(&self) -> Result<(), Error> {
        if self.purge {
            self.verify(true, true)?;
            if self.to.exists(self.key.as_ref())? {
                self.to.remove(self.key, false)?;
            }
            self.to.sync()?;
        }
        Ok(())
    }
}
