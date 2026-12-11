use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
    sync::OnceLock,
    time::{Duration, SystemTime},
};

use github_runner::setup::{
    fs_store::{
        Ownership, PathCheck, StagedFile, changed_between, check_path, ensure_dir,
        needs_forced_build, read_config_state, read_defaults, read_draft, read_pem_file,
        remove_leftover_staged_files, remove_plaintext_key, repair_ownership,
    },
    state::{DraftFile, HostConfigState, SetupDefaults},
};

use crate::fakes::{empty, nz};

pub fn test_rsa_pem() -> &'static [u8] {
    static PEM: OnceLock<Vec<u8>> = OnceLock::new();
    PEM.get_or_init(|| {
        let out = Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "RSA",
                "-pkeyopt",
                "rsa_keygen_bits:2048",
            ])
            .output()
            .expect("openssl must generate an ephemeral test RSA key");
        assert!(out.status.success());
        out.stdout
    })
}

fn own(mode: u32) -> Ownership {
    Ownership {
        mode,
        uid: rustix::process::getuid().as_raw(),
        gid: rustix::process::getgid().as_raw(),
    }
}

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn should_write_a_staged_file_with_its_mode_only_on_commit() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("config.toml");
    let staged = StagedFile::create(&target, b"value", own(0o640)).unwrap();
    assert!(!target.exists());
    assert_eq!(entries(dir.path()).len(), 1);
    staged.commit().unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"value");
    assert_eq!(mode_of(&target), 0o640);
    assert_eq!(entries(dir.path()), ["config.toml"]);
}

#[test]
fn should_remove_the_temp_file_of_an_uncommitted_stage() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("credential");
    fs::write(&target, b"old").unwrap();
    drop(StagedFile::create(&target, b"new", own(0o400)).unwrap());
    assert_eq!(entries(dir.path()), ["credential"]);
    assert_eq!(fs::read(&target).unwrap(), b"old");
}

#[test]
fn should_remove_only_the_leftover_staged_files_of_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("config.toml");
    let keep = [
        "config.toml",
        ".config.toml.tmp",
        ".config.toml.12a.tmp",
        ".other.toml.5.tmp",
    ];
    for name in keep.iter().chain(&[".config.toml.4242.tmp"]) {
        fs::write(dir.path().join(name), b"x").unwrap();
    }
    symlink(&target, dir.path().join(".config.toml.77.tmp")).unwrap();
    let removed = remove_leftover_staged_files(&target).unwrap();
    assert_eq!(removed, [dir.path().join(".config.toml.4242.tmp")]);
    let mut expected: Vec<&str> = keep
        .iter()
        .copied()
        .chain([".config.toml.77.tmp"])
        .collect();
    expected.sort_unstable();
    assert_eq!(entries(dir.path()), expected);
    let missing = dir.path().join("absent/config.toml");
    assert_eq!(
        remove_leftover_staged_files(&missing).unwrap(),
        empty::<std::path::PathBuf>()
    );
}

#[test]
fn should_count_only_changes_between_the_start_and_now() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, b"x").unwrap();
    let now = SystemTime::now();
    let started = now - Duration::from_secs(60);
    let missing = dir.path().join("absent");
    let cases = [
        ("before the start", now - Duration::from_secs(120), false),
        ("after the start", now - Duration::from_secs(10), true),
        ("in the future", now + Duration::from_secs(3600), false),
    ];
    for (label, modified, expected) in cases {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(
            changed_between(&[&missing, &path], started, now),
            expected,
            "{label}"
        );
    }
    assert!(!changed_between(&[&missing], started, now));
}

#[test]
fn should_force_the_build_only_over_an_unusable_base_image() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("base.qcow2");
    assert!(!needs_forced_build(&image));
    fs::write(&image, b"").unwrap();
    assert!(needs_forced_build(&image));
    fs::write(&image, b"qcow").unwrap();
    assert!(!needs_forced_build(&image));
    let link = dir.path().join("link.qcow2");
    symlink(&image, &link).unwrap();
    assert!(needs_forced_build(&link));
    assert!(needs_forced_build(dir.path()));
}

#[test]
fn should_detect_drift_links_and_wrong_types() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    let link = dir.path().join("link");
    assert_eq!(
        check_path(&file, false, own(0o640)).unwrap(),
        PathCheck::Missing
    );
    fs::write(&file, b"x").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&file, &link).unwrap();
    assert_eq!(
        check_path(&file, false, own(0o640)).unwrap(),
        PathCheck::Present { drift: true }
    );
    assert_eq!(
        check_path(&file, false, own(0o644)).unwrap(),
        PathCheck::Present { drift: false }
    );
    assert_eq!(
        check_path(&link, false, own(0o644)).unwrap(),
        PathCheck::Symlink
    );
    assert_eq!(
        check_path(dir.path(), false, own(0o700)).unwrap(),
        PathCheck::WrongType
    );
}

