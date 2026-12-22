#[cfg(test)]
use crate::Board;
use crate::{Client, feed::Feed, queue};
use command_center_api::{Window, review::millis_of};
use rune::{App, AppSpec, QuitCleanup, Tx, Waker};
use std::{
    ffi::OsString,
    io::{self, Write},
    time::{Duration, SystemTime},
};

#[cfg(any(test, feature = "devtools"))]
use crate::scenes;
#[cfg(test)]
mod tests;

pub const APP_ID: &str = "io.github.alexaegis.aegis_command_center";
pub const TITLE: &str = "aegis_command_center";
const SIZE: (f32, f32) = (1240.0, 800.0);
const CLEANUP: Duration = Duration::from_millis(2500);

#[derive(Default)]
pub(crate) enum Connection {
    Starting(Window),
    Connected(Feed),
    #[default]
    Offline,
}

fn setup(client: &mut Client, wake: Waker) {
    if !matches!(client.connection, Connection::Starting(_)) {
        return;
    }
    if let Connection::Starting(window) =
        std::mem::replace(&mut client.connection, Connection::Offline)
    {
        match Feed::start(window, wake, |line| {
            let _ = writeln!(std::io::stderr(), "{line}");
        }) {
            Ok(feed) => {
                client.commands = Some(feed.commands.clone());
                client.connection = Connection::Connected(feed);
            }
            Err(error) => {
                let mut snapshot = command_center_api::Snapshot {
                    stale: true,
                    ..Default::default()
                };
                snapshot
                    .errors
                    .push(format!("Cannot start queue reader: {error}"));
                client.board.poll(
                    0.0,
                    0,
                    0,
                    Some(command_center_api::Update {
                        snapshot: Some(snapshot),
                        ..Default::default()
                    }),
                );
            }
        }
    }
}

fn poll(client: &mut Client, clock: f64, tx: &mut Tx) -> bool {
    if client.board.gestures.closing() {
        return false;
    }
    client.buttons.poll();
    let (now, update) = match &client.connection {
        Connection::Connected(feed) => (millis_of(SystemTime::now()), feed.take()),
        _ => (client.board.newest().map_or(0, |p| p.now_millis), None),
    };
    let blocked = client.board.text_blocked();
    let editing = client.board.editing();
    let visible = tx.window_visible();
    let mut changed = if visible {
        client
            .board
            .poll(clock, rune::commit_generation(), now, update)
            | client.buttons.take_instructions_changed()
    } else {
        client.board.hidden(clock, now, update)
    };
    if editing && !client.board.editing() {
        client.editor = rune::TextEdit::default();
        tx.blur();
    } else if editing && blocked && !client.board.text_blocked() {
        tx.focus("draft", false);
        changed = true;
    }
    if visible
        && let Some(delay) = client.board.next_wake()
        && (matches!(client.connection, Connection::Connected(_))
            || editing
            || client.board.gestures.shake.is_some())
    {
        tx.wake_after(delay);
    }
    changed
}

fn cleanup(client: &mut Client, token: QuitCleanup, _: &mut Tx) {
    match std::mem::replace(&mut client.connection, Connection::Offline) {
        Connection::Connected(feed) => {
            feed.close(client.board.gestures.pending(), move || token.finish());
        }
        _ => token.finish(),
    }
}

fn window_event(client: &mut Client, event: &rune::WindowEvent, tx: &mut Tx) -> bool {
    match event {
        rune::WindowEvent::PointerButton {
            button, pressed, ..
        } => {
            client.buttons.transition(*button, *pressed, tx);
            false
        }
        rune::WindowEvent::Touch { id, phase, .. } => {
            client.buttons.touch(*id, *phase, tx);
            false
        }
        rune::WindowEvent::Focused(false) => client.buttons.lost_focus(),
        _ => false,
    }
}

fn app(connection: Connection) -> App<Client> {
    let mut spec = AppSpec::without_init(TITLE, SIZE, queue);
    spec.setup = Some(setup);
    spec.poll = Some(poll);
    #[cfg(any(test, feature = "devtools"))]
    {
        spec.scenes = scenes::SCENES;
    }
    App::new(spec)
        .with_state(Client {
            buttons: if matches!(connection, Connection::Offline) {
                crate::buttons::Buttons::default()
            } else {
                crate::buttons::Buttons::native()
            },
            connection,
            ..Client::default()
        })
        .on_window_event(window_event)
        .on_key_capture(Client::key_down)
        .on_key_up_capture(Client::key_up)
        .on_ime(Client::ime)
        .on_quit(|client, _| {
            client.board.gestures.close();
            client.commands = None;
        })
        .on_quit_cleanup(CLEANUP, cleanup)
}

#[cfg(feature = "devtools")]
#[must_use]
pub fn headless(window: Window) -> rune::Runtime<Client> {
    let mut rt =
        app(Connection::Starting(window)).headless_runtime(SIZE, rune::Env::new(true, 1.0));
    rt.state.buttons = crate::buttons::Buttons::default();
    rt
}

fn connect<E: From<io::Error>>(
    headless: bool,
    mut args: impl Iterator<Item = OsString>,
    first_instance: impl FnOnce() -> bool,
    open: impl FnOnce() -> Result<Window, E>,
) -> Result<Option<Connection>, E> {
    if !cfg!(all(feature = "devtools", debug_assertions)) && args.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The desktop client takes no arguments. Use a debug build with rune-devtools for previews.",
        ).into());
    }
    if headless
        || args.any(|arg| {
            arg == "--scene"
                || arg == "--list-scenes"
                || arg.as_encoded_bytes().starts_with(b"--scene=")
        })
    {
        return Ok(Some(Connection::Offline));
    }
    if !first_instance() {
        return Ok(None);
    }
    Ok(Some(Connection::Starting(open()?)))
}

/// Run Rune headless requests and scenes offline in debug builds with `devtools`.
/// Other builds reject arguments. For a desktop launch, return without opening
/// a window or subscription if `rune::single_instance` returns false.
pub fn run<E: From<io::Error>>(open: impl FnOnce() -> Result<Window, E>) -> Result<(), E> {
    rune::set_app_id(APP_ID);
    if let Some(connection) = connect(
        rune::is_headless(),
        std::env::args_os().skip(1),
        || rune::single_instance(APP_ID),
        open,
    )? {
        app(connection).run();
    }
    Ok(())
}
