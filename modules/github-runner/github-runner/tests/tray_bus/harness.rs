use std::{
    collections::HashMap,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use github_runner::{
    runtime_state::{IdleStatus, StatusMode, StatusSnapshot, write_status_atomic},
    slot::state::SlotState,
};
use tempfile::TempDir;
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, connection::Builder},
    message::Type,
    zvariant::{OwnedValue, Value},
};

use crate::{
    desktop_stand_ins::DesktopStandIns,
    executable_script::write_executable_out_of_process,
    systemd_stand_in::{SystemdStandIn, SystemdState},
};

pub const WAIT: Duration = Duration::from_secs(10);
const MENU: &str = "com.canonical.dbusmenu";

type LayoutItem = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
type ToolTipValue = (String, Vec<(i32, i32, Vec<u8>)>, String, String);

/// Waits up to `within` for `found` to return a value.
pub fn until<T>(within: Duration, mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(value) = found() {
            return value;
        }
        assert!(Instant::now() < deadline, "Waited {within:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// One item of the menu, with the properties that the cases read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuNode {
    pub id: i32,
    pub label: String,
    pub visible: bool,
    pub enabled: bool,
    pub children: Vec<MenuNode>,
}

impl MenuNode {
    pub fn find(&self, label_start: &str) -> Option<&Self> {
        if self.label.starts_with(label_start) {
            return Some(self);
        }
        self.children
            .iter()
            .find_map(|child| child.find(label_start))
    }
}

fn menu_node(
    id: i32,
    properties: &HashMap<String, OwnedValue>,
    children: Vec<OwnedValue>,
) -> MenuNode {
    let flag = |name: &str| {
        !matches!(
            properties.get(name).map(|value| &**value),
            Some(Value::Bool(false))
        )
    };
    let label = match properties.get("label").map(|value| &**value) {
        Some(Value::Str(text)) => text.to_string(),
        _ => String::new(),
    };
    MenuNode {
        id,
        label,
        visible: flag("visible"),
        enabled: flag("enabled"),
        children: children
            .into_iter()
            .map(|child| {
                let (id, properties, children): LayoutItem = Value::from(child).try_into().unwrap();
                menu_node(id, &properties, children)
            })
            .collect(),
    }
}

fn start_bus(socket: &Path) -> Child {
    let mut bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address=unix:path={}", socket.display()))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    until(Duration::from_secs(5), || {
        let exited = bus.try_wait().unwrap();
        assert_eq!(
            exited, None,
            "dbus-daemon made no socket. These tests need unix sockets."
        );
        socket.exists().then_some(())
    });
    bus
}

fn address(socket: &Path) -> String {
    format!("unix:path={}", socket.display())
}

/// The tray program with a private session bus and a private system bus.
pub struct TrayRun {
    pub folder: TempDir,
    pub systemd: SystemdStandIn,
    pub desktop: DesktopStandIns,
    client: Connection,
    tray: Child,
    session_bus: Child,
    system_bus: Child,
}

