use std::{
    env, io, panic,
    path::Path,
    process::ExitCode,
    thread,
    time::{Instant, SystemTime},
};

use anyhow::{Context, Result, ensure};
use approval_queue::{
    command_center_page::CommandCenterPage, command_center_window, input_wait::InputWait,
    keyboard_modes::PushedKeyReleaseFlags, list_actions, list_clock::ListClock,
    list_pass::list_pass, list_state::ListState, queue_folder::QueueFolder,
    sound_socket::send_sound, terminal_event::take_event,
};
use ratatui::{
    DefaultTerminal,
    crossterm::{
        event::{
            self, DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste,
            EnableFocusChange,
        },
        execute,
        terminal::{self, SetTitle},
    },
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    ensure!(
        env::args_os().len() == 1,
        "Usage: aegis_command_center (no arguments; shows the command center)"
    );
    let runtime_folder = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    let queue = QueueFolder::in_runtime_folder(Path::new(&runtime_folder));
    queue.create()?;
    let _open_list = queue.open_list()?;
    let mut terminal = ratatui::try_init().context("Terminal not usable")?;
    let reports_key_releases = matches!(terminal::supports_keyboard_enhancement(), Ok(true));
    let modes = ListModes::turn_on(reports_key_releases);
    let result = show(&mut terminal, &queue, &modes);
    drop(modes);
    ratatui::restore();
    result
}

/// The terminal modes of the list. They end with the value, also when the
/// list panics.
struct ListModes {
    reports_key_releases: bool,
    key_release_flags: PushedKeyReleaseFlags,
}

impl ListModes {
    fn turn_on(reports_key_releases: bool) -> Self {
        let key_release_flags = PushedKeyReleaseFlags::default();
        // A terminal without this mode sends pasted text as keys
        let _ = execute!(io::stdout(), EnableBracketedPaste);
        // The list starts its quiet time when its window gets the focus
        let _ = execute!(io::stdout(), EnableFocusChange);
        // The window title by which approval-queue-notify finds the list
        let _ = execute!(io::stdout(), SetTitle(command_center_window::TITLE));
        if reports_key_releases {
            let pushed = key_release_flags.clone();
            let restore_on_panic = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                let _ = pushed.follow(false, &mut io::stdout());
                restore_on_panic(info);
            }));
        }
        Self {
            reports_key_releases,
            key_release_flags,
        }
    }

    fn follow_text_fields(&self, state: &ListState) {
        let _ = self
            .key_release_flags
            .follow(state.wants_key_release_flags(), &mut io::stdout());
    }
}

impl Drop for ListModes {
    fn drop(&mut self) {
        if !thread::panicking() {
            let _ = self.key_release_flags.follow(false, &mut io::stdout());
        }
        let _ = execute!(io::stdout(), DisableFocusChange);
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        // A shell that sets no title of its own would keep the title of the list
        let _ = execute!(io::stdout(), SetTitle(""));
    }
}

fn show(terminal: &mut DefaultTerminal, queue: &QueueFolder, modes: &ListModes) -> Result<()> {
    let mut state = ListState::default();
    if modes.reports_key_releases {
        state.expect_key_releases();
    }
    let mut clock = ListClock::default();
    let mut input_wait = InputWait::starting_at(Instant::now());
    let page = CommandCenterPage::Queue;
    loop {
        modes.follow_text_fields(&state);
        let wait = list_pass(
            terminal,
            page,
            queue,
            &mut state,
            &mut clock,
            Instant::now,
            SystemTime::now,
        )?;
        for sound in state.take_sounds() {
            let _ = send_sound(queue.sound_socket(), &sound);
        }
        let Some(keys_queued_since) = input_wait.wait_for_input(wait, event::poll, Instant::now)?
        else {
            continue;
        };
        state.note_keys_queued_since(keys_queued_since);
        if let Some(action) = take_event(&mut state, event::read()?, Instant::now())
            && list_actions::carry_out(action, queue, &mut state, SystemTime::now())
        {
            return Ok(());
        }
    }
}
