#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCenterPage {
    Queue,
}

impl CommandCenterPage {
    pub const ALL: [Self; 1] = [Self::Queue];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Queue => "Queue",
        }
    }
}
