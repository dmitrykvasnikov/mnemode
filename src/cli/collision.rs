use super::{Failure, diagnostic, escape_controls};
use mnemode::{AppliedTransfer, Error, MergeChoices, MergePreview, MergeSide, TitleCollision};
use std::io::{self, IsTerminal, Write};

pub(super) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal()
}

/// EOF and an empty response cancel. Input remains in the caller's request.
fn ask(label: &str) -> Result<String, Failure> {
    let mut stderr = io::stderr().lock();
    write!(stderr, "{label} ")?;
    stderr.flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    Ok(line)
}

pub(super) fn resolve(
    mut collision: Box<TitleCollision>,
    mut retry: impl FnMut(&str) -> Result<String, Error>,
    mut preview: impl FnMut(&TitleCollision, &MergeChoices) -> Result<MergePreview, Error>,
    mut apply: impl FnMut(&TitleCollision, &MergeChoices, &str) -> Result<AppliedTransfer, Error>,
) -> Result<String, Failure> {
    loop {
        diagnostic(&collision.to_string());
        let prompt = if collision.can_merge {
            "[r] Different title  [m] Review merge  [c] Cancel"
        } else {
            "[r] Different title  [c] Cancel"
        };
        match ask(prompt)?.trim() {
            "r" => {
                let title = ask("New title (empty returns to choices):")?;
                if !title.trim().is_empty() {
                    match retry(&title) {
                        Ok(id) => return Ok(id),
                        Err(Error::TitleCollision(next)) => collision = next,
                        Err(error @ Error::Invalid { .. }) => diagnostic(&error.to_string()),
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            "m" if collision.can_merge => {
                if let Some(id) = review(&collision, &mut preview, &mut apply)? {
                    return Ok(id);
                }
            }
            "" | "c" => return Err(Error::TitleCollision(collision).into()),
            _ => {}
        }
    }
}

fn review(
    collision: &TitleCollision,
    preview: &mut impl FnMut(&TitleCollision, &MergeChoices) -> Result<MergePreview, Error>,
    apply: &mut impl FnMut(&TitleCollision, &MergeChoices, &str) -> Result<AppliedTransfer, Error>,
) -> Result<Option<String>, Failure> {
    let mut choices = MergeChoices::default();
    loop {
        let plan = match preview(collision, &choices) {
            Ok(plan) if plan.destination.digest == collision.digest => plan,
            Ok(_) => {
                diagnostic(
                    "The existing note changed. Choose a different title or restart the review.",
                );
                return Ok(None);
            }
            Err(error) => {
                diagnostic(&error.to_string());
                return Ok(None);
            }
        };
        if let Some(field) = plan.conflicts.iter().find(|field| field.choice.is_none()) {
            diagnostic(&format!(
                "{} conflicts. Source: {}. Destination: {}.",
                field.field, field.source, field.destination
            ));
            let side = match ask("[s] Use source  [d] Use destination  [c] Back")?.trim() {
                "s" => MergeSide::Source,
                "d" => MergeSide::Destination,
                "" | "c" => return Ok(None),
                _ => continue,
            };
            choices.fields.insert(field.field.clone(), side);
            continue;
        }
        let source = if plan.source.id.is_empty() {
            format!(
                "Proposed note · {} / {}",
                plan.source.folder_path, plan.source.title
            )
        } else {
            format!(
                "Source → Trash · {} / {} [{}]",
                plan.source.folder_path, plan.source.title, plan.source.id
            )
        };
        let report = format!(
            "{source}\nKeep destination · {} / {} [{}]",
            plan.destination.folder_path, plan.destination.title, plan.destination.id,
        );
        eprintln!("{}", escape_controls(&report, true));
        for field in &plan.conflicts {
            diagnostic(&format!(
                "{} · {:?} selected",
                field.field,
                field.choice.expect("reviewed field")
            ));
        }
        for change in &plan.companion_changes {
            diagnostic(change);
        }
        for (old, new) in &plan.anchors {
            diagnostic(&format!("Anchor #{old} → #{new}"));
        }
        for (id, count) in &plan.inline_referrers {
            diagnostic(&format!("Redirect {count} link(s) in {id}"));
        }
        for (id, fields) in &plan.metadata_referrers {
            diagnostic(&format!("Redirect {} in {id}", fields.join(", ")));
        }
        eprintln!("{}", escape_controls(&plan.markdown, true));
        if ask("Type merge to apply the reviewed merge (Enter goes back):")?.trim() != "merge" {
            return Ok(None);
        }
        match apply(collision, &choices, &plan.expected) {
            Ok(saved) => {
                diagnostic(&format!(
                    "Merge saved. Undo with history undo {}",
                    saved.operation
                ));
                return Ok(Some(saved.destination));
            }
            Err(error) => {
                diagnostic(&error.to_string());
                return Ok(None);
            }
        }
    }
}
