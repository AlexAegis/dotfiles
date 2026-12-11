use std::path::Path;

use github_runner::{
    config::{AuthConfig, Config, DEFAULT_CREDENTIAL_NAME},
    setup::fs_store::read_defaults,
};

use crate::fakes::{nz, repo};

#[test]
fn should_parse_the_committed_setup_defaults_into_a_valid_config() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../resources/setup-defaults.toml");
    let defaults = read_defaults(&path).unwrap();
    assert_eq!(defaults.app_slug.as_deref(), Some("aegis-ci-runner"));
    let app_id = defaults.app_id.unwrap();
    assert_eq!(app_id, nz(6_126_258));
    assert_eq!(defaults.installation_id_for(app_id), Some(nz(190_687_615)));
    let auth = AuthConfig::GithubApp {
        app_id: app_id.get(),
        installation_id: 190_687_615,
        credential_name: DEFAULT_CREDENTIAL_NAME.to_owned(),
    };
    let config = Config::with_defaults(
        "host".to_owned(),
        defaults.runner_labels,
        auth,
        vec![repo("o", "a")],
    );
    config.validate().unwrap();
}
