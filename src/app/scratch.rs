use super::{Library, Note};
use crate::{
    Error,
    domain::checksum,
    local::{
        read_choice,
        scratch::{self, Conversion, LockedScratch},
        write_choice,
    },
};

impl Library {
    pub fn read_scratch(&self) -> Result<String, Error> {
        scratch::read(self.path(), self.id())
    }

    pub fn save_scratch(&self, expected: &str, body: &str) -> Result<(), Error> {
        LockedScratch::open(self.path(), self.id(), expected)?.save(body)
    }

    /// Keep a durable intent before publishing the note. An explicit retry
    /// checks its identity and payload before clearing the same Scratch version.
    pub fn convert_scratch(&self, body: &str, title: &str) -> Result<Note, Error> {
        if body.trim().is_empty() {
            return Err(Error::invalid(None, "Scratch is empty"));
        }
        let scratch = LockedScratch::open(self.path(), self.id(), body)?;
        let digest = checksum(body.as_bytes());
        let pending = scratch.conversion()?;
        if let Some(record) = &pending {
            match self.read_note(&record.id) {
                Ok(note)
                    if note.title() == record.title
                        && checksum(note.body().as_bytes()) == record.digest =>
                {
                    if digest == record.digest {
                        scratch.save("")?;
                        scratch.retire_conversion()?;
                        return Ok(note);
                    }
                    // A previous conversion committed. Keep newer Scratch text.
                    scratch.retire_conversion()?;
                    return Err(Error::conflict(format!(
                        "Earlier Scratch conversion saved as {}. Current Scratch kept. Run Convert again.",
                        note.id()
                    )));
                }
                Ok(_) => {
                    return Err(Error::conflict(format!(
                        "Scratch conversion target {} changed. Compare the note and Scratch.",
                        record.id
                    )));
                }
                Err(Error::Missing { .. }) if record.digest == digest && record.title == title => {}
                Err(Error::Missing { .. }) => {
                    return Err(Error::conflict(format!(
                        "Pending conversion to {:?} ({}). Retry with its original title and Scratch text.",
                        record.title, record.id
                    )));
                }
                Err(error) => return Err(error),
            }
        }
        let note = self.create_note_checked(
            title,
            None,
            body,
            pending.as_ref().map(|record| record.id.as_str()),
            |id| {
                if pending.is_none() {
                    scratch.prepare(&Conversion {
                        format: 1,
                        id: id.into(),
                        title: title.into(),
                        digest,
                    })?;
                }
                Ok(())
            },
        )?;
        scratch.save("")?;
        scratch.retire_conversion()?;
        Ok(note)
    }

    pub fn terminal_tabs(&self) -> Result<bool, Error> {
        Ok(read_choice(self.path(), self.id(), "terminal-tabs")?.unwrap_or(false))
    }

    pub fn set_terminal_tabs(&self, visible: bool) -> Result<(), Error> {
        write_choice(self.path(), self.id(), "terminal-tabs", visible)
    }
}
