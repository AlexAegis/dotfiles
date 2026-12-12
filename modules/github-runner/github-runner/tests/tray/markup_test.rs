use github_runner::tray::markup::{escape_markup, rich_text};

#[test]
fn should_escape_the_markup_characters() {
    assert_eq!(escape_markup("<b>&</b>"), "&lt;b&gt;&amp;&lt;/b&gt;");
    assert_eq!(escape_markup("plain text"), "plain text");
    assert_eq!(escape_markup(""), "");
}

#[test]
fn should_wrap_the_text_in_a_known_tag_with_its_characters_escaped() {
    let rows = [
        ("unknown, a & b", "<span>unknown, a &amp; b</span>"),
        (
            "unknown, <b>&</b>",
            "<span>unknown, &lt;b&gt;&amp;&lt;/b&gt;</span>",
        ),
        (
            "unknown, &amp; &lt;",
            "<span>unknown, &amp;amp; &amp;lt;</span>",
        ),
        ("running, 2 jobs", "<span>running, 2 jobs</span>"),
        ("", "<span></span>"),
    ];
    for (text, expected) in rows {
        assert_eq!(rich_text(text), expected, "{text}");
    }
}

#[test]
fn should_keep_each_space_and_line_break_of_the_text() {
    let rows = [
        ("x  y", "<span>x &nbsp;y</span>"),
        ("a   b", "<span>a &nbsp;&nbsp;b</span>"),
        (" lead", "<span>&nbsp;lead</span>"),
        ("end ", "<span>end </span>"),
        ("one\ntwo", "<span>one<br>two</span>"),
        ("one\n two", "<span>one<br>&nbsp;two</span>"),
    ];
    for (text, expected) in rows {
        assert_eq!(rich_text(text), expected, "{text:?}");
    }
}
