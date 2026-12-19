use crate::float_in_sound::SoundRequest;
use serde::{Deserialize, Serialize};
use std::{io, time::Duration};

/// How often pings come: a named set of cadence values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CadencePreset {
    Often,
    #[default]
    Normal,
    Seldom,
}

impl CadencePreset {
    pub const ALL: [Self; 3] = [Self::Often, Self::Normal, Self::Seldom];

    /// The text of the preset in a menu.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Often => "Often: 10 s quiet, then 2 prompts or 30 s",
            Self::Normal => "Normal: 30 s quiet, then 4 prompts or 2 min",
            Self::Seldom => "Seldom: 2 min quiet, then 8 prompts or 10 min",
        }
    }
}

/// What a ping does and how often pings come. The owner changes it in the
/// menu of the tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertSettings {
    /// A ping also brings the list to view. Without it, a ping only changes
    /// the tray icon, while one shows.
    pub high_alert: bool,
    pub cadence: CadencePreset,
}

/// What the owner chose in the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenList,
    ToggleHighAlert,
    Mute(Duration),
    Unmute,
    SetCadence(CadencePreset),
    /// Stop the queue.
    Quit,
}

/// What the tray icon and its menu show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayView {
    pub permissions: usize,
    pub questions: usize,
    pub notifications: usize,
    /// The sessions that are idle for the time after which they ping.
    pub idle_sessions: usize,
    /// True for the short time after a ping.
    pub is_flashing: bool,
    /// The minutes that a mute still lasts.
    pub muted_minutes: Option<u64>,
    pub settings: AlertSettings,
}

impl TrayView {
    /// The name of the icon in the icon theme. Priority order is flash,
    /// permission, question, notification, idle session and empty.
    #[must_use]
    pub fn icon_name(&self) -> &'static str {
        if self.is_flashing {
            "approval-queue-flash"
        } else if self.permissions > 0 {
            "approval-queue-permission"
        } else if self.questions > 0 {
            "approval-queue-question"
        } else if self.notifications > 0 {
            "approval-queue-notification"
        } else if self.idle_sessions > 0 {
            "approval-queue-idle"
        } else {
            "approval-queue-empty"
        }
    }

    /// True while a prompt or notification waits or a ping shows. The desktop
    /// then shows the icon also when it hides idle icons, and can animate it.
    /// An idle session pings one time and then only shows in the icon: it can
    /// stay idle for hours.
    #[must_use]
    pub fn needs_attention(&self) -> bool {
        self.is_flashing || self.permissions > 0 || self.questions > 0 || self.notifications > 0
    }

    /// One line on what waits, for the tooltip.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.permissions > 0 {
            parts.push(format!("permission prompts: {}", self.permissions));
        }
        if self.questions > 0 {
            parts.push(format!("questions: {}", self.questions));
        }
        if self.notifications > 0 {
            parts.push(format!("notifications: {}", self.notifications));
        }
        if self.idle_sessions > 0 {
            parts.push(format!("idle sessions: {}", self.idle_sessions));
        }
        if parts.is_empty() {
            parts.push("nothing waits".to_owned());
        }
        if let Some(minutes) = self.muted_minutes {
            parts.push(format!("pings muted for {minutes} min"));
        }
        if self.settings.high_alert {
            parts.push("high alert".to_owned());
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Focus,
    Launch,
}

pub struct TrayUpdate {
    pub view: Option<TrayView>,
    pub activation: Option<Activation>,
    pub pinged: Option<usize>,
    pub errors: Vec<String>,
    pub wait: Duration,
}

pub trait Notifier {
    fn settings(&self) -> AlertSettings;
    fn refresh(&mut self, commands: &[TrayCommand], has_host: bool) -> TrayUpdate;
    fn sounds(&self) -> io::Result<Box<dyn SoundFeed>>;
}

pub trait SoundFeed: Send {
    fn receive(&self) -> io::Result<Option<SoundRequest>>;
}