impl Drop for TrayRun {
    fn drop(&mut self) {
        for process in [&mut self.tray, &mut self.session_bus, &mut self.system_bus] {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

impl TrayRun {
    /// Starts the tray with this systemd state. The stand-in `systemd-run`
    /// exits with `run_exit`.
    pub fn start(systemd: SystemdState, run_exit: i32) -> Self {
        let folder = TempDir::new().unwrap();
        let session_socket = folder.path().join("session-bus");
        let system_socket = folder.path().join("system-bus");
        let session_bus = start_bus(&session_socket);
        let system_bus = start_bus(&system_socket);
        let desktop = DesktopStandIns::start(&address(&session_socket));
        let systemd = SystemdStandIn::start(&address(&system_socket), systemd);
        let programs = folder.path().join("programs");
        fs::create_dir(&programs).unwrap();
        write_executable_out_of_process(
            &programs.join("systemd-run"),
            &format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >>\"$RUN_CALLS\"\nexit {run_exit}\n"),
        );
        let tray = Command::new(env!("CARGO_BIN_EXE_aegis-runner-tray"))
            .arg("--status-file")
            .arg(folder.path().join("status.json"))
            .env_clear()
            .env("XDG_RUNTIME_DIR", folder.path())
            .env("DBUS_SESSION_BUS_ADDRESS", address(&session_socket))
            .env("DBUS_SYSTEM_BUS_ADDRESS", address(&system_socket))
            .env("PATH", &programs)
            .env("RUN_CALLS", folder.path().join("run-calls"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(folder.path().join("stderr")).unwrap())
            .spawn()
            .unwrap();
        let client = Builder::address(address(&session_socket).as_str())
            .unwrap()
            .build()
            .unwrap();
        let run = Self {
            folder,
            systemd,
            desktop,
            client,
            tray,
            session_bus,
            system_bus,
        };
        until(WAIT, || run.desktop.items().pop());
        run
    }

    fn name(&self) -> String {
        self.desktop.items().pop().unwrap()
    }

    fn item_property(&self, property: &str) -> Option<Value<'static>> {
        let reply = self
            .client
            .call_method(
                Some(self.name().as_str()),
                "/StatusNotifierItem",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.kde.StatusNotifierItem", property),
            )
            .ok()?;
        let value: OwnedValue = reply.body().deserialize().ok()?;
        Some(Value::from(value))
    }

    pub fn icon(&self) -> Option<String> {
        String::try_from(self.item_property("IconName")?).ok()
    }

    pub fn attention_icon(&self) -> Option<String> {
        String::try_from(self.item_property("AttentionIconName")?).ok()
    }

    /// The title and the description of the `ToolTip` property.
    pub fn tooltip(&self) -> Option<(String, String)> {
        let (_, _, title, description): ToolTipValue =
            self.item_property("ToolTip")?.try_into().ok()?;
        Some((title, description))
    }

    pub fn wait_for_icon(&self, within: Duration, matches: impl Fn(&str) -> bool) -> String {
        until(within, || self.icon().filter(|icon| matches(icon)))
    }

    pub fn menu(&self) -> MenuNode {
        let reply = self
            .client
            .call_method(
                Some(self.name().as_str()),
                "/MenuBar",
                Some(MENU),
                "GetLayout",
                &(0_i32, -1_i32, Vec::<String>::new()),
            )
            .unwrap();
        let (_, (id, properties, children)): (u32, LayoutItem) =
            reply.body().deserialize().unwrap();
        menu_node(id, &properties, children)
    }

    pub fn item_id(&self, label_start: &str) -> i32 {
        until(WAIT, || self.menu().find(label_start).map(|node| node.id))
    }

    pub fn click_id(&self, id: i32) {
        self.client
            .call_method(
                Some(self.name().as_str()),
                "/MenuBar",
                Some(MENU),
                "Event",
                &(id, "clicked", Value::from(""), 0_u32),
            )
            .unwrap();
    }

    pub fn click(&self, label_start: &str) {
        self.click_id(self.item_id(label_start));
    }

    /// Counts the `LayoutUpdated` signals of the menu from now on.
    pub fn count_layout_updates(&self) -> Arc<AtomicUsize> {
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(MENU)
            .unwrap()
            .member("LayoutUpdated")
            .unwrap()
            .build();
        let signals = MessageIterator::for_match_rule(rule, &self.client, None).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&count);
        thread::spawn(move || {
            for _ in signals {
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        count
    }

    /// Writes a status file of the test process, which the stand-in names
    /// as the main process.
    pub fn write_status(&self, mode: StatusMode, slots: &[SlotState], drain_only_signal: bool) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut snapshot =
            StatusSnapshot::from_supervisor(mode, slots, now, false, IdleStatus::default());
        snapshot.drain_only_signal = drain_only_signal;
        write_status_atomic(&self.status_path(), &snapshot).unwrap();
    }

    fn status_path(&self) -> PathBuf {
        self.folder.path().join("status.json")
    }

    pub fn run_calls(&self) -> Vec<String> {
        fs::read_to_string(self.folder.path().join("run-calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn stderr(&self) -> String {
        fs::read_to_string(self.folder.path().join("stderr")).unwrap_or_default()
    }

    pub fn stop_system_bus(&mut self) {
        let _ = self.system_bus.kill();
        let _ = self.system_bus.wait();
    }

    pub fn wait_for_exit(&mut self, within: Duration) -> ExitStatus {
        until(within, || self.tray.try_wait().unwrap())
    }
}
