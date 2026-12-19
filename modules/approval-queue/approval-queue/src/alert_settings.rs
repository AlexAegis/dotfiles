//! The settings of the tray menu and their file.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result};
pub use command_center_api::tray::{AlertSettings, CadencePreset};
use ping_throttle::Cadence;

use crate::{locked_files::store_by_rename, ping_watch::CADENCE};

pub trait PingCadence {
    fn cadence(self) -> Cadence;
}

impl PingCadence for CadencePreset {
    fn cadence(self) -> Cadence {
        match self {
            Self::Often => Cadence {
                quiet_time: Duration::from_secs(10),
                batch_size: 2,
                longest_wait: Duration::from_secs(30),
            },
            Self::Normal => CADENCE,
            Self::Seldom => Cadence {
                quiet_time: Duration::from_mins(2),
                batch_size: 8,
                longest_wait: Duration::from_mins(10),
            },
        }
    }
}

pub trait SettingsFile: Sized {
    fn load(path: &Path) -> Self;
    fn store(&self, path: &Path) -> Result<()>;
}

impl SettingsFile for AlertSettings {
    /// The stored settings. The defaults when the file is missing or has
    /// another form.
    fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn store(&self, path: &Path) -> Result<()> {
        store_by_rename(path, &serde_json::to_vec(self)?)
            .with_context(|| format!("Settings {} not stored", path.display()))?;
        Ok(())
    }
}
