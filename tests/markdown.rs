use mnemode::markdown::{
    Alignment, Callout, DiagnosticKind, Markdown, NativeTarget, NodeKind, PatchError, Position,
    SourceEdit, SourceMap, TaskKind,
};

const SOURCE: &str = include_str!("fixtures/structure.md");

#[test]
fn fenced_html_and_indented_examples_stay_out_of_outline_and_tasks() {
    let parsed = Markdown::parse(SOURCE);
    let titles: Vec<_> = parsed
        .headings
        .iter()
        .map(|heading| &SOURCE[heading.title.clone()])
        .collect();
    assert_eq!(
        titles,
        ["TODO Повтор", "Дочерний", "TODO Повтор", "DONE Финал"]
    );
    assert_eq!(parsed.headings[1].parent_section, Some(0));
    let first = parsed.headings[0].section.clone().unwrap();
    let child = parsed.headings[1].section.clone().unwrap();
    let next = parsed.headings[2].section.clone().unwrap();
    assert!(SOURCE[first.clone()].starts_with("  ## TODO Повтор {#a123} ###\n"));
    assert!(SOURCE[child.clone()].starts_with("### Дочерний\n"));
    assert_eq!(first.end, next.start);
    assert_eq!(child.end, next.start);
    assert_eq!(
        parsed.headings[3].section.as_ref().unwrap().end,
        SOURCE.len()
    );
    assert_eq!(
        &SOURCE[parsed.headings[3].marker.clone()],
        "-----------------"
    );
    for (heading, id) in
        parsed
            .headings
            .iter()
            .zip([Some("a123"), None, Some("b123"), Some("b123")])
    {
        assert_eq!(heading.anchor.as_ref().map(|anchor| anchor.id.as_str()), id);
    }
    let tasks: Vec<_> = parsed
        .tasks
        .iter()
        .map(|task| (&SOURCE[task.marker.clone()], task.completed))
        .collect();
    assert_eq!(
        tasks,
        [
            ("TODO", false),
            ("X", true),
            (" ", false),
            ("TODO", false),
            ("DONE", true)
        ]
    );
    assert!(matches!(parsed.tasks[1].kind, TaskKind::Standalone { item }
        if SOURCE[parsed.nodes[item].span.clone()].starts_with("- [X] TODO Сделано")));

    let checkboxes = parsed
        .nodes
        .iter()
        .filter(|node| matches!(node.kind, NodeKind::Checkbox(_)))
        .count();
    assert_eq!(checkboxes, 4);
    let code: Vec<_> = parsed
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::CodeBlock { info } => Some((info.as_deref(), &SOURCE[node.span.clone()])),
            _ => None,
        })
        .collect();
    assert_eq!(code.len(), 2);
    assert_eq!(code[0].0, Some("markdown"));
    assert!(code[0].1.contains("## TODO Только пример"));
    assert_eq!(code[1].0, None);
    assert!(code[1].1.contains("## TODO В отступе"));
}

#[test]
fn links_highlights_callouts_tables_and_footnotes_have_exact_spans() {
    let parsed = Markdown::parse(SOURCE);
    let links: Vec<_> = parsed
        .native_links
        .iter()
        .map(|link| &SOURCE[link.span.clone()])
        .collect();
    assert_eq!(
        links,
        [
            r"[[a7f3k9m2:Тема\|метка]]",
            r"[[a7f3k9m2|a\|b\]c]]",
            "[[a7f3k9m2#b2d8:Законы]]",
            "[[?a7f3k9m2]]",
            r"[[C\#]]",
            "[[reference]]",
            "[[a7f3k9m2|**plain**]]",
        ]
    );
    let raw = &parsed.native_links[1];
    let label = raw.label.as_ref().unwrap();
    assert!(label.fixed);
    assert_eq!(label.text, "a|b]c");
    assert_eq!(&SOURCE[label.span.clone()], r"a\|b\]c");
    let section = &parsed.native_links[2];
    assert_eq!(&SOURCE[section.target_span.clone()], "a7f3k9m2#b2d8");
    assert_eq!(
        section.target,
        NativeTarget::Note {
            id: "a7f3k9m2".into(),
            anchor: Some("b2d8".into())
        }
    );
    assert!(!section.label.as_ref().unwrap().fixed);
    assert_eq!(
        parsed.native_links[3].target,
        NativeTarget::Topic("a7f3k9m2".into())
    );
    assert_eq!(
        parsed.native_links[4].target,
        NativeTarget::Topic("C#".into())
    );
    assert_eq!(
        parsed.native_links[6].label.as_ref().unwrap().text,
        "**plain**"
    );

    assert_eq!(parsed.highlights.len(), 1);
    let highlight = &parsed.highlights[0];
    assert_eq!(&SOURCE[highlight.span.clone()], "==важный *текст*==");
    assert_eq!(&SOURCE[highlight.content.clone()], "важный *текст*");
    assert!(
        parsed
            .nodes
            .iter()
            .any(|node| matches!(node.kind, NodeKind::Quote(Some(Callout::Note))))
    );
    assert!(
        parsed
            .nodes
            .iter()
            .any(|node| matches!(&node.kind, NodeKind::Table(alignments)
        if alignments == &[Alignment::Left, Alignment::Right]))
    );
    assert!(parsed.nodes.iter().any(
        |node| matches!(&node.kind, NodeKind::Link { destination, reference, .. }
        if destination == "https://example.test/reference" && reference == "ref")
    ));
    assert_eq!(parsed.reference_definitions.len(), 2);
    assert_eq!(
        &SOURCE[parsed.reference_definitions[0].span.clone()].trim_end(),
        &"[ref]: https://example.test/reference"
    );
    let [footnote] = parsed.footnotes.as_slice() else {
        panic!("expected one footnote")
    };
    assert!(
        SOURCE[parsed.nodes[footnote.definition].span.clone()].starts_with("[^source]: Источник.")
    );
    assert_eq!(footnote.references.len(), 1);
    assert_eq!(
        &SOURCE[parsed.nodes[footnote.references[0]].span.clone()],
        "[^source]"
    );
    for (index, node) in parsed.nodes.iter().enumerate() {
        assert!(SOURCE.get(node.span.clone()).is_some());
        if let Some(parent) = node.parent {
            assert!(parent < index);
            let outer = &parsed.nodes[parent].span;
            assert!(outer.start <= node.span.start && node.span.end <= outer.end);
        }
    }
}

