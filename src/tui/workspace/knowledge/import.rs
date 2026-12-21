use super::*;
use mnemode::ImportOptions;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(in crate::tui) struct Reviewed {
    path: PathBuf,
    options: ImportOptions,
    expected: String,
}

impl Workspace {
    pub(super) fn import_form(&mut self) {
        self.form(
            "Import Markdown",
            [
                ("Source file or directory", String::new()),
                (
                    "Include paths (one or JSON array, blank for all)",
                    String::new(),
                ),
                (
                    "Asset paths (one or JSON array, blank for none)",
                    String::new(),
                ),
                (
                    "Rename colliding titles (yes or blank to skip)",
                    String::new(),
                ),
            ],
            Submit::Import,
        );
    }

    pub(super) fn submit_import(&mut self, values: &[&str]) -> Result<(), Error> {
        let rename_collisions = match values[3].trim() {
            "yes" => true,
            "" => false,
            _ => {
                return Err(invalid(
                    "Type yes to rename title collisions or leave blank to skip.",
                ));
            }
        };
        if values[0].is_empty() {
            return Err(invalid("Enter the source file or directory."));
        }
        let options = ImportOptions {
            notes: paths(values[1])?,
            assets: paths(values[2])?,
            rename_collisions,
        };
        let preview = self
            .library()
            .preview_import(Path::new(values[0]), &options)?;
        let count = preview
            .notes
            .iter()
            .filter(|n| n.destination.is_some())
            .count();
        let can_apply = count > 0 || !preview.folders.is_empty();
        let mut rows = vec![Row::text(format!("Review {count} note(s). Esc cancels."))];
        rows.extend(
            preview
                .folders
                .into_iter()
                .map(|name| Row::text(format!("Create folder · {name}"))),
        );
        for note in preview.notes {
            rows.push(Row::text(format!("{} · {}", note.source, note.detail)));
            if let Some(destination) = note.destination {
                rows.push(Row::text(format!(
                    "  → {} / {} [{}]",
                    destination.folder, destination.title, destination.id
                )));
                rows.push(Row::text(format!("  {}", destination.path)));
            }
        }
        rows.extend(preview.details.into_iter().map(Row::text));
        if can_apply {
            rows.push(Row::knowledge(
                format!("Apply reviewed import · {count} note(s)"),
                Action::Import(Rc::new(Reviewed {
                    path: preview.source,
                    options,
                    expected: preview.expected,
                })),
            ));
        }
        self.menu("Markdown import preview", rows);
        Ok(())
    }

    pub(super) fn confirm_import(&mut self, reviewed: &Reviewed) -> Result<(), Error> {
        let result =
            self.library()
                .apply_import(&reviewed.path, &reviewed.options, &reviewed.expected)?;
        self.refresh_view();
        self.message = format!(
            "Imported {} note(s), installed {} new asset(s)",
            result.notes, result.installed_assets
        );
        Ok(())
    }
}

pub(super) fn paths(field: &str) -> Result<BTreeSet<String>, Error> {
    if field.is_empty() {
        Ok(BTreeSet::new())
    } else if field.trim_start().starts_with('[') {
        serde_json::from_str(field)
            .map_err(|error| invalid(format!("Enter a JSON array of paths. {error}")))
    } else {
        Ok([field.to_owned()].into())
    }
}
