use super::*;

#[derive(Clone)]
pub(in crate::tui) enum Action {
    Edit,
    Tags,
    WithTag(String, String),
    Run(String, Option<String>),
    Save(String),
    EditSaved(String),
    Rename(String),
    Delete(String),
}

pub(super) enum Submit {
    Save(String),
    Rename(String),
    Delete(String),
}

pub(super) struct Input {
    query: String,
    saved: Option<String>,
    completion: Option<Completion>,
}

struct Completion {
    start: usize,
    options: Vec<(String, String)>,
    view: View,
}

impl Input {
    pub(super) fn render(&self, frame: &mut Frame, body: Rect) -> String {
        if let Some(completion) = &self.completion {
            completion.view.render(frame, body, true);
        } else {
            frame.render_widget(
                Line::from("Enter a phrase or filters. Tab shows completions."),
                body,
            );
        }
        let title = if self.saved.is_some() {
            "Edit saved query"
        } else {
            "Search library"
        };
        format!("{title}: {}", self.query)
    }
}

impl Workspace {
    pub(in crate::tui::workspace) fn search_dialog(
        &mut self,
        query: String,
        saved: Option<String>,
    ) {
        self.message.clear();
        self.set_dialog(Pane::Search(Input {
            query,
            saved,
            completion: None,
        }));
    }

    pub(in crate::tui::workspace) fn open_saved_search(&mut self, id: &str) {
        let result = self
            .saved_query(id)
            .and_then(|query| self.run_query(&query, Some(id)));
        self.knowledge_result(result);
    }

    pub(super) fn folder_tag_search(&mut self, path: &str) -> Result<(), Error> {
        self.tag_menu(format!("folder:{}", quote_path(path)))
    }

    pub(in crate::tui::workspace) fn run_tag_search(&mut self, tag: &str) {
        let result = self.run_query(&format!("#{}", quote(tag)), None);
        self.knowledge_result(result);
    }

    fn saved_query(&self, id: &str) -> Result<String, Error> {
        self.library()
            .saved_searches()?
            .into_iter()
            .find(|saved| saved.id == id)
            .map(|saved| saved.query)
            .ok_or_else(|| invalid("Saved search is unavailable."))
    }

    pub(super) fn refresh_saved_results(&self, id: &str) -> Result<View, Error> {
        let query = self.saved_query(id)?;
        let result = self.library().search(&query, Default::default())?;
        Ok(views::search(
            "Saved search",
            query,
            Some(id.into()),
            result,
        ))
    }

    fn run_query(&mut self, query: &str, saved: Option<&str>) -> Result<(), Error> {
        if !self.flush() {
            return Ok(());
        }
        let result = self.library().search(query, Default::default())?;
        self.show_search_results(query, saved, result);
        Ok(())
    }

    fn edit_saved_query(&mut self, id: &str, query: &str) -> Result<(), Error> {
        let result = index::find(self.library().path(), query, Default::default())?;
        self.library().edit_search(id, query)?;
        self.show_search_results(query, Some(id), result);
        Ok(())
    }

    fn show_search_results(&mut self, query: &str, saved: Option<&str>, result: index::FindResult) {
        let title = if saved.is_some() {
            "Saved search"
        } else {
            query
        };
        self.open_content(Content::View(views::search(
            title,
            query.into(),
            saved.map(str::to_owned),
            result,
        )));
    }

    pub(super) fn search_options(&mut self) -> Result<(), Error> {
        let Content::View(view) = &self.active().content else {
            return Err(invalid(
                "Open search results or select a saved search first.",
            ));
        };
        let (query, saved) = match &view.context {
            ViewContext::Search { query, saved } => (query.clone(), saved.clone()),
            ViewContext::Library(views::Command::Saved) => {
                let Some(Target::Saved(id)) = self.selected_target() else {
                    return Err(invalid("Select a saved search first."));
                };
                (self.saved_query(&id)?, Some(id))
            }
            _ => {
                return Err(invalid(
                    "Open search results or select a saved search first.",
                ));
            }
        };
        let mut rows = vec![
            row("Run query again", Action::Run(query.clone(), saved.clone())),
            row("Edit search query", Action::Edit),
            row("Add tag filter", Action::Tags),
            row("Save query as…", Action::Save(query)),
        ];
        if let Some(id) = saved {
            rows.extend([
                row("Edit saved query", Action::EditSaved(id.clone())),
                row("Rename saved search", Action::Rename(id.clone())),
                row("Delete saved search", Action::Delete(id)),
            ]);
        }
        self.menu("Search options", rows);
        Ok(())
    }