#[test]
fn unsupported_constructs_are_reported_and_round_trip() {
    let parsed = Markdown::parse(SOURCE);
    let diagnostics: Vec<_> = parsed
        .diagnostics
        .iter()
        .map(|diagnostic| (&diagnostic.kind, &SOURCE[diagnostic.span.clone()]))
        .collect();
    for (kind, raw) in [
        (
            DiagnosticKind::LiteralHtml,
            "<span data-label=\"[[inline HTML]]\">",
        ),
        (DiagnosticKind::UnsupportedCallout, "[!CUSTOM]"),
        (DiagnosticKind::UnsupportedDirective, ":::custom attributes"),
        (DiagnosticKind::DuplicateAnchor, "{#b123}"),
        (DiagnosticKind::MalformedNativeLink, "[[a7f3k9m2#no]]"),
        (
            DiagnosticKind::MalformedNativeLink,
            "[[outer [[inner]] tail]]",
        ),
        (DiagnosticKind::MalformedNativeLink, "[[unfinished"),
    ] {
        assert!(diagnostics.contains(&(&kind, raw)), "{diagnostics:?}");
    }
    assert!(
        parsed
            .nodes
            .iter()
            .any(|node| matches!(node.kind, NodeKind::HtmlBlock)
                && SOURCE[node.span.clone()].contains("## TODO В HTML"))
    );
    assert_eq!(
        SourceMap::new(SOURCE).apply(&[]).unwrap().as_bytes(),
        SOURCE.as_bytes()
    );
}

#[test]
fn cyrillic_edit_and_noop_use_original_bytes() {
    let source = SOURCE.replace('\n', "\r\n");
    let parsed = Markdown::parse(&source);
    let span = parsed.headings[0].title.clone();
    let map = SourceMap::new(&source);
    let position = map.position(span.start).unwrap();
    assert_eq!(position, Position { line: 2, column: 5 });
    assert_eq!(map.offset(position), Some(span.start));
    assert_eq!(map.apply(&[]).unwrap().as_bytes(), source.as_bytes());

    let start = span.start + "TODO ".len();
    let edited = map
        .apply(&[SourceEdit {
            span: start..span.end,
            expected: "Повтор",
            replacement: "Проверка",
        }])
        .unwrap();
    assert_eq!(edited, source.replacen("TODO Повтор", "TODO Проверка", 1));
    let reparsed = Markdown::parse(&edited);
    assert_eq!(&edited[reparsed.headings[0].title.clone()], "TODO Проверка");
    assert_eq!(&edited[reparsed.headings[2].title.clone()], "TODO Повтор");
}

