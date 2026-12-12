use std::{
    process,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use zbus::{
    Message,
    blocking::{Connection, MessageIterator, connection::Builder},
    message::Type,
    zvariant::{OwnedObjectPath, Value},
};

/// The object path that the row names. It is not the escape of the unit
/// name, so a tray that builds the path itself reads nothing.
pub const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/stand_2din";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRow {
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub job_id: u32,
}

impl UnitRow {
    pub fn new(active_state: &str) -> Self {
        Self {
            load_state: "loaded".to_owned(),
            active_state: active_state.to_owned(),
            sub_state: "running".to_owned(),
            job_id: 0,
        }
    }
}

/// One method call that the stand-in got, such as
/// `StartUnit(aegis-runner.service, replace)`, with the flags of its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCall {
    pub path: String,
    pub text: String,
    pub flags: u8,
}

/// What the stand-in answers. Each field is set by the case.
#[derive(Debug, Default)]
pub struct SystemdState {
    pub row: Option<UnitRow>,
    pub main_pid: u32,
    pub n_restarts: u32,
    pub start_monotonic_micros: u64,
    pub next_error: Option<(String, String)>,
    pub silent_methods: Vec<String>,
    pub calls: Vec<RecordedCall>,
}

enum Answer {
    Nothing,
    Error(String, String),
    Rows(Option<UnitRow>),
    JobPath,
    Empty,
    Property(Value<'static>),
}

/// `org.freedesktop.systemd1` on the private system bus, which answers
/// each call by hand, so that a case can hold an answer back.
pub struct SystemdStandIn {
    state: Arc<Mutex<SystemdState>>,
}

impl SystemdStandIn {
    pub fn start(address: &str, state: SystemdState) -> Self {
        let connection = Builder::address(address)
            .unwrap()
            .name("org.freedesktop.systemd1")
            .unwrap()
            .build()
            .unwrap();
        let calls = MessageIterator::from(&connection);
        let state = Arc::new(Mutex::new(state));
        let shared = Arc::clone(&state);
        thread::spawn(move || serve(&connection, calls, &shared));
        Self { state }
    }

    pub fn state(&self) -> MutexGuard<'_, SystemdState> {
        self.state.lock().unwrap()
    }

    pub fn calls(&self) -> Vec<RecordedCall> {
        self.state().calls.clone()
    }

    pub fn call_texts(&self) -> Vec<String> {
        self.calls().into_iter().map(|call| call.text).collect()
    }
}

fn serve(connection: &Connection, calls: MessageIterator, state: &Mutex<SystemdState>) {
    for message in calls {
        let Ok(message) = message else {
            return;
        };
        if message.message_type() != Type::MethodCall {
            continue;
        }
        let answer = state.lock().unwrap().answer(&message);
        let header = message.header();
        let sent = match answer {
            Answer::Nothing => Ok(()),
            Answer::Error(name, text) => connection.reply_error(&header, name.as_str(), &(text,)),
            Answer::Rows(row) => connection.reply(&header, &(rows(row),)),
            Answer::JobPath => connection.reply(
                &header,
                &(OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/7").unwrap(),),
            ),
            Answer::Empty => connection.reply(&header, &()),
            Answer::Property(value) => connection.reply(&header, &(value,)),
        };
        if sent.is_err() {
            return;
        }
    }
}

type Row = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

fn rows(row: Option<UnitRow>) -> Vec<Row> {
    let root = || OwnedObjectPath::try_from("/").unwrap();
    row.into_iter()
        .map(|row| {
            (
                "aegis-runner.service".to_owned(),
                "Aegis runner".to_owned(),
                row.load_state,
                row.active_state,
                row.sub_state,
                String::new(),
                OwnedObjectPath::try_from(UNIT_PATH).unwrap(),
                row.job_id,
                String::new(),
                root(),
            )
        })
        .collect()
}

impl SystemdState {
    fn answer(&mut self, message: &Message) -> Answer {
        let header = message.header();
        let member = header.member().map_or_default(ToString::to_string);
        let path = header.path().map_or_default(ToString::to_string);
        let body = message.body();
        let text = match member.as_str() {
            "ListUnitsByPatterns" => body
                .deserialize::<(Vec<String>, Vec<String>)>()
                .map(|(states, patterns)| format!("{member}({states:?}, {patterns:?})")),
            "StartUnit" | "StopUnit" | "RestartUnit" | "Get" => body
                .deserialize::<(String, String)>()
                .map(|(first, second)| format!("{member}({first}, {second})")),
            "KillUnit" => body
                .deserialize::<(String, String, i32)>()
                .map(|(unit, whom, signal)| format!("{member}({unit}, {whom}, {signal})")),
            _ => Ok(member.clone()),
        }
        .map_err(|error| format!("{member}: {error}"));
        self.calls.push(RecordedCall {
            path: path.clone(),
            text: text.clone().unwrap_or_else(|error| error.clone()),
            flags: header.primary().flags().bits(),
        });
        let text = match text {
            Ok(text) => text,
            Err(error) => {
                return Answer::Error("org.freedesktop.DBus.Error.InvalidArgs".to_owned(), error);
            }
        };
        if self.silent_methods.contains(&member) {
            return Answer::Nothing;
        }
        match (member.as_str(), path.as_str()) {
            ("ListUnitsByPatterns", MANAGER_PATH) => Answer::Rows(self.row.clone()),
            ("StartUnit" | "StopUnit" | "RestartUnit" | "KillUnit", MANAGER_PATH) => {
                match self.next_error.take() {
                    Some((name, text)) => Answer::Error(name, text),
                    None if member == "KillUnit" => Answer::Empty,
                    None => Answer::JobPath,
                }
            }
            ("Get", UNIT_PATH) if text.starts_with("Get(org.freedesktop.systemd1.Service, ") => {
                self.property(&text)
            }
            _ => Answer::Error(
                "org.freedesktop.DBus.Error.UnknownMethod".to_owned(),
                format!("stand-in has no {text} at {path}"),
            ),
        }
    }

    fn property(&self, text: &str) -> Answer {
        match text.trim_start_matches("Get(org.freedesktop.systemd1.Service, ") {
            "MainPID)" => Answer::Property(Value::U32(self.main_pid)),
            "NRestarts)" => Answer::Property(Value::U32(self.n_restarts)),
            "ExecMainStartTimestampMonotonic)" => {
                Answer::Property(Value::U64(self.start_monotonic_micros))
            }
            other => Answer::Error(
                "org.freedesktop.DBus.Error.UnknownProperty".to_owned(),
                format!("stand-in has no property {other}"),
            ),
        }
    }
}

impl SystemdState {
    /// A loaded unit in this state. A unit that is not `inactive` or
    /// `failed` has the test process as its main process, started 10
    /// minutes ago.
    pub fn unit(row: UnitRow) -> Self {
        let has_process = !matches!(row.active_state.as_str(), "inactive" | "failed");
        let started = github_runner::clock::monotonic().saturating_sub(Duration::from_mins(10));
        Self {
            row: Some(row),
            main_pid: if has_process { process::id() } else { 0 },
            start_monotonic_micros: if has_process {
                u64::try_from(started.as_micros()).unwrap()
            } else {
                0
            },
            ..Self::default()
        }
    }

    pub fn active() -> Self {
        Self::unit(UnitRow::new("active"))
    }
}