    pub(super) fn search_action(&mut self, action: Action) -> Result<(), Error> {
        match action {
            Action::Run(query, saved) => {
                if let Some(id) = saved {
                    let current = self.saved_query(&id)?;
                    self.run_query(&current, Some(&id))?;
                } else {
                    self.run_query(&query, None)?;
                }
            }
            Action::Edit | Action::Tags => {
                let Content::View(view) = &self.active().content else {
                    unreachable!()
                };
                let query = match &view.context {
                    ViewContext::Search { query, .. } => query.clone(),
                    _ => match self.selected_target() {
                        Some(Target::Saved(id)) => self.saved_query(&id)?,
                        _ => return Err(invalid("Select a saved search first.")),
                    },
                };
                if matches!(action, Action::Tags) {
                    self.tag_menu(query)?;
                } else {
                    self.search_dialog(query, None);
                }
            }
            Action::WithTag(query, tag) => {
                self.run_query(&index::with_tag_filter(&query, &tag)?, None)?
            }
            Action::Save(query) => self.form(
                "Save search",
                [("Search name", String::new())],
                super::Submit::Search(Submit::Save(query)),
            ),
            Action::EditSaved(id) => self.search_dialog(self.saved_query(&id)?, Some(id)),
            Action::Rename(id) => {
                let name = self
                    .library()
                    .saved_searches()?
                    .into_iter()
                    .find(|search| search.id == id)
                    .ok_or_else(|| invalid("Saved search is unavailable."))?
                    .name;
                self.form(
                    "Rename saved search",
                    [("Search name", name)],
                    super::Submit::Search(Submit::Rename(id)),
                );
            }
            Action::Delete(id) => self.form(
                "Delete saved search",
                [("Type yes to confirm", String::new())],
                super::Submit::Search(Submit::Delete(id)),
            ),
        }
        Ok(())
    }

    pub(super) fn submit_search(&mut self, submit: &Submit, values: &[&str]) -> Result<(), Error> {
        let text = values[0];
        self.message = match submit {
            Submit::Save(query) => {
                self.library().save_search(text, query)?;
                "Saved query".into()
            }
            Submit::Rename(id) => {
                self.library().rename_search(id, text)?;
                "Renamed saved search".into()
            }
            Submit::Delete(id) => {
                if text != "yes" {
                    return Err(invalid(
                        "Type yes to delete this saved search, or Esc to cancel.",
                    ));
                }
                self.library().delete_search(id)?;
                "Deleted saved search".into()
            }
        };
        self.refresh_view();
        Ok(())
    }

    pub(super) fn handle_search(
        &mut self,
        input: &mut Input,
        event: Event,
        key: Option<KeyCode>,
    ) -> bool {
        if let Some(completion) = &mut input.completion {
            match key {
                Some(KeyCode::Enter) => {
                    if let Some((replacement, _)) = completion.options.get(completion.view.selected)
                    {
                        input.query.replace_range(completion.start.., replacement);
                    }
                    input.completion = None;
                    self.message.clear();
                    return false;
                }
                Some(KeyCode::Tab | KeyCode::Down) => {
                    completion.view.move_selection(KeyCode::Down);
                    return false;
                }
                Some(code) if move_key(code) => {
                    completion.view.move_selection(code);
                    return false;
                }
                _ => {}
            }
        }
        match key {
            Some(KeyCode::Tab) => match self.complete(&input.query) {
                Ok(completion) => input.completion = Some(completion),
                Err(error) => self.message = error.to_string(),
            },
            Some(KeyCode::Enter) => {
                let result = if let Some(id) = &input.saved {
                    self.edit_saved_query(id, &input.query)
                } else {
                    self.run_query(&input.query, None)
                };
                match result {
                    Ok(()) => return true,
                    Err(error) => self.message = error.to_string(),
                }
            }
            _ if edit_input(&mut input.query, &event) => {
                self.message.clear();
                input.completion = None;
            }
            _ => {}
        }
        false
    }

