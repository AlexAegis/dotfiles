#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatInSound {
    Click,
    Thud,
}

impl FloatInSound {
    #[must_use]
    pub fn event_id(self) -> &'static str {
        match self {
            Self::Click => "audio-volume-change",
            Self::Thud => "dialog-warning",
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Thud => "thud",
        }
    }

    #[must_use]
    pub fn of_word(word: &str) -> Option<Self> {
        [Self::Click, Self::Thud]
            .into_iter()
            .find(|sound| sound.word() == word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundRequest {
    pub sound: FloatInSound,
    pub entry_id: String,
}

impl SoundRequest {
    #[must_use]
    pub fn to_datagram(&self) -> Vec<u8> {
        format!("{} {}", self.sound.word(), self.entry_id).into_bytes()
    }

    #[must_use]
    pub fn of_datagram(datagram: &[u8]) -> Option<Self> {
        let (word, entry_id) = str::from_utf8(datagram).ok()?.split_once(' ')?;
        let is_id = !entry_id.is_empty()
            && entry_id
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-');
        Some(Self {
            sound: FloatInSound::of_word(word)?,
            entry_id: is_id.then(|| entry_id.to_owned())?,
        })
    }
}
