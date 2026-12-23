use std::{fs, path::Path};

use github_runner::{
    config::{AuthConfig, Config, RepoKey, VmSizing, validate_memory_limits},
    host_resources::{HostResources, SystemHostResources, disk_probe_dir, parse_mem_available_mib},
};
use tempfile::tempdir;

fn valid_config_toml() -> &'static str {
    r#"
hostname_tag = "workstation"
max_concurrent_vms = 2
poll_interval_secs = 15
queued_fallback_secs = 90
host_reserve_mib = 4096
min_free_disk_gib = 25
runner_labels = ["self-hosted", "linux", "x64", "aegis-vm"]

[auth]
kind = "github_app"
app_id = 12345
installation_id = 67890
credential_name = "github-auth"

[[repos]]
owner = "example-owner"
name = "example-private-repo"
"#
}

#[test]
fn config_parses_valid_github_app_and_pat() {
    let cfg = Config::from_toml(valid_config_toml()).expect("valid config must parse");
    assert_eq!(cfg.hostname_tag, "workstation");
    assert_eq!(cfg.max_concurrent_vms, 2);
    assert_eq!(
        cfg.auth,
        AuthConfig::GithubApp {
            app_id: 12345,
            installation_id: 67890,
            credential_name: "github-auth".to_owned(),
        }
    );
    assert_eq!(
        cfg.repos,
        vec![RepoKey {
            owner: "example-owner".to_owned(),
            name: "example-private-repo".to_owned(),
        }]
    );

    let pat_toml = r#"
hostname_tag = "box-1"

[auth]
kind = "pat"
credential_name = "github-pat"

[[repos]]
owner = "example-owner"
name = "repo-a"
"#;
    let pat_cfg = Config::from_toml(pat_toml).expect("valid PAT config must parse");
    assert_eq!(pat_cfg.max_concurrent_vms, 2);
    assert_eq!(pat_cfg.poll_interval_secs, 15);
    assert_eq!(pat_cfg.queued_fallback_secs, 90);
}

