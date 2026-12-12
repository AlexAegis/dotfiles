use std::{collections::BTreeSet, fmt::Write, fs};

use github_runner::tray::{
    icons::{self, ICONS},
    look::{FailReason, RunnerLook, UnknownReason},
    view::{FRAMES, icon_name},
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

/// The SHA-256 of each icon that the owner approved.
const APPROVED: [(&str, &str); 22] = [
    (
        "aegis-runner-stopped",
        "e110a4921063ac1b54bc59267ea7986762da0cdec51ac5beb30c345ba0217a7a",
    ),
    (
        "aegis-runner-idle",
        "f79b9c4d7e06beb239f17a3cde4ae6e8a469bfd45d0909093e77b0ea67589753",
    ),
    (
        "aegis-runner-holding",
        "68228b54cc7963208a0d87e1869476452ab1fee22eb56b729d380740b6c2b96a",
    ),
    (
        "aegis-runner-busy",
        "662ef470bea934ba79f7850b83614454576143cd097742235941bd1cafad7ea9",
    ),
    (
        "aegis-runner-failed",
        "fa5f2254b8a03643bd9d16103515155ec2529811c2b9628e5bf1b51d6e38eab5",
    ),
    (
        "aegis-runner-unknown",
        "5e13ad2844ee80489e6f058ab76aa46dcfe17b2d39f29f44f6b94764f6506072",
    ),
    (
        "aegis-runner-working-0",
        "036b2026622548484c4e237e6f91a66dc01174d42c81beb3ca6cd1612942c793",
    ),
    (
        "aegis-runner-working-45",
        "22db725eb4eb2417f818aab17a0b5e5dc661b992a5761f3c2c64218370f3c06b",
    ),
    (
        "aegis-runner-working-90",
        "c0518e551211810011eb7180c232233aa110cd8b9006bb1f2013595a6af6eb04",
    ),
    (
        "aegis-runner-working-135",
        "14dc8250f6da8b99e53878e9232d2846758148b368fcf78a1a43666d57e9ab06",
    ),
    (
        "aegis-runner-working-180",
        "2328ac155101f14a210c51f6d9596e50679b4d2fa78aa5648c0a359c8bf55b93",
    ),
    (
        "aegis-runner-working-225",
        "0f0a76feec702372fbd1915cafbc881a228639ac082abe077ed9ec6484ccd84a",
    ),
    (
        "aegis-runner-working-270",
        "a397c8bff20380cafeda649542c95a755ea34bb65de97028eeab55ac2d147e97",
    ),
    (
        "aegis-runner-working-315",
        "2be9a75c7e885bf33a5b34be97006ff89dfa855f0d1602927ec5da91a7bc4dda",
    ),
    (
        "aegis-runner-draining-0",
        "e34d7467657091836dc24131c95f78bbbce6921df299403bfde20ba63ba372c9",
    ),
    (
        "aegis-runner-draining-45",
        "c20b91f12e0613e3070b07abacab95a95e3543d24dddf32112903cb3eb811bb1",
    ),
    (
        "aegis-runner-draining-90",
        "1c3459b127de216cd855540899a7e87202fbc7fa678a579fd6598216fc521eb8",
    ),
    (
        "aegis-runner-draining-135",
        "eaa9e5a26bea6d16e041678f7fbc5fca4f447099f5bbf36a4077bdc791a0f09f",
    ),
    (
        "aegis-runner-draining-180",
        "e066c1f669fdf281f803ae3b0a7c52a30c8e3133cfc2bda691392af0ea114836",
    ),
    (
        "aegis-runner-draining-225",
        "56721db87653d9a49b42139d46f0ca49c5fd286f1df189953174c25e9f0c0f7a",
    ),
    (
        "aegis-runner-draining-270",
        "0731bcf7b047e765cec64560a6e1c184ae6127c807eb9e590d1f9fb0128dab60",
    ),
    (
        "aegis-runner-draining-315",
        "a3fee93186d1d39648993fafeab08a8be5b7d91a108f9fb31a697d6f581e6bcf",
    ),
];

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        })
}

#[test]
fn should_write_each_icon_as_an_svg_file_of_the_theme_folder() {
    let folder = TempDir::new().unwrap();
    let theme_path = icons::write(folder.path()).unwrap();
    assert_eq!(theme_path, folder.path().join("icons"));
    assert_eq!(ICONS.len(), 22);
    for (name, text) in ICONS {
        let path = theme_path.join(format!("hicolor/scalable/status/{name}.svg"));
        assert_eq!(fs::read_to_string(path).unwrap(), text);
        assert!(text.starts_with("<svg "), "{name}");
        assert!(text.contains(r#"viewBox="0 0 22 22""#), "{name}");
    }
}

#[test]
fn should_ship_exactly_the_icons_that_the_view_names() {
    let looks = [
        RunnerLook::Stopped,
        RunnerLook::Idle,
        RunnerLook::Holding,
        RunnerLook::Busy,
        RunnerLook::Working,
        RunnerLook::Draining,
        RunnerLook::Failed(FailReason::UnitFailed),
        RunnerLook::Unknown(UnknownReason::UnitUnreadable),
    ];
    let shown: BTreeSet<String> = looks
        .iter()
        .flat_map(|look| (0..FRAMES).map(move |frame| icon_name(look, frame)))
        .collect();
    let shipped: BTreeSet<String> = ICONS.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(shown, shipped);
}

#[test]
fn should_ship_each_icon_unchanged_from_its_approved_file() {
    assert_eq!(ICONS.map(|(name, _)| name), APPROVED.map(|(name, _)| name));
    for ((name, text), (_, approved)) in ICONS.iter().zip(APPROVED) {
        assert_eq!(sha256_hex(text), approved, "{name}");
    }
}
