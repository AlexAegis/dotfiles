//! The waiting prompts with their pings and the settings of the owner.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    alert_settings::{AlertSettings, CadencePreset},
    log_text::log_failure,
    ping_watch::PingWatch,
    queue_folder::{self, QueueFolder},
    session_groups::SessionGroups,
    tray_view::{EntryKind, TrayView},
};

/// How long the icon of a ping shows before the icon of what waits.
pub const FLASH_TIME: Duration = Duration::from_millis(400);

/// A session pings and counts for the tray after this time without a turn
/// and with nothing in flight. A session that its user answers sooner stays
/// quiet.
pub const IDLE_PING_AFTER: Duration = Duration::from_mins(1);
const NOTIFICATION_PING_PREFIX: &str = "notification-";

/// What the owner chose in the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenList,
    ToggleHighAlert,
    Mute(Duration),
    Unmute,
    SetCadence(CadencePreset),
    /// Stop the whole queue. The tray program carries it out.
    Quit,
}

/// The result of one read of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refreshed {
    /// What the tray shows.
    pub view: TrayView,
    /// The count of prompts, notifications and idle sessions of a ping that came.
    pub pinged: Option<usize>,
    /// True when the ping also brings the list to view.
    pub shows_list: bool,
}

#[derive(Debug)]
pub struct Alerts {
    queue: QueueFolder,
    settings: AlertSettings,
    settings_path: PathBuf,
    watch: PingWatch,
    pings: Receiver<(usize, bool)>,
    kinds: HashMap<String, EntryKind>,
    session_groups: SessionGroups,
    flash_until: Option<Instant>,
}

impl Alerts {
    /// Loads the settings from the path. Stores each change of them there.
    #[must_use]
    pub fn new(queue: QueueFolder, settings_path: PathBuf) -> Self {
        let settings = AlertSettings::load(&settings_path);
        let (ping_sender, pings) = mpsc::channel();
        Self {
            queue,
            settings,
            settings_path,
            watch: PingWatch::new(settings.cadence.cadence(), move |ping| {
                let has_non_notification = ping
                    .keys
                    .iter()
                    .any(|key| !key.starts_with(NOTIFICATION_PING_PREFIX));
                let _ = ping_sender.send((ping.keys.len(), has_non_notification));
            }),
            pings,
            kinds: HashMap::new(),
            session_groups: SessionGroups::default(),
            flash_until: None,
        }
    }

    #[must_use]
    pub fn queue(&self) -> &QueueFolder {
        &self.queue
    }

    #[must_use]
    pub fn settings(&self) -> AlertSettings {
        self.settings
    }

    /// Carries out a command of the tray. `Ok(true)` when it asks for the
    /// list. A setting that could not be stored still applies until the
    /// program ends.
    pub fn carry_out(&mut self, command: TrayCommand, now: SystemTime) -> Result<bool> {
        match command {
            TrayCommand::OpenList => return Ok(true),
            TrayCommand::Quit => {}
            TrayCommand::ToggleHighAlert => {
                self.settings.high_alert = !self.settings.high_alert;
                self.settings.store(&self.settings_path)?;
            }
            TrayCommand::SetCadence(preset) => {
                self.settings.cadence = preset;
                self.watch.set_cadence(preset.cadence());
                self.settings.store(&self.settings_path)?;
            }
            TrayCommand::Mute(time) => self.queue.mute_pings_until(now + time)?,
            TrayCommand::Unmute => self.queue.unmute_pings()?,
        }
        Ok(false)
    }

    /// Reads the queue, prunes expired notifications and pings when the cadence
    /// allows it, for each new prompt, notification and session that is idle
    /// for `IDLE_PING_AFTER`. A session pings one time for each time that it
    /// goes idle. A ping brings the list to view while no tray icon shows it,
    /// and under high alert when the batch includes a prompt or idle session.
    pub fn refresh(
        &mut self,
        now: Instant,
        clock: SystemTime,
        has_tray: bool,
    ) -> Result<Refreshed> {
        let muted_minutes = self
            .queue
            .pings_muted_until()
            .and_then(|until| queue_folder::muted_minutes(until, clock));
        log_failure(self.queue.remove_leftovers());
        let waiting = self.queue.waiting_ids()?;
        let waiting_set: HashSet<&str> = waiting.iter().map(String::as_str).collect();
        self.kinds.retain(|id, _| waiting_set.contains(id.as_str()));
        for id in &waiting {
            if !self.kinds.contains_key(id) {
                let kind = self
                    .queue
                    .tool_of(id)
                    .map_or(EntryKind::Permission, |tool| EntryKind::of_tool(&tool));
                self.kinds.insert(id.clone(), kind);
            }
        }
        let epoch = clock
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        self.queue.prune_notifications(epoch)?;
        let notifications = self.queue.notifications(epoch)?;
        self.queue.session_rows(&mut self.session_groups)?;
        let eligible: Vec<_> = self
            .session_groups
            .eligible(epoch, IDLE_PING_AFTER)
            .collect();
        let idle_sessions = eligible.len();
        let pinging_sessions = eligible.iter().filter_map(|period| period.ping_key());
        let pinging_notifications = notifications.iter().map(|listed| {
            format!(
                "{NOTIFICATION_PING_PREFIX}{}-{}",
                listed.key, listed.notification.incident_sent_at
            )
        });
        self.watch.refresh(
            waiting
                .into_iter()
                .chain(pinging_sessions)
                .chain(pinging_notifications)
                .collect(),
            now,
            muted_minutes.is_some(),
        );
        let ping_batch = self
            .pings
            .try_iter()
            .reduce(|(sum, other), (count, has_other)| (sum + count, other || has_other));
        let pinged = ping_batch.map(|(count, _)| count);
        let has_non_notification = ping_batch.is_some_and(|(_, has_other)| has_other);
        if pinged.is_some() {
            for period in eligible {
                period.note_ping();
            }
            self.flash_until = Some(now + FLASH_TIME);
        }
        Ok(Refreshed {
            view: TrayView {
                permissions: self.count(EntryKind::Permission),
                questions: self.count(EntryKind::Question),
                notifications: notifications.len(),
                idle_sessions,
                is_flashing: self.flash_left(now).is_some(),
                muted_minutes,
                settings: self.settings,
            },
            pinged,
            shows_list: pinged.is_some()
                && (!has_tray || (self.settings.high_alert && has_non_notification)),
        })
    }

    /// The time for which the icon of the last ping still shows at `now`.
    #[must_use]
    pub fn flash_left(&self, now: Instant) -> Option<Duration> {
        self.flash_until?
            .checked_duration_since(now)
            .filter(|left| !left.is_zero())
    }

    fn count(&self, kind: EntryKind) -> usize {
        self.kinds.values().filter(|found| **found == kind).count()
    }
}
