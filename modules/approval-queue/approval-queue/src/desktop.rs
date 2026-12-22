use crate::{
    command_center_window::{self, WindowClient},
    sound_player::{CANBERRA_PLAYER, LONGEST_PLAY, Reaped, SoundPlayer},
    tray_icons,
};
use anyhow::{Context, Result, ensure};
use command_center_api::tray::{CadencePreset, Notifier, SoundFeed, TrayCommand, TrayView};
use ksni::{
    MenuItem, OfflineReason, Status, ToolTip, Tray,
    blocking::TrayMethods,
    menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu},
};
use std::{
    env,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const REFRESH_INTERVAL: Duration = Duration::from_millis(500);
/// Long enough for a launched window to open.
const SCRIPT_KEEP_TIME: Duration = Duration::from_secs(10);
const SHORT_MUTE: Duration = Duration::from_mins(10);
const LONG_MUTE: Duration = Duration::from_hours(1);

struct QueueTray {
    view: TrayView,
    icon_theme_path: String,
    commands: Sender<TrayCommand>,
    /// False while no desktop service takes tray icons.
    has_host: Arc<AtomicBool>,
}

impl QueueTray {
    fn send(&self, command: TrayCommand) {
        let _ = self.commands.send(command);
    }

    fn item(label: &str, command: TrayCommand) -> MenuItem<Self> {
        StandardItem {
            label: label.to_owned(),
            activate: Box::new(move |tray: &mut Self| tray.send(command)),
            ..Default::default()
        }
        .into()
    }
}

impl Tray for QueueTray {
    fn id(&self) -> String {
        "approval-queue".to_owned()
    }

    fn title(&self) -> String {
        "Approval queue".to_owned()
    }

    fn icon_theme_path(&self) -> String {
        self.icon_theme_path.clone()
    }

    fn watcher_online(&self) {
        self.has_host.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        eprintln!("No desktop service takes the tray icon: {reason:?}");
        self.has_host.store(false, Ordering::Relaxed);
        true
    }

    fn icon_name(&self) -> String {
        self.view.icon_name().to_owned()
    }

    fn attention_icon_name(&self) -> String {
        self.icon_name()
    }

    fn status(&self) -> Status {
        if self.view.needs_attention() {
            Status::NeedsAttention
        } else {
            Status::Active
        }
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Approval queue".to_owned(),
            description: self.view.summary(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayCommand::OpenList);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let presets = CadencePreset::ALL;
        vec![
            Self::item("Open the list", TrayCommand::OpenList),
            MenuItem::Separator,
            CheckmarkItem {
                label: "High alert: a ping shows the list".to_owned(),
                checked: self.view.settings.high_alert,
                activate: Box::new(|tray: &mut Self| tray.send(TrayCommand::ToggleHighAlert)),
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "Mute the pings".to_owned(),
                submenu: vec![
                    Self::item("For 10 minutes", TrayCommand::Mute(SHORT_MUTE)),
                    Self::item("For 1 hour", TrayCommand::Mute(LONG_MUTE)),
                    StandardItem {
                        label: "Unmute".to_owned(),
                        enabled: self.view.muted_minutes.is_some(),
                        activate: Box::new(|tray: &mut Self| tray.send(TrayCommand::Unmute)),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "Cadence of the pings".to_owned(),
                submenu: vec![
                    RadioGroup {
                        selected: presets
                            .iter()
                            .position(|preset| *preset == self.view.settings.cadence)
                            .unwrap_or_default(),
                        select: Box::new(move |tray: &mut Self, index| {
                            if let Some(preset) = presets.get(index) {
                                tray.send(TrayCommand::SetCadence(*preset));
                            }
                        }),
                        options: presets
                            .iter()
                            .map(|preset| RadioItem {
                                label: preset.label().to_owned(),
                                ..Default::default()
                            })
                            .collect(),
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            Self::item("Quit: stop the queue", TrayCommand::Quit),
        ]
    }
}

pub fn run(mut alerts: impl Notifier, clients: &[WindowClient]) -> Result<()> {
    ensure!(!clients.is_empty(), "No window clients configured");
    for client in clients {
        ensure!(!client.caption.is_empty(), "Window client has no caption");
        ensure!(
            !client.start_command.is_empty(),
            "Window client has no start command"
        );
    }
    let runtime_folder =
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?);

    match alerts.sounds() {
        Ok(socket) => {
            thread::spawn(move || play_sounds(socket.as_ref()));
        }
        Err(error) => eprintln!("Sounds of the list not played: {error:#}"),
    }
    let (command_sender, commands) = mpsc::channel();
    let has_host = Arc::new(AtomicBool::new(true));
    let handle = tray_icons::write(&runtime_folder)
        .and_then(|icon_theme_path| {
            let tray = QueueTray {
                view: TrayView {
                    settings: alerts.settings(),
                    ..TrayView::default()
                },
                icon_theme_path: icon_theme_path.to_string_lossy().into_owned(),
                commands: command_sender,
                has_host: Arc::clone(&has_host),
            };
            Ok(tray.assume_sni_available(true).spawn()?)
        })
        .inspect_err(|error| eprintln!("Tray icon not shown: {error:#}"))
        .ok();
    let mut shown = None;
    let mut forget_script_at = None;
    let mut command = None;
    loop {
        let now = Instant::now();
        let has_tray = handle.as_ref().is_some_and(|handle| !handle.is_closed())
            && has_host.load(Ordering::Relaxed);

        let batch: Vec<_> = command
            .take()
            .into_iter()
            .chain(commands.try_iter())
            .collect();
        let update = alerts.refresh(&batch, has_tray);
        for error in update.errors {
            eprintln!("{error}");
        }
        if let Some(count) = update.pinged {
            eprintln!("Ping for {count} new prompts, notifications and idle sessions");
        }
        if let Some(view) = update.view
            && shown != Some(view)
            && let Some(handle) = &handle
        {
            handle.update(|tray| tray.view = view);
            shown = Some(view);
        }
        if let Some(activation) = update.activation {
            if let Err(error) =
                command_center_window::activate(activation, &runtime_folder, clients)
            {
                eprintln!("List not shown: {error:#}");
            }
            forget_script_at = Some(now + SCRIPT_KEEP_TIME);
        }
        if forget_script_at.is_some_and(|at| now >= at) {
            let _ = command_center_window::forget_script();
            forget_script_at = None;
        }

        let wait = update.wait;
        command = match commands.recv_timeout(wait) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                thread::sleep(wait);
                None
            }
        };
    }
}

fn play_sounds(socket: &dyn SoundFeed) {
    let mut player = SoundPlayer::new(CANBERRA_PLAYER);
    loop {
        let received = socket.receive();
        if player.reap(Instant::now()) == Reaped::Stopped {
            eprintln!("Sound player stopped after {} s", LONGEST_PLAY.as_secs());
        }
        match received {
            Ok(Some(request)) => {
                if let Err(error) = player.play(&request, Instant::now()) {
                    eprintln!("Sound {:?} not played: {error}", request.sound);
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("Socket of the sounds unreadable: {error}");
                thread::sleep(REFRESH_INTERVAL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use command_center_api::tray::{AlertSettings, TrayCommand, TrayUpdate};
    use std::{ffi::OsString, io};

    struct DummyNotifier;

    impl Notifier for DummyNotifier {
        fn settings(&self) -> AlertSettings {
            AlertSettings::default()
        }

        fn sounds(&self) -> io::Result<Box<dyn SoundFeed>> {
            unreachable!()
        }

        fn refresh(&mut self, _: &[TrayCommand], _: bool) -> TrayUpdate {
            unreachable!()
        }
    }

    #[test]
    fn should_reject_empty_clients_empty_caption_and_empty_command() {
        assert!(run(DummyNotifier, &[]).is_err());
        assert!(
            run(
                DummyNotifier,
                &[WindowClient {
                    caption: String::new(),
                    start_command: vec![OsString::from("true")],
                }],
            )
            .is_err()
        );
        assert!(
            run(
                DummyNotifier,
                &[WindowClient {
                    caption: "custom".to_owned(),
                    start_command: Vec::new(),
                }],
            )
            .is_err()
        );
    }
}