#[test]
fn position_and_patch_checks_reject_interior_and_stale_bytes() {
    let source = "\u{feff}ёe\u{301}\t中\r\nА\rБ\n";
    let map = SourceMap::new(source);
    let crlf = source.find("\r\n").unwrap();
    assert_eq!(map.position(crlf), Some(Position { line: 0, column: 6 }));
    assert_eq!(map.position(crlf + 1), None);
    assert_eq!(map.position(4), None);
    assert_eq!(
        map.position(source.len()),
        Some(Position { line: 3, column: 0 })
    );
    for (offset, _) in source
        .char_indices()
        .filter(|(offset, _)| *offset != crlf + 1)
    {
        assert_eq!(map.offset(map.position(offset).unwrap()), Some(offset));
    }
    assert_eq!(map.offset(Position { line: 1, column: 2 }), None);
    let patch = |span, expected| SourceEdit {
        span,
        expected,
        replacement: "Я",
    };
    assert_eq!(
        map.apply(&[patch(4..5, "")]),
        Err(PatchError::InvalidRange(4..5))
    );
    assert_eq!(
        map.apply(&[patch(crlf + 1..crlf + 1, "")]),
        Err(PatchError::InvalidRange(crlf + 1..crlf + 1))
    );
    assert_eq!(
        map.apply(&[patch(3..5, "а")]),
        Err(PatchError::ChangedSource(3..5))
    );
    assert_eq!(
        map.apply(&[patch(3..5, "ё"), patch(3..6, "ёe")]),
        Err(PatchError::OverlappingEdits(3..6))
    );
    assert_eq!(
        map.apply(&[patch(5..6, "e"), patch(3..5, "ё")]).unwrap(),
        "\u{feff}ЯЯ\u{301}\t中\r\nА\rБ\n"
    );
}

#[test]
fn contained_headings_and_footnote_case_remain_navigable() {
    let body = concat!(
        "# Глава\r\n\r\n> TODO Цитата {#q123}\r\n> -----\r\n\r\n",
        "- [ ]\r\n  TODO Перенос\r\n\r\n",
        "See [^Ref] and [^REF].\r\n\r\n[^ref]: Примечание.\r\n",
    );
    let parsed = Markdown::parse(body);
    assert_eq!(parsed.headings.len(), 2);
    assert_eq!(parsed.headings[0].section, Some(0..body.len()));
    assert_eq!(parsed.headings[1].section, None);
    assert_eq!(&body[parsed.headings[1].marker.clone()], "-----");
    assert_eq!(&body[parsed.headings[1].title.clone()], "TODO Цитата");
    assert_eq!(parsed.tasks.len(), 2);
    assert_eq!(parsed.footnotes[0].references.len(), 2);
}

#[test]
fn raw_code_and_markers_keep_indentation_escapes_and_line_endings() {
    let source = concat!(
        "   ```text extra  \r\n     пример  \r\n   ```  \r\n\r\n",
        "    отдельный блок  \r\n\r\n",
        "## TODOish \n## \\TODO escaped\n## `TODO` inline code\n## TODO\n",
        "## Секция \\{#e123}\n## Секция {#no}\n",
        r"[[a7f3k9m2|a\\|b]] \\[[even]] \[[odd]] ==выделено== \==literal==",
    );
    let parsed = Markdown::parse(source);
    let code: Vec<_> = parsed
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::CodeBlock { info } => Some((info.as_deref(), &source[node.span.clone()])),
            _ => None,
        })
        .collect();
    assert_eq!(
        code,
        [
            (
                Some("text extra"),
                "   ```text extra  \r\n     пример  \r\n   ```  \r\n"
            ),
            (None, "    отдельный блок  \r\n"),
        ]
    );
    assert_eq!(parsed.tasks.len(), 1);
    assert_eq!(parsed.native_links.len(), 1);
    assert_eq!(
        parsed.native_links[0].target,
        NativeTarget::Topic("even".into())
    );
    assert_eq!(parsed.highlights.len(), 1);
    assert!(
        parsed
            .headings
            .iter()
            .all(|heading| heading.anchor.is_none())
    );
    assert!(parsed.diagnostics.iter().any(|diagnostic| diagnostic.kind
        == DiagnosticKind::InvalidAnchor
        && &source[diagnostic.span.clone()] == "{#no}"));
}

#[test]
fn section_swap_uses_positions_and_keeps_unterminated_eof() {
    use mnemode::markdown::SectionChange;

    let first = "## Тема {#a123}\r\n\r\n### e\u{301}中 {#c123}\r\n\r\n";
    let last = "## Тема {#b123}\r\n\r\nВторая";
    let source = format!("До секций\r\n\r\n{first}{last}");
    let markdown = Markdown::parse(&source);
    let at = source.find("中").unwrap();
    assert_eq!(markdown.section_at(at, source.len()), Some(1));
    assert_eq!(markdown.sibling_section(0, true), Some(2));
    let edit = markdown
        .edit_section(&source, 0, SectionChange::Move { down: true })
        .unwrap();
    assert_eq!(
        edit.source,
        format!(
            "До секций\r\n\r\n{last}\r\n{}",
            first.strip_suffix("\r\n").unwrap()
        ),
    );
    assert!(edit.source[edit.relocate(at)..].starts_with("中 {#c123}"));
    let parsed = Markdown::parse(&edit.source);
    assert_eq!(parsed.headings[2].parent_section, Some(1));
    assert_eq!(parsed.headings[2].anchor.as_ref().unwrap().id, "c123");
}

