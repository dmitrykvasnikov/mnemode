use super::*;
use mnemode::ExportOptions;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

pub(in crate::tui) struct Reviewed {
    path: PathBuf,
    options: ExportOptions,
    expected: String,
}

impl Workspace {
    pub(super) fn export_form(&mut self) {
        let selection = match self.selected_target() {
            Some(Target::Folder(folder)) => format!("folder:{folder}"),
            Some(Target::Note(id)) => id,
            _ => match &self.active().content {
                Content::Note(note) => note.base.id().to_owned(),
                _ => String::new(),
            },
        };
        self.form(
            "Export Markdown from saved notes",
            [
                ("New export directory", String::new()),
                (
                    "Note IDs, JSON array, folder:/Path, or blank for all",
                    selection,
                ),
                ("Mode (original or portable)", "portable".into()),
                (
                    "Asset digests, JSON array, none, or blank for all",
                    String::new(),
                ),
            ],
            Submit::Export,
        );
    }

    pub(super) fn submit_export(&mut self, values: &[&str]) -> Result<(), Error> {
        if values[0].is_empty() {
            return Err(invalid("Enter a new export directory."));
        }
        let portable = match values[2].trim() {
            "portable" => true,
            "original" => false,
            _ => return Err(invalid("Enter original or portable.")),
        };
        let mut options = ExportOptions {
            portable,
            ..ExportOptions::default()
        };
        if let Some(folder) = values[1].strip_prefix("folder:") {
            options.folder = Some(folder.into());
        } else {
            options.notes = import::paths(values[1])?;
        }
        if values[3].trim() == "none" {
            options.no_assets = true;
        } else {
            options.assets = import::paths(values[3])?;
        }
        let preview = self
            .library()
            .preview_export(Path::new(values[0]), &options)?;
        let manifest = preview.manifest;
        let mut rows = vec![Row::text(format!(
            "Destination · {:?}",
            preview.destination
        ))];
        rows.extend(
            manifest
                .folders
                .into_iter()
                .map(|folder| Row::text(format!("Folder → {}", folder.path))),
        );
        rows.extend(
            manifest
                .notes
                .into_iter()
                .map(|note| Row::text(format!("{} → {}", note.id, note.path))),
        );
        rows.extend(
            manifest
                .assets
                .into_iter()
                .map(|asset| Row::text(format!("Managed file → {}", asset.path))),
        );
        rows.extend(manifest.details.into_iter().map(Row::text));
        rows.push(Row::knowledge(
            "Write reviewed export",
            Action::Export(Rc::new(Reviewed {
                path: preview.destination,
                options,
                expected: preview.expected,
            })),
        ));
        self.menu("Markdown export preview", rows);
        Ok(())
    }

    pub(super) fn confirm_export(&mut self, reviewed: &Reviewed) -> Result<(), Error> {
        let preview =
            self.library()
                .apply_export(&reviewed.path, &reviewed.options, &reviewed.expected)?;
        self.message = format!(
            "Exported {} note(s) and {} managed file(s)",
            preview.manifest.notes.len(),
            preview.manifest.assets.len()
        );
        Ok(())
    }
}
