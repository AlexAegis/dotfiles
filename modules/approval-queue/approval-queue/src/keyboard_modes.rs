use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ratatui::crossterm::{
    event::{KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags},
    execute,
};

pub const KEY_RELEASE_FLAGS: KeyboardEnhancementFlags =
    KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        .union(KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES)
        .union(KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS);

pub fn push_key_release_reports(out: &mut impl Write) -> io::Result<()> {
    execute!(out, PushKeyboardEnhancementFlags(KEY_RELEASE_FLAGS))
}

pub fn pop_key_release_reports(out: &mut impl Write) -> io::Result<()> {
    execute!(out, PopKeyboardEnhancementFlags)
}

#[derive(Debug, Clone, Default)]
pub struct PushedKeyReleaseFlags {
    pushed: Arc<AtomicBool>,
}

impl PushedKeyReleaseFlags {
    pub fn follow(&self, wanted: bool, out: &mut impl Write) -> io::Result<()> {
        if self.pushed.load(Ordering::SeqCst) == wanted {
            return Ok(());
        }
        if wanted {
            push_key_release_reports(out)?;
        } else {
            pop_key_release_reports(out)?;
        }
        self.pushed.store(wanted, Ordering::SeqCst);
        Ok(())
    }

    #[must_use]
    pub fn are_pushed(&self) -> bool {
        self.pushed.load(Ordering::SeqCst)
    }
}
