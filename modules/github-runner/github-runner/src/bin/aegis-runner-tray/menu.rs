use std::sync::mpsc::Sender;

use github_runner::tray::{
    commands::{TrayCommand, UnitCommand},
    look::{FailReason, RunnerLook},
    view::{TrayView, icon_name},
};
use ksni::{
    MenuItem, OfflineReason, Status, ToolTip, Tray,
    menu::{StandardItem, SubMenu},
};

const TITLE: &str = "Aegis runner";

/// The tray item. Its menu has one fixed structure, so that ksni keeps the
/// IDs of the items; each handler only sends its command to the loop.
pub struct RunnerTray {
    pub view: TrayView,
    pub icon_theme_path: String,
    pub commands: Sender<TrayCommand>,
}

impl RunnerTray {
    fn item(&self, label: String, command: TrayCommand, visible: bool) -> MenuItem<Self> {
        StandardItem {
            label,
            enabled: self.view.enabled(command),
            visible,
            activate: Box::new(move |tray: &mut Self| {
                let _ = tray.commands.send(command);
            }),
            ..Default::default()
        }
        .into()
    }

    fn job_items(&self) -> Vec<MenuItem<Self>> {
        self.view
            .job_items()
            .iter()
            .enumerate()
            .map(|(slot, job)| {
                self.item(job.label.clone(), TrayCommand::OpenSlot(slot), job.visible)
            })
            .collect()
    }
}

impl Tray for RunnerTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "aegis-runner".to_owned()
    }

    fn title(&self) -> String {
        TITLE.to_owned()
    }

    fn icon_theme_path(&self) -> String {
        self.icon_theme_path.clone()
    }

    fn icon_name(&self) -> String {
        self.view.icon_name()
    }

    /// The icon that a host may show in place of the icon name while the
    /// status is `NeedsAttention`.
    fn attention_icon_name(&self) -> String {
        icon_name(&RunnerLook::Failed(FailReason::UnitFailed), 0)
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
            title: TITLE.to_owned(),
            description: self.view.tooltip(),
            ..Default::default()
        }
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        eprintln!("No desktop service takes the tray icon: {reason:?}");
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = vec![
            StandardItem {
                label: self.view.header(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            SubMenu {
                label: self.view.jobs_label(),
                enabled: self.view.job_count() > 0,
                submenu: self.job_items(),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
        ];
        items.extend(UnitCommand::ALL.map(|command| {
            let command = TrayCommand::Unit(command);
            self.item(self.view.label(command), command, true)
        }));
        items.push(MenuItem::Separator);
        items.push(self.item(
            self.view.label(TrayCommand::ShowLogs),
            TrayCommand::ShowLogs,
            true,
        ));
        items
    }
}
