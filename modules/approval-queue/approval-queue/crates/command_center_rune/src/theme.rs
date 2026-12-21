use rune::{Color, oklch, tok::TextStyle};

pub const SAFE: f32 = 155.0;
pub const CAUTION: f32 = 70.0;
pub const DANGER: f32 = 28.0;
pub const REVIEW: f32 = 263.0;
pub const NOTICE: f32 = 195.0;
pub const DISPLAY: TextStyle = TextStyle::new(21.0, 620.0).lh(28.0);
pub const VERDICT: TextStyle = TextStyle::new(17.0, 700.0).lh(22.0).tracking(0.6);
pub const HEADING: TextStyle = TextStyle::new(13.5, 620.0).lh(20.0);
pub const BODY: TextStyle = TextStyle::new(13.0, 420.0).lh(20.0);
pub const SMALL: TextStyle = TextStyle::new(11.5, 480.0).lh(16.0);
pub const LABEL: TextStyle = TextStyle::new(10.5, 680.0).lh(14.0).tracking(0.9);
pub const MONO: TextStyle = TextStyle::new(12.5, 420.0).lh(19.0).mono();

pub struct Ink {
    pub window: Color,
    pub rail: Color,
    pub surface: Color,
    pub line: Color,
    pub text: Color,
    pub dim: Color,
}

impl Ink {
    pub fn dark() -> Self {
        let warm = |light, chroma| oklch(light, chroma, 85.0);
        Self {
            window: warm(0.165, 0.010),
            rail: warm(0.142, 0.010),
            surface: warm(0.215, 0.012),
            line: warm(0.31, 0.013),
            text: warm(0.925, 0.020),
            dim: warm(0.730, 0.026),
        }
    }
}

pub fn bright(hue: f32) -> Color {
    oklch(0.83, 0.130, hue)
}

pub fn tint(hue: f32) -> Color {
    oklch(0.265, 0.060, hue)
}
