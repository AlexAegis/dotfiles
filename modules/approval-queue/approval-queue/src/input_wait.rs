use std::{
    io,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy)]
pub struct InputWait {
    input_empty_at: Instant,
}

impl InputWait {
    #[must_use]
    pub fn starting_at(now: Instant) -> Self {
        Self {
            input_empty_at: now,
        }
    }

    pub fn wait_for_input(
        &mut self,
        wait: Duration,
        mut poll: impl FnMut(Duration) -> io::Result<bool>,
        now: impl Fn() -> Instant,
    ) -> io::Result<Option<Instant>> {
        if poll(Duration::ZERO)? {
            return Ok(Some(self.input_empty_at));
        }
        self.input_empty_at = now();
        if poll(wait)? {
            return Ok(Some(now()));
        }
        self.input_empty_at = now();
        Ok(None)
    }
}
