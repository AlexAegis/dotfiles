use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use approval_queue::command_center_window::{WindowClient, focus_script, is_loaded};
use approval_queue::tray_icons::ICONS;
use command_center_rune::{APP_ID, TITLE};

fn module_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn desktop_entry() -> String {
    std::fs::read_to_string(
        module_folder()
            .join("XDG_DATA_HOME.approval-queue/applications")
            .join(format!("{APP_ID}.desktop")),
    )
    .unwrap()
}

fn extract_captions_json(script: &str) -> Vec<String> {
    let first = script.lines().next().expect("script has first line");
    let json = first
        .strip_prefix("var captions = ")
        .and_then(|rest| rest.strip_suffix(';'))
        .unwrap_or_else(|| panic!("unexpected captions line: {first:?}"));
    serde_json::from_str(json).unwrap()
}

#[test]
fn should_name_the_program_as_cargo_names_the_binary_of_the_command_center() {
    assert_eq!(
        Path::new(env!("CARGO_BIN_EXE_aegis_command_center"))
            .file_name()
            .unwrap(),
        TITLE
    );
    assert_eq!(APP_ID, "io.github.alexaegis.aegis_command_center");
    assert_eq!(TITLE, "aegis_command_center");
}

#[test]
fn should_name_the_window_desktop_command_and_icon_in_the_desktop_file() {
    let entry = desktop_entry();
    assert!(entry.contains(&format!("\nIcon={APP_ID}\n")));
    assert!(entry.contains(&format!("\nStartupWMClass={APP_ID}\n")));
    assert!(entry.contains(&format!("\nExec={TITLE} --desktop\n")));
    assert!(entry.contains("\nTerminal=false\n"));
}

#[test]
fn should_draw_the_window_icon_as_the_empty_queue_in_fixed_colors() {
    let icon = std::fs::read_to_string(
        module_folder()
            .join("XDG_DATA_HOME.approval-queue/icons/hicolor/scalable/apps")
            .join(format!("{APP_ID}.svg")),
    )
    .unwrap();
    let empty = ICONS
        .iter()
        .find(|(name, _)| *name == "approval-queue-empty")
        .unwrap()
        .1;
    let shapes: Vec<&str> = empty
        .split(" d=\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert_eq!(shapes.len(), 2);
    for shape in shapes {
        assert!(icon.contains(&format!(" d=\"{shape}\"")));
    }
    assert_eq!(icon.matches("<path ").count(), 2);
    assert!(!icon.contains("currentColor"));
}

#[test]
fn should_serialize_captions_as_json_including_quotes_and_pattern_characters() {
    let captions = [
        TITLE,
        r#"quoted "caption" \ backslash"#,
        r"^regex.*+?()[]{}|$",
        "caption <2>",
        "line\u{2028}sep\u{2029}end",
    ];
    let script = focus_script(&captions).unwrap();
    assert_eq!(extract_captions_json(&script), captions);
    assert!(script.contains("var kwinSuffix = / <[0-9]+>$/;"));
    assert!(script.contains("caption === captions[i] || plain === captions[i]"));
    assert!(!script.contains("new RegExp"));
    assert!(focus_script(&[]).is_err());
    assert!(focus_script(&[""]).is_err());
    assert!(focus_script(&[TITLE, ""]).is_err());
}

#[test]
fn should_keep_the_tray_crate_independent_of_client_names() {
    let client = WindowClient {
        caption: "custom".to_owned(),
        start_command: vec![OsString::from("true")],
    };
    assert_eq!(client.caption, "custom");
    let tray_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in [
        "tray.rs",
        "desktop.rs",
        "command_center_window.rs",
        "focus_list.js",
    ] {
        let content = std::fs::read_to_string(tray_dir.join(file)).unwrap();
        assert!(!content.contains(TITLE), "{file} must not name {TITLE}");
        assert!(!content.contains(APP_ID), "{file} must not name {APP_ID}");
        assert!(!content.contains("ghostty"), "{file} must not name ghostty");
    }
}

#[test]
fn should_read_a_load_reply_with_an_id_as_loaded() {
    assert!(is_loaded("i 0\n").unwrap());
    assert!(is_loaded("i 7\n").unwrap());
}

#[test]
fn should_read_a_load_reply_with_a_negative_id_as_not_loaded() {
    assert!(!is_loaded("i -1\n").unwrap());
}

#[test]
fn should_refuse_a_load_reply_of_another_form() {
    assert!(is_loaded("s \"x\"\n").is_err());
}
