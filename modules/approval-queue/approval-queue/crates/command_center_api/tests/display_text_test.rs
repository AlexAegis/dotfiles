use command_center_api::{
    MAX_TITLE_CHARACTERS,
    display_text::{folder_name, origin_label, user_text, visible_line, visible_preview},
};

#[test]
fn should_keep_complete_escapes_at_the_preview_limit() {
    for (character, width) in [('\n', 2), ('\t', 2), ('\u{200b}', 8), ('\u{e0100}', 9)] {
        let escape = visible_line(&character.to_string());
        for offset in 0..=width {
            let prefix = "\u{e9}".repeat(MAX_TITLE_CHARACTERS - 3 - offset - 5);
            let folder = format!("{prefix}{character}more");
            let value = format!("?a / {folder}");
            let expected = if offset == width {
                format!("?a / {prefix}{escape}...")
            } else {
                format!("?a / {prefix}...")
            };
            assert_eq!(visible_preview(value.chars()), expected);
            assert_eq!(
                origin_label("a", false, &format!("/src/{folder}")),
                expected
            );
        }
        let exact = format!("{}{character}", "b".repeat(MAX_TITLE_CHARACTERS - width));
        assert_eq!(visible_preview(exact.chars()), visible_line(&exact));
    }
}

#[test]
fn should_show_the_same_user_and_folder_as_the_full_labels() {
    for verified in [true, false] {
        let user = "a\u{200b}";
        let label = user_text(user, verified);
        assert_eq!(origin_label(user, verified, ""), label);
        for folder in ["/", "/src/dir/", "a\\u{20", "a\nb"] {
            assert_eq!(
                origin_label(user, verified, folder),
                format!("{label} / {}", folder_name(folder))
            );
        }
    }
}
