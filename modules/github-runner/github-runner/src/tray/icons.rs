use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// Each icon of the tray: its name in the theme and its SVG text.
pub const ICONS: [(&str, &str); 22] = [
    (
        "aegis-runner-stopped",
        include_str!("icons/aegis-runner-stopped.svg"),
    ),
    (
        "aegis-runner-idle",
        include_str!("icons/aegis-runner-idle.svg"),
    ),
    (
        "aegis-runner-holding",
        include_str!("icons/aegis-runner-holding.svg"),
    ),
    (
        "aegis-runner-busy",
        include_str!("icons/aegis-runner-busy.svg"),
    ),
    (
        "aegis-runner-failed",
        include_str!("icons/aegis-runner-failed.svg"),
    ),
    (
        "aegis-runner-unknown",
        include_str!("icons/aegis-runner-unknown.svg"),
    ),
    (
        "aegis-runner-working-0",
        include_str!("icons/aegis-runner-working-0.svg"),
    ),
    (
        "aegis-runner-working-45",
        include_str!("icons/aegis-runner-working-45.svg"),
    ),
    (
        "aegis-runner-working-90",
        include_str!("icons/aegis-runner-working-90.svg"),
    ),
    (
        "aegis-runner-working-135",
        include_str!("icons/aegis-runner-working-135.svg"),
    ),
    (
        "aegis-runner-working-180",
        include_str!("icons/aegis-runner-working-180.svg"),
    ),
    (
        "aegis-runner-working-225",
        include_str!("icons/aegis-runner-working-225.svg"),
    ),
    (
        "aegis-runner-working-270",
        include_str!("icons/aegis-runner-working-270.svg"),
    ),
    (
        "aegis-runner-working-315",
        include_str!("icons/aegis-runner-working-315.svg"),
    ),
    (
        "aegis-runner-draining-0",
        include_str!("icons/aegis-runner-draining-0.svg"),
    ),
    (
        "aegis-runner-draining-45",
        include_str!("icons/aegis-runner-draining-45.svg"),
    ),
    (
        "aegis-runner-draining-90",
        include_str!("icons/aegis-runner-draining-90.svg"),
    ),
    (
        "aegis-runner-draining-135",
        include_str!("icons/aegis-runner-draining-135.svg"),
    ),
    (
        "aegis-runner-draining-180",
        include_str!("icons/aegis-runner-draining-180.svg"),
    ),
    (
        "aegis-runner-draining-225",
        include_str!("icons/aegis-runner-draining-225.svg"),
    ),
    (
        "aegis-runner-draining-270",
        include_str!("icons/aegis-runner-draining-270.svg"),
    ),
    (
        "aegis-runner-draining-315",
        include_str!("icons/aegis-runner-draining-315.svg"),
    ),
];

/// Writes the icons below `folder` and returns the folder that the tray
/// gives the desktop as its icon theme path.
pub fn write(folder: &Path) -> Result<PathBuf> {
    let theme_path = folder.join("icons");
    let status_folder = theme_path.join("hicolor/scalable/status");
    fs::create_dir_all(&status_folder)
        .with_context(|| format!("Folder {} not created", status_folder.display()))?;
    for (name, text) in ICONS {
        let path = status_folder.join(format!("{name}.svg"));
        fs::write(&path, text).with_context(|| format!("Icon {} not written", path.display()))?;
    }
    Ok(theme_path)
}
