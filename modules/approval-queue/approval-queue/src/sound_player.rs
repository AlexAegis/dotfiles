use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use crate::float_in_sound::{FloatInSound, SoundRequest};

pub const CANBERRA_PLAYER: &str = "canberra-gtk-play";
pub const SAME_SOUND_WINDOW: Duration = Duration::from_secs(2);
pub const LONGEST_PLAY: Duration = Duration::from_secs(3);
const DESCRIPTION: &str = "Float-in of the approval queue";

#[derive(Debug)]
pub struct SoundPlayer {
    program: OsString,
    playing: Option<(Child, Instant)>,
    played: HashMap<SoundRequest, Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Played {
    Started,
    SameSoundAgain,
    OtherSoundPlays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaped {
    Idle,
    Playing,
    Stopped,
}

impl SoundPlayer {
    #[must_use]
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            playing: None,
            played: HashMap::new(),
        }
    }

    pub fn play(&mut self, request: &SoundRequest, now: Instant) -> io::Result<Played> {
        self.reap(now);
        self.played
            .retain(|_, at| now.saturating_duration_since(*at) < SAME_SOUND_WINDOW);
        if self.played.contains_key(request) {
            return Ok(Played::SameSoundAgain);
        }
        if self.playing.is_some() {
            return Ok(Played::OtherSoundPlays);
        }
        let child = Command::new(&self.program)
            .args(arguments_of(request.sound))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        self.played.insert(request.clone(), now);
        self.playing = Some((child, now));
        Ok(Played::Started)
    }

    pub fn reap(&mut self, now: Instant) -> Reaped {
        let Some((child, started)) = &mut self.playing else {
            return Reaped::Idle;
        };
        if !matches!(child.try_wait(), Ok(None)) {
            self.playing = None;
            return Reaped::Idle;
        }
        if now.saturating_duration_since(*started) < LONGEST_PLAY {
            return Reaped::Playing;
        }
        let _ = child.kill();
        let _ = child.wait();
        self.playing = None;
        Reaped::Stopped
    }

    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }
}

#[must_use]
pub fn arguments_of(sound: FloatInSound) -> [&'static str; 4] {
    let event = match sound {
        FloatInSound::Click => "audio-volume-change",
        FloatInSound::Thud => "dialog-warning",
    };
    ["--id", event, "--description", DESCRIPTION]
}