#[test]
fn config_rejects_invalid_labels_credentials_and_repos() {
    let missing_custom = valid_config_toml().replace(
        r#"["self-hosted", "linux", "x64", "aegis-vm"]"#,
        r#"["self-hosted", "linux", "x64"]"#,
    );
    assert!(Config::from_toml(&missing_custom).is_err());

    let missing_self_hosted = valid_config_toml().replace(
        r#"["self-hosted", "linux", "x64", "aegis-vm"]"#,
        r#"["linux", "x64", "aegis-vm"]"#,
    );
    assert!(Config::from_toml(&missing_self_hosted).is_err());

    let traversal = valid_config_toml().replace(r#""github-auth""#, r#""../etc/shadow""#);
    assert!(Config::from_toml(&traversal).is_err());

    let zero_app = valid_config_toml().replace("app_id = 12345", "app_id = 0");
    assert!(Config::from_toml(&zero_app).is_err());

    let dup_repo = format!(
        "{}\n[[repos]]\nowner = \"EXAMPLE-OWNER\"\nname = \"example-private-repo\"\n",
        valid_config_toml()
    );
    assert!(Config::from_toml(&dup_repo).is_err());
}

#[test]
fn config_enforces_poll_and_fallback_interval_upper_bounds() {
    let max_valid = valid_config_toml()
        .replace("poll_interval_secs = 15", "poll_interval_secs = 3600")
        .replace("queued_fallback_secs = 90", "queued_fallback_secs = 86400");
    let cfg = Config::from_toml(&max_valid).expect("boundary upper bounds must parse");
    assert_eq!(cfg.poll_interval_secs, 3600);
    assert_eq!(cfg.queued_fallback_secs, 86_400);

    for bad_poll in ["4", "3601", "9223372036854775807", "18446744073709551615"] {
        let toml = valid_config_toml().replace(
            "poll_interval_secs = 15",
            &format!("poll_interval_secs = {bad_poll}"),
        );
        assert!(
            Config::from_toml(&toml).is_err(),
            "poll_interval_secs = {bad_poll} must be rejected"
        );
    }

    for bad_fallback in ["14", "86401", "9223372036854775807", "18446744073709551615"] {
        let toml = valid_config_toml().replace(
            "queued_fallback_secs = 90",
            &format!("queued_fallback_secs = {bad_fallback}"),
        );
        assert!(
            Config::from_toml(&toml).is_err(),
            "queued_fallback_secs = {bad_fallback} must be rejected"
        );
    }
}

#[test]
fn config_defaults_and_bounds_the_idle_settings() {
    let cfg = Config::from_toml(valid_config_toml()).unwrap();
    assert_eq!(
        (
            cfg.idle_cpu_percent,
            cfg.idle_cpu_peak_percent,
            cfg.idle_window_secs,
            cfg.queue_deadline_secs
        ),
        (40, 50, 30, 72_000)
    );
    assert_eq!(
        Config::with_defaults(
            cfg.hostname_tag.clone(),
            None,
            cfg.auth.clone(),
            cfg.repos.clone(),
        ),
        cfg
    );
    let example = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../resources/config.toml.example"),
    )
    .unwrap()
    .replace("app_id = 0", "app_id = 1")
    .replace("installation_id = 0", "installation_id = 1");
    let example_cfg = Config::from_toml(&example).unwrap();
    assert_eq!(
        (
            example_cfg.idle_cpu_percent,
            example_cfg.idle_cpu_peak_percent,
            example_cfg.idle_window_secs,
            example_cfg.queue_deadline_secs
        ),
        (40, 50, 30, 72_000)
    );
    let with = |lines: &str| valid_config_toml().replace("[auth]", &format!("{lines}\n[auth]"));
    let bounds = "idle_cpu_percent = 1\nidle_cpu_peak_percent = 1\nidle_window_secs = 10\nqueue_deadline_secs = 3600";
    assert!(Config::from_toml(&with(bounds)).is_ok());
    assert!(Config::from_toml(&with("idle_cpu_peak_percent = 40")).is_ok());
    let upper = "idle_cpu_percent = 100\nidle_cpu_peak_percent = 100\nidle_window_secs = 3600\nqueue_deadline_secs = 82800";
    assert!(Config::from_toml(&with(upper)).is_ok());
    for bad in [
        "idle_cpu_percent = 0",
        "idle_cpu_percent = 101",
        "idle_cpu_peak_percent = 39",
        "idle_cpu_peak_percent = 101",
        "idle_window_secs = 9",
        "idle_window_secs = 3601",
        "queue_deadline_secs = 3599",
        "queue_deadline_secs = 82801",
    ] {
        assert!(
            Config::from_toml(&with(bad)).is_err(),
            "{bad} must be rejected"
        );
    }
}

#[test]
fn config_defaults_bounds_and_writes_the_limit_of_the_first_vm() {
    let with = |lines: &str| {
        Config::from_toml(&valid_config_toml().replace("[auth]", &format!("{lines}\n[auth]")))
    };
    for (idle_cpu_percent, limit) in [(40, 50), (50, 50), (70, 70), (100, 100)] {
        let cfg = with(&format!(
            "idle_cpu_percent = {idle_cpu_percent}\nidle_cpu_peak_percent = 100"
        ))
        .unwrap();
        assert_eq!(cfg.first_vm_limit_percent(), limit, "{idle_cpu_percent}");
        assert!(!cfg.to_toml_pretty().unwrap().contains("first_vm"));
    }
    for (value, valid) in [(39, false), (40, true), (100, true), (101, false)] {
        let cfg = with(&format!("first_vm_cpu_percent = {value}"));
        assert_eq!(cfg.is_ok(), valid, "{value}");
        if let Ok(cfg) = cfg {
            assert_eq!(cfg.first_vm_limit_percent(), value);
            let written = Config::from_toml(&cfg.to_toml_pretty().unwrap()).unwrap();
            assert_eq!(written, cfg);
        }
    }
}