#[test]
fn relevel_handles_setext_atx_and_literal_heading_text() {
    use mnemode::markdown::SectionChange;

    let source = "  Секция {#a123}  \r\n  --------\r\n\r\n> ### Цитата\r\n\r\n   #### Дочь {#b123} ####\r\n\r\n```md\r\n###### буквальный\r\n```\r\n\r\n## Сосед\r\n";
    let parsed = Markdown::parse(source);
    let edit = parsed
        .edit_section(source, 0, SectionChange::Depth { deeper: true })
        .unwrap();
    assert_eq!(
        edit.source,
        source
            .replace("  Секция {#a123}  \r\n  --------", "  ### Секция {#a123}  ")
            .replace("   #### Дочь", "   ##### Дочь"),
    );
    let at = source.find("екция").unwrap();
    assert!(edit.source[edit.relocate(at)..].starts_with("екция"));
    let start = source.find("Дочь").unwrap();
    assert!(edit.source[edit.relocate(start)..].starts_with("Дочь"));
    let source = "Много\nстрок {#a123}\n=======\n\nТело";
    let parsed = Markdown::parse(source);
    let edit = parsed
        .edit_section(source, 0, SectionChange::Depth { deeper: true })
        .unwrap();
    assert_eq!(edit.source, source.replace("=======", "-------"));
    assert!(
        Markdown::parse(&edit.source)
            .edit_section(&edit.source, 0, SectionChange::Depth { deeper: true })
            .is_err()
    );
}

#[test]
fn structural_edits_refuse_unsafe_depth_or_markdown_boundaries() {
    use mnemode::markdown::SectionChange;

    for (source, index, change, reason) in [
        (
            "# Корень\n\n###### Дочь\n",
            0,
            SectionChange::Depth { deeper: true },
            "Heading depth must stay between 1 and 6",
        ),
        (
            "# Корень\n",
            0,
            SectionChange::Depth { deeper: false },
            "Heading depth must stay between 1 and 6",
        ),
        (
            "# Корень\n\n## Дочь\n\n## Сосед\n",
            1,
            SectionChange::Depth { deeper: false },
            "Edit would change a section boundary",
        ),
        (
            "## Первый\n\n## Второй\n\n~~~md\n### Литерал\n",
            1,
            SectionChange::Move { down: false },
            "Edit would change a section boundary",
        ),
        (
            "## Первый\n\n[ссылка]: /one\n\n## Второй\n\n[ссылка]: /two\n",
            0,
            SectionChange::Move { down: true },
            "Move would change a Markdown reference definition",
        ),
        (
            "## Повтор {#a123}\n\n## Другой {#a123}\n",
            0,
            SectionChange::Move { down: true },
            "Resolve duplicate anchors in the affected sections first",
        ),
        (
            "> ## В цитате\n",
            0,
            SectionChange::Depth { deeper: false },
            "Choose a document section",
        ),
    ] {
        let parsed = Markdown::parse(source);
        assert_eq!(
            parsed.edit_section(source, index, change).err(),
            Some(reason)
        );
    }
}

#[test]
fn task_progress_owns_steps_and_counts_immediate_children() {
    let source = "## TODO Родитель\n\n- [x] Шаг\n\n### Context\n\n- [ ] Шаг\n\n\
                  ### DONE Child\n\n- [ ] Child step\n\n#### TODO Grandchild\n\n\
                  - [ ] TODO List child\n  - [x] Nested step\n\n\
                  ```md\n- [ ] Literal\n```\n\n## Peer\n\n- [ ] Outside\n";
    let parsed = mnemode::markdown::Markdown::parse(source);
    let work = parsed.task_work();
    assert_eq!(work[0].progress.checklist.total, 2);
    assert_eq!(work[0].progress.checklist.done, 1);
    assert_eq!(work[0].progress.subtasks.total, 1);
    assert_eq!(work[0].progress.subtasks.done, 1);
    assert!(work[0].progress.unfinished);
    assert_eq!(work[1].progress.checklist.total, 1);
    assert_eq!(work[2].progress.subtasks.total, 1);
    assert_eq!(work[3].progress.checklist.done, 1);

    let checked = source.replacen("- [ ] Шаг", "- [x] Шаг", 1);
    let work = mnemode::markdown::Markdown::parse(&checked).task_work();
    assert_eq!(work[0].progress.checklist.done, 2);
    assert_eq!(work[0].progress.subtasks.done, 1);
    assert!(work[0].progress.unfinished);
}
