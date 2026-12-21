use crate::{Board, feed::Feed, queue};
use command_center_api::{Window, review::millis_of};
use rune::{App, AppSpec, QuitCleanup, Tx, Waker};
use std::{
    ffi::OsString,
    io::{self, Write},
    time::{Duration, SystemTime},
};

#[cfg(any(test, feature = "devtools"))]
mod scenes;
#[cfg(test)]
mod tests;

const APP_ID: &str = "io.github.alexaegis.aegis_command_center_rune";
const SIZE: (f32, f32) = (1240.0, 800.0);
const CLEANUP: Duration = Duration::from_millis(2500);

enum Connection {
    Starting(Window),
    Connected(Feed),
    Offline,
}

struct Client {
    board: Board,
    connection: Connection,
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
            Ok(feed) => client.connection = Connection::Connected(feed),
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
    let Connection::Connected(feed) = &client.connection else {
        return false;
    };
    let now = millis_of(SystemTime::now());
    let update = feed.take();
    if !tx.window_visible() {
        return client.board.hidden(now, update);
    }
    let changed = client
        .board
        .poll(clock, rune::commit_generation(), now, update);
    if let Some(delay) = client.board.next_wake() {
        tx.wake_after(delay);
    }
    changed
}

fn cleanup(client: &mut Client, token: QuitCleanup, _: &mut Tx) {
    match std::mem::replace(&mut client.connection, Connection::Offline) {
        Connection::Connected(feed) => feed.close(Vec::new(), move || token.finish()),
        _ => token.finish(),
    }
}

fn app(connection: Connection) -> App<Client> {
    let mut spec =
        AppSpec::without_init("aegis_command_center_rune", SIZE, |client: &Client, cx| {
            queue(&client.board, cx.window_size().0, |client: &mut Client| {
                &mut client.board
            })
        });
    spec.setup = Some(setup);
    spec.poll = Some(poll);
    #[cfg(any(test, feature = "devtools"))]
    {
        spec.scenes = scenes::SCENES;
    }
    App::new(spec)
        .with_state(Client {
            board: Board::default(),
            connection,
        })
        .tab_visits_controls(true)
        .on_quit_cleanup(CLEANUP, cleanup)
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
