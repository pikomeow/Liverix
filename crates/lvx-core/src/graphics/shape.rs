//! Design of shapes (rectangles and plate backgrounds) and the text fields
//! of plates.

use serde::{Deserialize, Serialize};

use super::model::TextStyle;

/// Side of a shape (accent bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Top,
    Right,
    Bottom,
}

/// A coloured bar along one side (e.g. the channel colour on a lower third).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Accent {
    #[serde(default)]
    pub side: Side,
    /// Thickness in pixels.
    #[serde(default = "accent_size")]
    pub size: f32,
    pub color: String,
}

fn accent_size() -> f32 {
    8.0
}

/// Everything beyond a flat colour: gradient, border, individual corners,
/// slant, soft shadow, accent bar, texture. All optional; the default is a
/// plain shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ShapeStyle {
    /// Second colour: a linear gradient from the main colour to this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient: Option<String>,
    /// Gradient direction in degrees (0 = left → right, 90 = top → bottom).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gradient_angle: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_color: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub border_width: f32,
    /// Radii of the corners: top-left, top-right, bottom-right, bottom-left
    /// (overrides the single radius).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<[f32; 4]>,
    /// Slant in degrees (a parallelogram; positive leans right).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skew: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_color: Option<String>,
    /// Shadow softness in pixels (0 = hard edge).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shadow_blur: f32,
    #[serde(default, skip_serializing_if = "is_origin")]
    pub shadow_offset: (f32, f32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<Accent>,
    /// Picture drawn inside the shape (stretched to cover it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn is_origin(v: &(f32, f32)) -> bool {
    v.0 == 0.0 && v.1 == 0.0
}

impl ShapeStyle {
    pub fn is_plain(&self) -> bool {
        *self == ShapeStyle::default()
    }

    /// Extra room around the shape for its shadow and slant:
    /// (left, top, right, bottom).
    pub fn margins(&self, h: f32) -> (f32, f32, f32, f32) {
        let slant = (self.skew.to_radians().tan() * h).abs();
        let (mut l, mut t, mut r, mut b) = (slant / 2.0, 0.0f32, slant / 2.0, 0.0f32);
        if self.shadow_color.is_some() {
            let spread = self.shadow_blur.max(0.0) * 2.0;
            let (dx, dy) = self.shadow_offset;
            l = l.max(spread - dx);
            r = r.max(spread + dx);
            t = t.max(spread - dy);
            b = b.max(spread + dy);
        }
        (l.max(0.0).ceil(), t.max(0.0).ceil(), r.max(0.0).ceil(), b.max(0.0).ceil())
    }
}

/// Horizontal alignment of plate fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Vertical alignment of plate content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

/// How plate lines are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlateLayout {
    /// Under each other.
    #[default]
    Column,
    /// In one row ("LIVE | Заголовок"), centred vertically.
    Row,
}

/// A picture inside a plate, beside the text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateIcon {
    pub path: String,
    /// Height, pixels (the width keeps the aspect ratio).
    #[serde(default = "icon_size")]
    pub size: f32,
    /// Left or right of the text.
    #[serde(default)]
    pub side: Side,
    /// Gap to the text.
    #[serde(default = "icon_gap")]
    pub gap: f32,
    /// Corner radius (a large one makes a round photo).
    #[serde(default)]
    pub radius: f32,
}

fn icon_size() -> f32 {
    64.0
}

fn icon_gap() -> f32 {
    16.0
}

/// One line of text on a plate ("Имя", "Должность", …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateField {
    /// Name of the field for the operator.
    #[serde(default)]
    pub label: String,
    /// Text with `{variables}`.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub style: TextStyle,
    /// Own alignment of the line (`None`: the plate's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<TextAlign>,
    /// Extra space before the line, pixels.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gap_before: f32,
    /// What a line too long for the plate does (with a fixed width or in
    /// the text area of a video).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<Overflow>,
    /// Speed of a running line, pixels per second.
    #[serde(default = "marquee_speed", skip_serializing_if = "is_marquee_speed")]
    pub marquee_speed: f32,
}

/// What a line that does not fit does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Overflow {
    /// A smaller font.
    #[default]
    Shrink,
    /// Runs: a pause at the start, scrolls to the end, a pause, back.
    Marquee,
    /// Cut at the edge.
    Clip,
}

pub fn marquee_speed() -> f32 {
    80.0
}

fn is_marquee_speed(v: &f32) -> bool {
    *v == marquee_speed()
}

impl PlateField {
    pub fn new(label: &str, text: &str, size: f32, color: &str) -> Self {
        PlateField {
            label: label.into(),
            text: text.into(),
            style: TextStyle { size, color: color.into(), shadow_color: None, ..Default::default() },
            align: None,
            gap_before: 0.0,
            overflow: None,
            marquee_speed: marquee_speed(),
        }
    }
}

pub(super) fn plate_color() -> String {
    "#101828E0".into()
}
pub(super) fn plate_pad_x() -> f32 {
    24.0
}
pub(super) fn plate_pad_y() -> f32 {
    14.0
}
pub(super) fn plate_spacing() -> f32 {
    4.0
}

/// How the text (or a line) comes in: the reverse takes it away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RevealKind {
    #[default]
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
}

/// Appearance of the text over a video plate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextReveal {
    #[serde(default)]
    pub effect: RevealKind,
    /// From the start of the video.
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default = "reveal_duration")]
    pub duration_ms: u32,
}

impl Default for TextReveal {
    fn default() -> Self {
        TextReveal { effect: RevealKind::Fade, delay_ms: 0, duration_ms: reveal_duration() }
    }
}

fn reveal_duration() -> u32 {
    400
}

