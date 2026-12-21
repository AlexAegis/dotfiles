use super::*;

#[test]
fn should_draw_the_two_arguments_and_number_in_source_order() {
    let ink = Ink::dark();
    let command = "mv שלום עולם 12";
    for (element, prefix) in [
        (code(command, "sh", &ink), 0),
        (edit("old", command, &ink), 6),
        (line(command, MONO, ink.text), 0),
    ] {
        let marks = [
            (3, 11, [1.0, 0.0, 0.0]),
            (12, 20, [0.0, 1.0, 0.0]),
            (21, 23, [0.0, 0.0, 1.0]),
        ];
        let marked = element.key("sample").color_spans_shared(
            marks
                .map(|(start, end, [r, g, b])| {
                    ColorSpan::new(prefix + start, prefix + end, Color { r, g, b, a: 1.0 })
                })
                .into(),
        );
        let mut rt = rune::Runtime::new(
            marked,
            |el, _| el.clone(),
            (360.0, 90.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let (width, _, pixels) = rt
            .capture_subtree_pixels("sample")
            .unwrap()
            .to_rgba()
            .unwrap();
        let mut left = [u32::MAX; 3];
        let (pixels, remainder) = pixels.as_chunks::<4>();
        assert_eq!(remainder, &[] as &[u8]);
        for (index, pixel) in pixels.iter().enumerate() {
            for c in 0..3 {
                if pixel[3] > 96
                    && pixel[c] > 160
                    && pixel[(c + 1) % 3] < 90
                    && pixel[(c + 2) % 3] < 90
                {
                    left[c] = left[c].min(u32::try_from(index).unwrap() % width);
                }
            }
        }
        assert!(
            left[0] < left[1] && left[1] < left[2] && left[2] < width,
            "{left:?}"
        );
    }
}

#[test]
fn should_keep_code_and_edit_lines_literal() {
    let source = "\u{202e}\u{200b}\x1b\n```\n~~~\n# title\n[link](here)\nmv שלום עולם 12";
    let expected = "\\u{202e}\\u{200b}\\u{1b}\n```\n~~~\n# title\n[link](here)\nmv שלום עולם 12";
    assert_eq!(escaped(source), expected);
    assert_eq!(
        escaped(&unified("old", source)),
        format!("-old\n+{}", expected.replace('\n', "\n+"))
    );
    assert_eq!(
        unified("line\r\nend", "line\nend\n"),
        "-line\r\n+line\n end\n+"
    );
}

#[test]
fn should_keep_unchanged_lines_between_edits() {
    assert_eq!(
        unified("a\nkeep1\nkeep2\nb", "A\nkeep1\nkeep2\nB"),
        "-a\n+A\n keep1\n keep2\n-b\n+B"
    );
}

#[test]
fn should_paint_removed_lines_red_and_added_lines_green() {
    let element = edit("old", "new", &Ink::dark()).key("diff");
    let mut rt = rune::Runtime::new(
        element,
        |el, _| el.clone(),
        (200.0, 100.0),
        rune::Env::new(true, 2.0),
    );
    rt.frame(0.0);
    let (width, _, pixels) = rt
        .capture_subtree_pixels("diff")
        .unwrap()
        .to_rgba()
        .unwrap();
    let mut red = None;
    let mut green = None;
    let (pixels, remainder) = pixels.as_chunks::<4>();
    assert_eq!(remainder, &[] as &[u8]);
    for (index, color) in pixels.iter().enumerate() {
        if color[3] < 128 {
            continue;
        }
        let row = index / width as usize;
        if color[0].saturating_sub(color[1].max(color[2])) > 30 {
            red = Some(row);
        } else if color[1].saturating_sub(color[0].max(color[2])) > 30 {
            green.get_or_insert(row);
        }
    }
    assert!(
        matches!((red, green), (Some(r), Some(g)) if r < g),
        "{red:?} {green:?}"
    );
}

#[test]
fn should_limit_highlighting_by_line_length_and_total_size() {
    let long = "x".repeat(65536);
    let short = "echo ok\n".repeat(8192);
    let limit = format!("echo {}", "x".repeat(4091));
    assert!(spans(&limit, "sh").is_some());
    assert!(spans(&format!("echo hi\n{limit}x"), "sh").is_none());
    assert!(spans(&long, "sh").is_none());
    assert!(spans(&short, "sh").is_some_and(|s| !s.is_empty()));
    assert!(spans(&format!("{short}x"), "sh").is_none());
}