#[test]
fn vm_sizing_parses_env_file_and_rejects_disk_below_40_gib() {
    let parsed = VmSizing::from_env_str(
        "# comment\nAEGIS_VM_VCPUS=8\nAEGIS_VM_RAM_MIB=\"10240\"\nAEGIS_VM_DISK_GIB='60'\n",
    )
    .expect("valid vm.env must parse");
    assert_eq!(
        parsed,
        VmSizing {
            vcpus: 8,
            ram_mib: 10_240,
            disk_gib: 60,
        }
    );

    assert!(VmSizing::from_env_str("AEGIS_VM_DISK_GIB=39\n").is_err());
    assert!(VmSizing::from_env_str("AEGIS_VM_DISK_GIB=0\n").is_err());
    assert!(VmSizing::from_env_str("AEGIS_VM_VCPUS=0\n").is_err());
    assert!(VmSizing::from_env_str("AEGIS_VM_RAM_MIB=256\n").is_err());
    assert!(VmSizing::from_env_str("UNKNOWN_KEY=1\n").is_err());
}

#[test]
fn memory_limit_validation_enforces_unit_and_slice_caps() {
    let gib = 1024_u64 * 1024 * 1024;
    let sizing = VmSizing::default();

    validate_memory_limits(sizing, 2, 11 * gib, 22 * gib).expect("default caps match");

    assert!(validate_memory_limits(sizing, 2, 10 * gib, 22 * gib).is_err());
    assert!(validate_memory_limits(sizing, 2, 11 * gib, 20 * gib).is_err());
    assert!(validate_memory_limits(sizing, 3, 11 * gib, 22 * gib).is_err());
    assert!(validate_memory_limits(sizing, 2, u64::MAX, 22 * gib).is_err());
    assert!(validate_memory_limits(sizing, 2, 11 * gib, u64::MAX).is_err());
}

#[test]
fn host_resources_parses_meminfo_and_reads_statvfs() {
    let sample =
        "MemTotal:       64000000 kB\nMemFree:        12000000 kB\nMemAvailable:   16777216 kB\n";
    assert_eq!(parse_mem_available_mib(sample).unwrap(), 16_384);
    assert!(parse_mem_available_mib("MemTotal: 64000 kB\n").is_err());
    assert!(parse_mem_available_mib("MemAvailable: notanumber kB\n").is_err());

    let dir = tempdir().unwrap();
    let meminfo_path = dir.path().join("meminfo");
    fs::write(&meminfo_path, sample).unwrap();
    let probe = SystemHostResources::new(meminfo_path, dir.path().to_path_buf());
    let snap = probe.snapshot().expect("snapshot must succeed");
    assert_eq!(snap.mem_available_mib, 16_384);

    assert_eq!(disk_probe_dir(Path::new("slots")), Path::new("slots"));
    assert_eq!(disk_probe_dir(Path::new("./slots")), Path::new("."));
    assert_eq!(
        disk_probe_dir(Path::new("/var/lib/aegis-runner/slots")),
        Path::new("/var/lib/aegis-runner")
    );
    assert_eq!(disk_probe_dir(Path::new("/")), Path::new("/"));
}

#[test]
fn repo_key_parses_owner_and_name_and_names_the_input_in_its_errors() {
    assert_eq!(
        RepoKey::parse("example-owner/example.repo_1"),
        Ok(RepoKey {
            owner: "example-owner".to_owned(),
            name: "example.repo_1".to_owned(),
        })
    );
    assert_eq!(
        RepoKey::parse("noslash"),
        Err("'noslash' is not owner/name".to_owned())
    );
    for bad in ["a/b/c", "../x", "/x", "x/", "./x", "a b/c"] {
        assert_eq!(
            RepoKey::parse(bad),
            Err(format!("'{bad}' is not a valid owner/name")),
            "{bad}"
        );
    }
}