    fn complete(&self, query: &str) -> Result<Completion, Error> {
        let start = token_start(query);
        let token = &query[start..];
        let (sign, token) = token
            .strip_prefix('-')
            .map_or(("", token), |rest| ("-", rest));
        let (field, prefix) = token
            .strip_prefix('#')
            .map(|value| ("#", value))
            .or_else(|| {
                token
                    .split_once(':')
                    .map(|(field, value)| (&token[..field.len() + 1], value))
            })
            .unwrap_or(("", token));
        let prefix = prefix.trim_start_matches('"').to_lowercase();
        let values = match field.to_ascii_lowercase().as_str() {
            "#" | "tag:" => self.tag_completions(&query[..start])?,
            "folder:" => std::iter::once("/".to_owned())
                .chain(
                    self.library()
                        .tree(None)?
                        .into_iter()
                        .map(|folder| folder.path),
                )
                .map(|path| (path, None))
                .collect(),
            "has:" => index::has_predicates()
                .map(|name| (name.into(), None))
                .collect(),
            "task:" | "tasks:" => values(["open", "completed", "all"]),
            "is:" | "status:" => values([
                "active",
                "inbox",
                "overview",
                "bookmarked",
                "trashed",
                "template",
                "scratch",
            ]),
            "bookmark:" | "bookmarked:" => values(["true", "false"]),
            "" => {
                let mut fields = values([
                    "folder:",
                    "tag:",
                    "title:",
                    "alias:",
                    "id:",
                    "created:",
                    "modified:",
                    "has:",
                    "task:",
                    "attachment:",
                    "is:",
                    "bookmark:",
                    "related:",
                    "links-to:",
                    "linked-from:",
                    "references:",
                    "#",
                ]);
                fields.extend(
                    self.library()
                        .property_types()?
                        .into_keys()
                        .map(|name| (format!("prop.{}:", quote(&name)), None)),
                );
                fields
            }
            _ => Vec::new(),
        };
        let options: Vec<_> = values
            .into_iter()
            .filter(|(value, _)| value.to_lowercase().starts_with(&prefix))
            .map(|(value, count)| {
                let display = match count {
                    Some(count) => format!("{field}{value}  ({count})"),
                    None => format!("{field}{value}"),
                };
                let replacement = if field.is_empty() {
                    format!("{sign}{value}")
                } else {
                    let value = if field.eq_ignore_ascii_case("folder:") {
                        quote_path(&value)
                    } else {
                        quote(&value)
                    };
                    format!("{sign}{field}{value} ")
                };
                (replacement, display)
            })
            .collect();
        let view = View::new(
            "Completions",
            options.iter().map(|(_, label)| Row::text(label)).collect(),
        );
        Ok(Completion {
            start,
            options,
            view,
        })
    }

    fn tag_menu(&mut self, query: String) -> Result<(), Error> {
        let rows = self
            .tag_completions(&query)?
            .into_iter()
            .map(|(tag, count)| {
                Row::knowledge(
                    format!("#{tag}  ({})", count.expect("tag facet count")),
                    super::Action::Search(Action::WithTag(query.clone(), tag)),
                )
            })
            .collect();
        self.menu("Tag filters", rows);
        Ok(())
    }

    fn tag_completions(&self, base: &str) -> Result<Vec<(String, Option<usize>)>, Error> {
        let base = base.trim_end();
        let base = base.strip_suffix(" AND").unwrap_or(base).trim();
        let facets = if base.is_empty() {
            index::refresh(self.library().path())?.facets
        } else {
            index::find(self.library().path(), base, Default::default())?.facets
        };
        Ok(facets
            .into_iter()
            .map(|facet| (facet.tag, Some(facet.count)))
            .collect())
    }
}

fn row(label: &str, action: Action) -> Row {
    Row::knowledge(label, super::Action::Search(action))
}

fn values<const N: usize>(items: [&str; N]) -> Vec<(String, Option<usize>)> {
    items
        .into_iter()
        .map(|value| (value.into(), None))
        .collect()
}

pub(super) fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn quote_path(path: &str) -> String {
    format!("\"{}\"", path.replace('"', "\\\""))
}

fn token_start(query: &str) -> usize {
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    for (offset, ch) in query.char_indices() {
        if escaped {
            escaped = false;
        } else if quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch.is_whitespace() {
            start = offset + ch.len_utf8();
        }
    }
    start
}
