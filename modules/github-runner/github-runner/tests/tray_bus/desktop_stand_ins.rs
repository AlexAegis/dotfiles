use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread,
};

use zbus::{
    blocking::{Connection, MessageIterator, connection::Builder},
    message::Type,
    zvariant::OwnedValue,
};

struct Watcher {
    items: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str) {
        self.items.lock().unwrap().push(service.to_owned());
    }
}

/// The summary and the body of one notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub summary: String,
    pub body: String,
}

type NotifyBody = (
    String,
    u32,
    String,
    String,
    String,
    Vec<String>,
    HashMap<String, OwnedValue>,
    i32,
);

fn record_notices(notifications: MessageIterator, shown: &Mutex<Vec<Shown>>) {
    for message in notifications.flatten() {
        let header = message.header();
        if message.message_type() != Type::MethodCall
            || header
                .member()
                .is_none_or(|member| member.as_str() != "Notify")
        {
            continue;
        }
        if let Ok((_, _, _, summary, body, _, _, _)) = message.body().deserialize::<NotifyBody>() {
            shown.lock().unwrap().push(Shown { summary, body });
        }
    }
}

/// The tray host and the notification server of the private session bus.
/// The server records each `Notify` and sends no answer.
pub struct DesktopStandIns {
    _watcher: Connection,
    _notifications: Connection,
    items: Arc<Mutex<Vec<String>>>,
    shown: Arc<Mutex<Vec<Shown>>>,
}

impl DesktopStandIns {
    pub fn start(address: &str) -> Self {
        let items = Arc::default();
        let shown = Arc::default();
        let watcher = Builder::address(address)
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .serve_at(
                "/StatusNotifierWatcher",
                Watcher {
                    items: Arc::clone(&items),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let notifications = Builder::address(address)
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .build()
            .unwrap();
        let notices = MessageIterator::from(&notifications);
        let recorded = Arc::clone(&shown);
        thread::spawn(move || record_notices(notices, &recorded));
        Self {
            _watcher: watcher,
            _notifications: notifications,
            items,
            shown,
        }
    }

    pub fn items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }

    pub fn shown(&self) -> Vec<Shown> {
        self.shown.lock().unwrap().clone()
    }
}