#[test]
fn should_repair_the_mode_without_following_links() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    let link = dir.path().join("link");
    fs::write(&file, b"x").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&file, &link).unwrap();
    assert!(repair_ownership(&link, false, own(0o600)).is_err());
    assert_eq!(mode_of(&file), 0o644);
    repair_ownership(&file, false, own(0o600)).unwrap();
    assert_eq!(mode_of(&file), 0o600);
}

#[test]
fn should_create_a_private_directory_and_refuse_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("credstore");
    ensure_dir(&store, own(0o700)).unwrap();
    assert_eq!(mode_of(&store), 0o700);
    let link = dir.path().join("linked");
    symlink(&store, &link).unwrap();
    assert!(ensure_dir(&link, own(0o700)).is_err());
}

#[test]
fn should_read_only_a_bounded_regular_rsa_key() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("key.pem");
    fs::write(&key, test_rsa_pem()).unwrap();
    assert_eq!(read_pem_file(&key).unwrap(), test_rsa_pem());

    let text = dir.path().join("text.pem");
    fs::write(&text, b"not a key").unwrap();
    assert!(format!("{:#}", read_pem_file(&text).unwrap_err()).contains("RSA private key"));

    let large = dir.path().join("large.pem");
    fs::write(&large, vec![b'a'; 70 * 1024]).unwrap();
    assert!(format!("{:#}", read_pem_file(&large).unwrap_err()).contains("64 KiB"));

    let fifo = dir.path().join("fifo.pem");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    assert!(format!("{:#}", read_pem_file(&fifo).unwrap_err()).contains("not a regular file"));
    assert!(read_pem_file(dir.path()).is_err());
}

#[test]
fn should_not_delete_a_key_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("key.pem");
    let link = dir.path().join("download.pem");
    fs::write(&key, b"secret").unwrap();
    symlink(&key, &link).unwrap();
    let message = remove_plaintext_key(&link).unwrap();
    assert!(message.contains("was not deleted"));
    assert!(message.contains(&key.canonicalize().unwrap().display().to_string()));
    assert!(key.exists() && link.exists());
    let message = remove_plaintext_key(&key).unwrap();
    assert!(message.starts_with("deleted"));
    assert!(!key.exists());
}

#[test]
fn should_classify_draft_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("setup-state.toml");
    assert_eq!(read_draft(&path).unwrap(), DraftFile::Missing);
    fs::write(&path, "format_version = 1\napp_id = 7\n").unwrap();
    match read_draft(&path).unwrap() {
        DraftFile::Valid(draft) => assert_eq!(draft.app_id, Some(nz(7))),
        other => panic!("unexpected {other:?}"),
    }
    for corrupt in [
        "format_version = 2\n",
        "format_version = 1\napp_id = 0\n",
        "format_version = 1\nprivate_key = \"x\"\n",
        "format_version = 1\nrepos = []\n",
        "not toml",
    ] {
        fs::write(&path, corrupt).unwrap();
        assert!(
            matches!(read_draft(&path).unwrap(), DraftFile::Corrupt(_)),
            "{corrupt}"
        );
    }
}

#[test]
fn should_read_defaults_and_reject_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("setup-defaults.toml");
    assert_eq!(read_defaults(&path).unwrap(), SetupDefaults::default());
    fs::write(
        &path,
        "owner = \"o\"\napp_slug = \"s\"\napp_id = 7\ninstallation_id = 9\n",
    )
    .unwrap();
    let defaults = read_defaults(&path).unwrap();
    assert_eq!(defaults.installation_id_for(nz(7)), Some(nz(9)));
    fs::write(&path, "credential_name = \"github-auth\"\n").unwrap();
    assert!(read_defaults(&path).is_err());
}

#[test]
fn should_refuse_a_config_with_another_credential_name_or_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    assert_eq!(
        read_config_state(&path, own(0o640)).unwrap(),
        (HostConfigState::Missing, false)
    );
    let mut config = crate::fakes::app_config(7, 9).to_toml_pretty().unwrap();
    fs::write(&path, &config).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let (state, drift) = read_config_state(&path, own(0o640)).unwrap();
    assert!(matches!(state, HostConfigState::Valid(_)));
    assert!(drift);
    config = config.replace("\"github-auth\"", "\"other\"");
    fs::write(&path, &config).unwrap();
    match read_config_state(&path, own(0o644)).unwrap().0 {
        HostConfigState::Invalid(reason) => assert!(reason.contains("github-auth")),
        other => panic!("unexpected {other:?}"),
    }
    let link = dir.path().join("link.toml");
    symlink(&path, &link).unwrap();
    assert_eq!(
        read_config_state(&link, own(0o644)).unwrap().0,
        HostConfigState::Invalid("is a symlink".to_owned())
    );
}
