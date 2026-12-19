#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatInSound {
    Click,
    Thud,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SoundRequest {
    pub sound: FloatInSound,
    pub entry_id: String,
}
