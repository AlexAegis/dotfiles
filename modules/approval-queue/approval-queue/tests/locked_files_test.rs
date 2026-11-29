mod queue_folder_setup;

use std::{
    fs::{self, File},
    time::{Duration, SystemTime},
};

use queue_folder_setup::{answers, entries, entry, lists, mode, names, queue};

#[test]
fn should_create_folders_and_entry_files_for_their_owner_only() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    assert_eq!(mode(&entries(&runtime_folder)), 0o700);
    assert_eq!(mode(&answers(&runtime_folder)), 0o700);
    assert_eq!(
        mode(&entries(&runtime_folder).join(format!("{}.json", waiting.id()))),
        0o600
    );
}

#[test]
fn should_remove_an_entry_that_no_process_locks() {
    let (runtime_folder, queue) = queue();
    let leftover = entries(&runtime_folder).join("00000000001795000000000000000-41.json");
    fs::write(&leftover, serde_json::to_vec(&entry("Bash")).unwrap()).unwrap();
    assert_eq!(queue.waiting().unwrap(), []);
    assert!(!leftover.exists());
}

#[test]
fn should_keep_a_locked_file_of_another_form_out_of_the_list() {
    let (runtime_folder, queue) = queue();
    for (name, content) in [
        ("00000000001795000000000000000-41.json", "not json"),
        ("../outside.json", "{}"),
        ("name.json", "{}"),
        ("00000000001795000000000000000-42.txt", "{}"),
    ] {
        let path = entries(&runtime_folder).join(name);
        fs::write(&path, content).unwrap();
        let file = File::open(&path).unwrap();
        file.lock().unwrap();
        assert_eq!(queue.waiting().unwrap(), [], "{name}");
        assert!(path.exists(), "{name}");
    }
}

#[test]
fn should_remove_an_old_temporary_file_and_keep_a_new_one() {
    let (runtime_folder, queue) = queue();
    let new = entries(&runtime_folder).join(".new.tmp");
    let old = entries(&runtime_folder).join(".old.tmp");
    fs::write(&new, "").unwrap();
    fs::write(&old, "").unwrap();
    File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(61))
        .unwrap();
    assert_eq!(queue.waiting().unwrap(), []);
    assert_eq!(names(&entries(&runtime_folder)), [".new.tmp"]);
}

#[test]
fn should_remove_the_mark_of_a_list_that_no_process_locks() {
    let (runtime_folder, queue) = queue();
    fs::write(lists(&runtime_folder).join("1-1"), "").unwrap();
    fs::write(lists(&runtime_folder).join(".2-1.tmp"), "").unwrap();
    assert!(!queue.has_open_list().unwrap());
    assert_eq!(names(&lists(&runtime_folder)), [".2-1.tmp"]);
}