/// How the video of a plate plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoMode {
    /// The whole file, round and round.
    #[default]
    Loop,
    /// Once, then the last frame stays.
    Once,
    /// Plays to mark A and stays there; on hiding plays from B to the end.
    IntroHoldOutro,
    /// Plays to A, then A–B round and round; on hiding from B to the end.
    IntroLoopOutro,
}

impl VideoMode {
    /// The video has a part played on hiding.
    pub fn has_outro(self) -> bool {
        matches!(self, VideoMode::IntroHoldOutro | VideoMode::IntroLoopOutro)
    }
}

/// A plate drawn over a video with transparency (WebM VP8/VP9 with alpha,
/// MOV ProRes 4444 / PNG) instead of a shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateVideo {
    pub path: String,
    /// 1.0 = the video's own size.
    #[serde(default = "one")]
    pub scale: f32,
    #[serde(default)]
    pub mode: VideoMode,
    /// End of the intro / start of the loop.
    #[serde(default)]
    pub mark_a_ms: u32,
    /// End of the loop / start of the outro.
    #[serde(default)]
    pub mark_b_ms: u32,
    /// Where the text goes: x, y, width, height in pixels of the video.
    #[serde(default)]
    pub text_area: [f32; 4],
    #[serde(default)]
    pub text_in: TextReveal,
    /// A file of its own for the entrance, played once before `path`
    /// (empty: none). Decoded at the size of `path`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub intro: String,
    /// A file of its own for the exit, played on hiding (empty: none).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outro: String,
}

fn one() -> f32 {
    1.0
}

impl PlateVideo {
    pub fn new(path: &str) -> Self {
        PlateVideo {
            path: path.into(),
            scale: 1.0,
            mode: VideoMode::Loop,
            mark_a_ms: 0,
            mark_b_ms: 0,
            text_area: [0.0; 4],
            text_in: TextReveal::default(),
            intro: String::new(),
            outro: String::new(),
        }
    }

    /// Entrance or exit come from files of their own.
    pub fn has_parts(&self) -> bool {
        !self.intro.trim().is_empty() || !self.outro.trim().is_empty()
    }

    /// The entrance, the main file and the exit as one time line (the
    /// entrance `intro_ms` long, 0 without one; the exit runs from mark B
    /// to the end of the line): a copy that
    /// plays that line — the main file round and round between them, or
    /// held on its last frame when the mode holds (once / hold).
    pub fn joined(&self, intro_ms: u32, main_ms: u32) -> PlateVideo {
        let mut v = self.clone();
        let main_ms = main_ms.max(1);
        let end = intro_ms + main_ms;
        if matches!(self.mode, VideoMode::Once | VideoMode::IntroHoldOutro) {
            v.mode = VideoMode::IntroHoldOutro;
            v.mark_a_ms = end - 1;
        } else {
            v.mode = VideoMode::IntroLoopOutro;
            v.mark_a_ms = intro_ms;
        }
        v.mark_b_ms = end;
        v
    }

    /// Length of the part played on hiding, given the file's duration.
    pub fn outro_ms(&self, duration_ms: u32) -> u32 {
        if self.mode.has_outro() { duration_ms.saturating_sub(self.mark_b_ms) } else { 0 }
    }

    /// Time in the file to show, `t_ms` after the video started; `hiding`:
    /// milliseconds into the outro (modes with one).
    pub fn frame_at(&self, t_ms: u64, hiding: Option<u64>, duration_ms: u32) -> u32 {
        let d = duration_ms.max(1);
        let a = self.mark_a_ms.min(d);
        let b = self.mark_b_ms.clamp(a, d);
        if let (true, Some(h)) = (self.mode.has_outro(), hiding) {
            return (b as u64 + h).min(d as u64 - 1) as u32;
        }
        match self.mode {
            VideoMode::Loop => (t_ms % d as u64) as u32,
            VideoMode::Once => t_ms.min(d as u64 - 1) as u32,
            VideoMode::IntroHoldOutro => t_ms.min(a as u64) as u32,
            VideoMode::IntroLoopOutro => {
                if t_ms < a as u64 || b <= a {
                    t_ms.min(a as u64) as u32
                } else {
                    a + ((t_ms - a as u64) % (b - a) as u64) as u32
                }
            }
        }
    }
}

/// Lines of a plate come in one after another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cascade {
    #[serde(default)]
    pub effect: RevealKind,
    /// Between the starts of two lines.
    #[serde(default = "cascade_step")]
    pub step_ms: u32,
    /// Of one line.
    #[serde(default = "reveal_duration")]
    pub duration_ms: u32,
}

fn cascade_step() -> u32 {
    150
}

impl Default for Cascade {
    fn default() -> Self {
        Cascade { effect: RevealKind::SlideUp, step_ms: cascade_step(), duration_ms: reveal_duration() }
    }
}

impl Cascade {
    /// Total time for `lines` lines to come in.
    pub fn total_ms(&self, lines: usize) -> u32 {
        self.step_ms * lines.saturating_sub(1) as u32 + self.duration_ms
    }

    /// Progress 0..1 of line `i` of `lines`, `t_ms` after the cascade
    /// started; `hiding`: milliseconds since the lines began to leave
    /// (the last line first).
    pub fn progress(&self, i: usize, lines: usize, t_ms: u64, hiding: Option<u64>) -> f32 {
        let d = self.duration_ms.max(1) as f32;
        let in_p = ((t_ms as f32 - (self.step_ms as usize * i) as f32) / d).clamp(0.0, 1.0);
        match hiding {
            Some(h) => {
                let order = lines.saturating_sub(1 + i);
                let out = ((h as f32 - (self.step_ms as usize * order) as f32) / d).clamp(0.0, 1.0);
                in_p.min(1.0 - out)
            }
            None => in_p,
        }
    }
}
