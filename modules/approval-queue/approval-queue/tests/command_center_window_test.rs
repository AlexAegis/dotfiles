use std::path::{Path, PathBuf};

use approval_queue::command_center_window::{
    APPLICATION_ID, FOCUS_SCRIPT, PROGRAM, TITLE, is_loaded, terminal_command,
};
use approval_queue::tray_icons::ICONS;

fn module_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn desktop_entry() -> String {
    std::fs::read_to_string(
        module_folder()
            .join("XDG_DATA_HOME.approval-queue/applications")
            .join(format!("{APPLICATION_ID}.desktop")),
    )
    .unwrap()
}

#[test]
fn should_open_the_command_center_in_a_terminal_unit_with_its_title() {
    let command = terminal_command(Path::new("/data/approval-queue/bin/aegis_command_center"));
    assert_eq!(
        command,
        [
            "systemd-run",
            "--user",
            "--collect",
            "--quiet",
            "--description=Command center of the coding agent sessions",
            "ghostty",
            "--class=io.github.alexaegis.aegis_command_center",
            "--title=aegis_command_center",
            "-e",
            "/data/approval-queue/bin/aegis_command_center",
        ]
    );
}

#[test]
fn should_name_the_program_as_cargo_names_the_binary_of_the_command_center() {
    assert_eq!(
        Path::new(env!("CARGO_BIN_EXE_aegis_command_center"))
            .file_name()
            .unwrap(),
        PROGRAM
    );
}

#[test]
fn should_start_the_installed_program_from_the_script_of_the_same_name() {
    let script = std::fs::read_to_string(
        module_folder()
            .join("XDG_BIN_HOME.approval-queue")
            .join(PROGRAM),
    )
    .unwrap();
    assert!(script.ends_with(&format!(
        "\nexec \"${{XDG_DATA_HOME:?}}/approval-queue/bin/{PROGRAM}\" \"$@\"\n"
    )));
}

#[test]
fn should_name_the_window_and_its_icon_in_the_desktop_file() {
    let entry = desktop_entry();
    assert!(entry.contains(&format!("\nIcon={APPLICATION_ID}\n")));
    assert!(entry.contains(&format!("\nStartupWMClass={APPLICATION_ID}\n")));
    assert!(entry.contains(&format!(
        "\nExec=ghostty --class={APPLICATION_ID} --title={TITLE} -e {PROGRAM}\n"
    )));
}

#[test]
fn should_draw_the_window_icon_as_the_empty_queue_in_fixed_colors() {
    let icon = std::fs::read_to_string(
        module_folder()
            .join("XDG_DATA_HOME.approval-queue/icons/hicolor/scalable/apps")
            .join(format!("{APPLICATION_ID}.svg")),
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
fn should_search_the_window_by_a_caption_that_is_the_title_of_the_command_center() {
    assert!(FOCUS_SCRIPT.contains(&format!("var listCaption = /^{TITLE}( <[0-9]+>)?$/;")));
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
