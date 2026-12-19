use crate::{
    command_center_page::CommandCenterPage, input_wait::InputWait,
    keyboard_modes::PushedKeyReleaseFlags, list_actions::Delivery, list_clock::ListClock,
    list_input::take_input, list_pass::list_pass, list_state::ListState,
};
use anyhow::{Context, Result, ensure};
use command_center_api::{Command, Window};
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
use std::{
    env, io, panic, thread,
    time::{Duration, Instant, SystemTime},
};

pub fn run(window: Window, title: &str) -> Result<()> {
    ensure!(
        env::args_os().len() == 1,
        "Usage: aegis_command_center (no arguments; shows the command center)"
    );
    let mut terminal = ratatui::try_init().context("Terminal not usable")?;
    let reports_key_releases = matches!(terminal::supports_keyboard_enhancement(), Ok(true));
    let modes = ListModes::turn_on(reports_key_releases, title);

    let mut delivery = Delivery::default();
    let result = show(&mut terminal, &window, &mut delivery, &modes);
    drop(modes);
    ratatui::restore();
    let closing = window.close(Duration::from_secs(2));
    for result in closing {
        delivery.report_on_close(result);
    }
    result
}
/// The terminal modes of the list. They end with the value, also when the
/// list panics.
struct ListModes {
    reports_key_releases: bool,
    key_release_flags: PushedKeyReleaseFlags,
}

impl ListModes {
    fn turn_on(reports_key_releases: bool, title: &str) -> Self {
        let key_release_flags = PushedKeyReleaseFlags::default();
        let _ = execute!(io::stdout(), EnableBracketedPaste);
        let _ = execute!(io::stdout(), EnableFocusChange);
        let _ = execute!(io::stdout(), SetTitle(title));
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
        let _ = execute!(io::stdout(), SetTitle(""));
    }
}

const INITIAL_WAIT: Duration = Duration::from_millis(250);
const PENDING_WAIT: Duration = Duration::from_millis(20);

fn show(
    terminal: &mut DefaultTerminal,
    window: &Window,
    delivery: &mut Delivery,
    modes: &ListModes,
) -> Result<()> {
    let mut state = ListState::default();
    if modes.reports_key_releases {
        state.expect_key_releases();
    }
    let clock = &mut ListClock::default();
    let mut input_wait = InputWait::starting_at(Instant::now());
    let page = CommandCenterPage::Queue;
    let mut initial = window.receive(INITIAL_WAIT);
    loop {
        modes.follow_text_fields(&state);

        let mut update = initial.take().or_else(|| window.receive(Duration::ZERO));
        if let Some(update) = &mut update {
            delivery.complete(&mut state, update.results.drain(..));
        }
        let mut wait = list_pass(
            terminal,
            page,
            update,
            &mut state,
            clock,
            Instant::now,
            SystemTime::now,
        )?;
        for sound in state.take_sounds() {
            let _ = window.submit(Command::Sound(sound));
        }
        if delivery.has_pending() {
            wait = wait.min(PENDING_WAIT);
        }
        if take_input(
            &mut state,
            &mut input_wait,
            wait,
            event::poll,
            event::read,
            Instant::now,
            |action, state| delivery.submit(action, window.as_ref(), state),
        )? {
            return Ok(());
        }
    }
}
