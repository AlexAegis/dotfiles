mod list_screen;

use std::sync::Arc;

use approval_queue::pane_text::{PaneLines, PaneTextCache};
use list_screen::{lines_of, push};
use ratatui::{
    Terminal,
    backend::TestBackend,
    text::Line,
    widgets::{Paragraph, Wrap},
};

const WIDTH: u16 = 12;
const HEIGHT: u16 = 5;

fn sample_lines() -> Vec<Line<'static>> {
    [
        "one",
        "",
        "a line that wraps over three rows",
        "two",
        "",
        "",
        "another long line that wraps",
        "three",
    ]
    .into_iter()
    .map(Line::from)
    .collect()
}

fn drawn(paragraph: Paragraph) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    terminal
        .draw(|frame| frame.render_widget(paragraph, frame.area()))
        .unwrap();
    lines_of(terminal.backend().buffer())
}

#[test]
fn should_draw_the_rows_of_each_scroll_as_the_paragraph_of_all_lines_does() {
    let text = PaneLines::wrap(sample_lines(), 3, WIDTH);
    let all = Paragraph::new(sample_lines()).wrap(Wrap { trim: false });
    assert_eq!(text.row_count(), all.line_count(WIDTH));
    for scroll in 0..=text.row_count() {
        let (shown, first_row) = text.visible(scroll, usize::from(HEIGHT));
        let window = Paragraph::new(shown)
            .wrap(Wrap { trim: false })
            .scroll((first_row, 0));
        let scrolled = all.clone().scroll((u16::try_from(scroll).unwrap(), 0));
        assert_eq!(drawn(window), drawn(scrolled), "scroll {scroll}");
    }
}

#[test]
fn should_give_the_rows_of_the_title_line_after_the_wrapped_lines_before_it() {
    let lines = sample_lines();
    let rows_of = |lines: &[Line<'static>]| {
        Paragraph::new(lines.to_vec())
            .wrap(Wrap { trim: false })
            .line_count(WIDTH)
    };
    let start = rows_of(&lines[..6]);
    let text = PaneLines::wrap(lines.clone(), 6, WIDTH);
    assert_eq!(text.title_rows(), start..start + rows_of(&lines[6..7]));
    assert!(text.title_rows().len() > 1);
    assert_eq!(
        PaneLines::wrap(sample_lines(), 99, WIDTH).title_rows(),
        0..0
    );
}

#[test]
fn should_build_the_text_of_the_pane_again_only_after_a_change_of_the_entry_or_the_width() {
    let cache = PaneTextCache::default();
    let mut listed = push()
        .prompt(command_center_api::ReadStatus::Initial)
        .unwrap();
    let first = cache.detail_of(&listed, false, 60);
    assert!(Arc::ptr_eq(&first, &cache.detail_of(&listed, false, 60)));
    let wider = cache.detail_of(&listed, false, 80);
    assert!(!Arc::ptr_eq(&first, &wider));
    let column = cache.detail_of(&listed, true, 80);
    assert!(!Arc::ptr_eq(&wider, &column));
    listed.details.title = Some("Push one commit".to_owned());
    let titled = cache.detail_of(&listed, true, 80);
    assert!(!Arc::ptr_eq(&column, &titled));
    assert!(Arc::ptr_eq(&titled, &cache.detail_of(&listed, true, 80)));
}
