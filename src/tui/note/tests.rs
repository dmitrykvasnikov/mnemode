use mnemode::markdown::Markdown;
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};

use super::{
    View,
    buffer::Cursor,
    layout::{Display, Layout},
    markup::{Decoration, Labels},
};

const FIXTURE: &str = include_str!("../../../tests/fixtures/editor.md");

fn render(source: &str, view: View, color: bool, width: u16) -> Buffer {
    let markup = Markdown::parse(source);
    let decoration = Decoration::new(source, &markup, &Labels::default(), view);
    let layout = Layout::new(source, &decoration, usize::from(width));
    let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
    terminal
        .draw(|frame| {
            layout.render(
                frame,
                frame.area(),
                &mut 0,
                Display {
                    cursor: Cursor::default(),
                    matches: &[],
                    focused: true,
                    color,
                },
            );
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

#[test]
fn read_view_styles_code_and_labels_callouts_in_monochrome() {
    let colored = render(FIXTURE, View::Styled, true, 80);
    let mono = render(FIXTURE, View::Read, false, 80);
    let line = |text| {
        u16::try_from(
            FIXTURE
                .lines()
                .position(|line| line.starts_with(text))
                .unwrap(),
        )
        .unwrap()
    };
    let code = line("  let");
    let callout = line("> [!");
    let html = line("<div");
    assert_eq!(colored[(2, code)].symbol(), "l");
    assert_eq!(colored[(2, code)].fg, Color::Cyan);
    assert_eq!(mono[(2, code)].fg, Color::Reset);
    assert!(mono[(2, code)].modifier.contains(Modifier::BOLD));
    assert!(mono[(2, callout)].modifier.contains(Modifier::BOLD));
    assert_eq!(mono[(3, callout)].symbol(), "W");
    assert_eq!(mono[(0, html)].symbol(), "<");
    assert_eq!(colored[(0, 0)].symbol(), "#");
    assert_eq!(mono[(0, 0)].symbol(), "Р");
}

#[test]
fn wide_and_combining_glyphs_wrap_as_units() {
    let source = "e\u{301}中x";
    let screen = render(source, View::Raw, false, 2);
    let layout = Layout::new(source, &Decoration::default(), 2);
    assert_eq!(screen[(0, 0)].symbol(), "e\u{301}");
    assert_eq!(screen[(0, 1)].symbol(), "中");
    assert_eq!(screen[(0, 2)].symbol(), "x");
    assert_eq!(layout.step(0, true), 3);
    assert_eq!(layout.step(3, true), 6);
    assert_eq!(layout.step(6, false), 3);
}

#[test]
fn copying_code_reconstructs_mixed_line_endings() {
    let source = "```rust\r\n  let строка = \"中\"; \r\n\t// пример\n\r\n```\r\n\r\n";
    let parsed = Markdown::parse(source);
    let code = super::markup::code_at(&parsed, source, source.find("let").unwrap()).unwrap();
    assert_eq!(
        code, "  let строка = \"中\"; \r\n\t// пример\n\r\n",
        "{:?}",
        parsed.nodes
    );
}
