//! Plates (lower thirds): a designed background that grows to fit its
//! lines of text, or a transparent video with the text in an area of it.
//! Empty lines (a variable with no value) are left out. Lines go under each
//! other or in a row, each with its own alignment and gap; long lines can
//! shrink, run or be cut; a picture (logo, photo) can sit beside the text.
//!
//! A plate is laid out once ([`layout_plate`]) and drawn per frame
//! ([`compose`]): the video, the text coming in and lines running change
//! with time, the layout does not.

use std::sync::Arc;

use tiny_skia::{FillRule, IntRect, Mask, Pixmap, PixmapPaint, Transform};

use lvx_core::graphics::{
    Cascade, Overflow, PlateField, PlateIcon, PlateLayout, PlateVideo, RevealKind, ShapeStyle, Side, TextAlign, TextReveal, VAlign,
};

use crate::fonts::FontStore;
use crate::images::ImageCache;
use crate::layout::rounded_rect;
use crate::shape::render_shape;
use crate::text::render_text;
use crate::video::{VideoClip, VideoInfo};

/// Layout of a plate apart from its fields.
pub struct PlateLook<'a> {
    pub color: &'a str,
    pub radius: f32,
    pub shape: &'a ShapeStyle,
    /// Fixed width (`None` = fit the text).
    pub width: Option<f32>,
    pub min_width: f32,
    pub min_height: f32,
    pub padding_x: f32,
    pub padding_y: f32,
    pub spacing: f32,
    pub align: TextAlign,
    pub layout: PlateLayout,
    pub valign: VAlign,
    pub fit: bool,
    pub icon: Option<&'a PlateIcon>,
}

/// A rendered plate: pixmap plus where the plate box starts in it.
pub struct PlateSprite {
    pub pixmap: Pixmap,
    pub ox: f32,
    pub oy: f32,
    pub w: f32,
    pub h: f32,
}

/// The video behind a plate, decoded at the plate's size.
pub struct PlateBackVideo {
    pub clip: Arc<VideoClip>,
    pub video: PlateVideo,
    pub duration_ms: u32,
    /// With an entrance / exit of their own: the files one after another
    /// on the time line `video` plays (marks set), with their lengths;
    /// empty — `clip` alone.
    pub parts: Vec<(Arc<VideoClip>, u32)>,
}

/// A line placed on the plate.
pub struct PlacedLine {
    pub pm: Arc<Pixmap>,
    pub x: f32,
    pub y: f32,
    /// Too long for its room and runs or is cut: the room, x and width.
    pub window: Option<(f32, f32)>,
    /// Running speed, pixels per second (`window` set).
    pub marquee: Option<f32>,
    /// Index of its plate field.
    pub field: usize,
}

/// A laid out plate, ready to be drawn at any moment.
pub struct PlateParts {
    /// Size of the picture and where the plate box is in it.
    pub pw: u32,
    pub ph: u32,
    pub ox: f32,
    pub oy: f32,
    pub w: f32,
    pub h: f32,
    /// The designed shape (not with a video).
    pub bg: Option<Pixmap>,
    pub video: Option<PlateBackVideo>,
    pub icon: Option<(Pixmap, f32, f32)>,
    pub lines: Vec<PlacedLine>,
    /// Text moving in is cut to this box: x0, y0, x1, y1.
    pub clip: [f32; 4],
}

impl PlateBackVideo {
    /// The picture `t_ms` into the time line (of the part it falls in).
    pub fn frame(&self, t_ms: u32) -> Option<crate::video::VideoFrame> {
        if self.parts.is_empty() {
            return self.clip.frame(t_ms);
        }
        let mut start = 0;
        for (clip, len) in &self.parts {
            if t_ms < start + len {
                return clip.frame(t_ms - start);
            }
            start += len;
        }
        self.parts.last().and_then(|(clip, len)| clip.frame(len.saturating_sub(1)))
    }

    /// Play the main file between an entrance and an exit of their own:
    /// each `(clip, length)`, `None` — that part is not there.
    pub fn join(&mut self, intro: Option<(Arc<VideoClip>, u32)>, outro: Option<(Arc<VideoClip>, u32)>) {
        let intro_ms = intro.as_ref().map_or(0, |p| p.1);
        let main_ms = self.duration_ms.max(1);
        self.video = self.video.joined(intro_ms, main_ms);
        self.duration_ms = intro_ms + main_ms + outro.as_ref().map_or(0, |p| p.1);
        self.parts = intro.into_iter().chain([(self.clip.clone(), main_ms)]).chain(outro).collect();
    }
}

/// Where in its life a plate is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlatePhase {
    /// Since the content started (after the element came in).
    pub t_ms: u64,
    /// Since the plate began to leave (video outro, lines going out).
    pub hiding_ms: Option<u64>,
}

impl PlatePhase {
    /// Fully shown, nothing moving (still previews).
    pub const SHOWN: PlatePhase = PlatePhase { t_ms: 3_600_000, hiding_ms: None };
}

impl PlateParts {
    /// The same picture at every moment: drawn once and cached.
    pub fn is_static(&self, cascade: Option<&Cascade>) -> bool {
        self.video.is_none() && cascade.is_none() && self.lines.iter().all(|l| l.marquee.is_none())
    }

    /// How long the plate takes to leave before the element's own
    /// out-animation: the video's outro, or the lines going out one by one.
    pub fn outro_ms(&self, cascade: Option<&Cascade>) -> u64 {
        match &self.video {
            Some(v) => v.video.outro_ms(v.duration_ms) as u64,
            None => cascade.map_or(0, |c| c.total_ms(self.lines.len()) as u64),
        }
    }
}

/// The picture of the plate at its height, corners rounded.
fn icon_pixmap(icon: &PlateIcon, images: &mut ImageCache) -> Option<Pixmap> {
    let orig = images.original(&icon.path)?;
    let h = icon.size.max(1.0);
    let w = (orig.width() as f32 * h / orig.height().max(1) as f32).max(1.0);
    let scaled = images.scaled(&icon.path, w.round() as u32, h.round() as u32)?;
    let mut pm = (*scaled).clone();
    if icon.radius > 0.0 {
        let mut mask = Mask::new(pm.width(), pm.height())?;
        let path = rounded_rect(0.0, 0.0, pm.width() as f32, pm.height() as f32, icon.radius)?;
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        let mut out = Pixmap::new(pm.width(), pm.height())?;
        out.draw_pixmap(0, 0, pm.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
        pm = out;
    }
    Some(pm)
}

/// Size of the plate drawn over `info` at the video's scale.
pub fn video_size(video: &PlateVideo, info: &VideoInfo) -> (u32, u32) {
    let s = if video.scale > 0.0 { video.scale } else { 1.0 };
    ((info.width as f32 * s).round().clamp(1.0, 4096.0) as u32, (info.height as f32 * s).round().clamp(1.0, 4096.0) as u32)
}

/// Text area of a video plate in plate pixels: x, y, w, h (the whole
/// frame when not set).
fn text_area(video: &PlateVideo, w: f32, h: f32) -> [f32; 4] {
    let s = if video.scale > 0.0 { video.scale } else { 1.0 };
    let [x, y, aw, ah] = video.text_area;
    if aw < 1.0 || ah < 1.0 {
        return [0.0, 0.0, w, h];
    }
    let x = (x * s).clamp(0.0, w - 1.0);
    let y = (y * s).clamp(0.0, h - 1.0);
    [x, y, (aw * s).min(w - x).max(1.0), (ah * s).min(h - y).max(1.0)]
}

/// Lay the plate out with field texts already filled in (`texts[i]` is the
/// text of `fields[i]`). `video`: the plate's video and what ffprobe said
/// about it.
pub fn layout_plate(
    look: &PlateLook,
    fields: &[PlateField],
    texts: &[String],
    video: Option<(&PlateVideo, &VideoInfo)>,
    fonts: &mut FontStore,
    images: &mut ImageCache,
) -> Option<PlateParts> {
    let icon = look.icon.and_then(|i| icon_pixmap(i, images).map(|pm| (i, pm)));
    let icon_room = icon.as_ref().map_or(0.0, |(i, pm)| pm.width() as f32 + i.gap.max(0.0));
    let vsize = video.map(|(v, info)| video_size(v, info));
    // padding: around the text area of a video; otherwise the plate's, the
    // accent bar taking room from the text on its side
    let (mut pl, mut pr, mut pt, mut pb) = (look.padding_x, look.padding_x, look.padding_y, look.padding_y);
    let mut width = look.width;
    match (video, vsize) {
        (Some((v, _)), Some((vw, vh))) => {
            let (vw, vh) = (vw as f32, vh as f32);
            let [x, y, w, h] = text_area(v, vw, vh);
            (pl, pt, pr, pb) = (x, y, vw - x - w, vh - y - h);
            width = Some(vw);
        }
        _ => {
            if let Some(a) = &look.shape.accent {
                match a.side {
                    Side::Left => pl += a.size,
                    Side::Right => pr += a.size,
                    Side::Top => pt += a.size,
                    Side::Bottom => pb += a.size,
                }
            }
        }
    }
    // room for text when the width is fixed
    let text_room = width.map(|w| (w - pl - pr - icon_room).max(1.0));
    struct Line {
        pm: Pixmap,
        align: TextAlign,
        gap: f32,
        overflow: Option<(Overflow, f32)>,
        field: usize,
    }
    let mut lines: Vec<Line> = Vec::new();
    for (field, (f, t)) in fields.iter().zip(texts).enumerate().filter(|(_, (_, t))| !t.trim().is_empty()) {
        let Some(font) = fonts.get_styled(f.style.font.as_deref(), f.style.bold, f.style.italic) else { continue };
        let Some(mut pm) = render_text(&font, &f.style, t) else { continue };
        // what a line too long does: its own choice; otherwise a video
        // area always shrinks it, a plate when told to
        let overflow = f.overflow.or_else(|| (video.is_some() || look.fit).then_some(Overflow::Shrink));
        let mut over = None;
        if let Some(room) = text_room
            && pm.width() as f32 > room
        {
            match overflow {
                // in a row the lines share the room, so only a column shrinks per line
                Some(Overflow::Shrink) if look.layout == PlateLayout::Column => {
                    let mut st = f.style.clone();
                    st.size = (st.size * room / pm.width() as f32).floor().max(6.0);
                    if let Some(p) = render_text(&font, &st, t) {
                        pm = p;
                    }
                }
                Some(o @ (Overflow::Marquee | Overflow::Clip)) if look.layout == PlateLayout::Column => {
                    over = Some((o, f.marquee_speed.max(1.0)));
                }
                _ => {}
            }
        }
        lines.push(Line { pm, align: f.align.unwrap_or(look.align), gap: f.gap_before.max(0.0), overflow: over, field });
    }
    let n = lines.len();
    let room_w = |l: &Line| match (l.overflow, text_room) {
        (Some(_), Some(room)) => room,
        _ => l.pm.width() as f32,
    };
    let (content_w, content_h) = match look.layout {
        PlateLayout::Column => (
            lines.iter().map(room_w).fold(0.0, f32::max),
            lines.iter().enumerate().map(|(i, l)| l.pm.height() as f32 + if i > 0 { l.gap } else { 0.0 }).sum::<f32>()
                + look.spacing * n.saturating_sub(1) as f32,
        ),
        PlateLayout::Row => (
            lines.iter().enumerate().map(|(i, l)| l.pm.width() as f32 + if i > 0 { l.gap } else { 0.0 }).sum::<f32>()
                + look.spacing * n.saturating_sub(1) as f32,
            lines.iter().map(|l| l.pm.height() as f32).fold(0.0, f32::max),
        ),
    };
    let icon_h = icon.as_ref().map_or(0.0, |(_, pm)| pm.height() as f32);
    let (bg, video_back, ox, oy, pw, ph, w, h) = match (video, vsize) {
        (Some((v, info)), Some((vw, vh))) => {
            let clip = VideoClip::get(&images.resolve(&v.path), vw, vh);
            let back = PlateBackVideo { clip, video: v.clone(), duration_ms: info.duration_ms, parts: Vec::new() };
            (None, Some(back), 0.0, 0.0, vw, vh, vw as f32, vh as f32)
        }
        _ => {
            let w = width.unwrap_or(content_w + icon_room + pl + pr).max(look.min_width).max(1.0);
            let h = (content_h.max(icon_h) + pt + pb).max(look.min_height).max(1.0);
            let bg = render_shape(look.color, w, h, look.radius, look.shape, images)?;
            let (pw, ph) = (bg.pixmap.width(), bg.pixmap.height());
            (Some(bg.pixmap), None, bg.ox, bg.oy, pw, ph, w, h)
        }
    };
    let inner_h = h - pt - pb;
    let top_for = |hh: f32| {
        oy + pt
            + match look.valign {
                VAlign::Top => 0.0,
                VAlign::Center => ((inner_h - hh) / 2.0).max(0.0),
                VAlign::Bottom => (inner_h - hh).max(0.0),
            }
    };
    // the picture, beside the text
    let icon_left = icon.as_ref().is_some_and(|(i, _)| i.side != Side::Right);
    let icon = icon.map(|(_, ipm)| {
        let x = if icon_left { ox + pl } else { ox + w - pr - ipm.width() as f32 };
        let y = top_for(ipm.height() as f32);
        (ipm, x, y)
    });
    let text_x = ox + pl + if icon_left { icon_room } else { 0.0 };
    let inner_w = w - pl - pr - icon_room;
    let aligned = |align: TextAlign, lw: f32| match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => (inner_w - lw) / 2.0,
        TextAlign::Right => inner_w - lw,
    };
    let mut placed = Vec::with_capacity(n);
    match look.layout {
        PlateLayout::Column => {
            let mut y = top_for(content_h);
            for (i, l) in lines.into_iter().enumerate() {
                if i > 0 {
                    y += l.gap;
                }
                let (x, window, marquee) = match l.overflow {
                    Some((o, speed)) => (text_x, Some((text_x, inner_w.max(1.0))), (o == Overflow::Marquee).then_some(speed)),
                    None => (text_x + aligned(l.align, l.pm.width() as f32), None, None),
                };
                let lh = l.pm.height() as f32;
                placed.push(PlacedLine { pm: Arc::new(l.pm), x, y, window, marquee, field: l.field });
                y += lh + look.spacing;
            }
        }
        PlateLayout::Row => {
            // the row as a whole follows the plate's alignment
            let mut x = text_x + aligned(look.align, content_w);
            let top = top_for(content_h);
            for (i, l) in lines.into_iter().enumerate() {
                if i > 0 {
                    x += l.gap;
                }
                let y = top + (content_h - l.pm.height() as f32) / 2.0;
                let lw = l.pm.width() as f32;
                placed.push(PlacedLine { pm: Arc::new(l.pm), x, y, window: None, marquee: None, field: l.field });
                x += lw + look.spacing;
            }
        }
    }
    let clip = match video {
        Some(_) => [ox + pl, oy + pt, ox + w - pr, oy + h - pb],
        None => [ox, oy, ox + w, oy + h],
    };
    Some(PlateParts { pw, ph, ox, oy, w, h, bg, video: video_back, icon, lines: placed, clip })
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn out_cubic(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

/// Alpha and offset of something `p` (0..1) of the way in.
fn reveal(effect: RevealKind, p: f32, w: f32, h: f32) -> (f32, f32, f32) {
    if p >= 1.0 {
        return (1.0, 0.0, 0.0);
    }
    let off = 1.0 - out_cubic(p);
    match effect {
        RevealKind::Fade => (smooth(p), 0.0, 0.0),
        // movement directions, as the element animations: `slide_left`
        // moves left, coming from the right
        RevealKind::SlideLeft => (1.0, off * w, 0.0),
        RevealKind::SlideRight => (1.0, -off * w, 0.0),
        RevealKind::SlideUp => (1.0, 0.0, off * h),
        RevealKind::SlideDown => (1.0, 0.0, -off * h),
    }
}

/// Progress of the text over a video: in after its delay, out at the
/// start of the outro.
fn text_progress(r: &TextReveal, t: u64, hiding: Option<u64>) -> f32 {
    let d = r.duration_ms.max(1) as f32;
    let p_in = if r.duration_ms == 0 {
        if t >= r.delay_ms as u64 { 1.0 } else { 0.0 }
    } else {
        ((t as f32 - r.delay_ms as f32) / d).clamp(0.0, 1.0)
    };
    match hiding {
        Some(h) => p_in.min(1.0 - (h as f32 / d).clamp(0.0, 1.0)),
        None => p_in,
    }
}

/// Offset of a running line `t` ms after it appeared: a pause, the run to
/// its end, a pause, back to the start.
pub fn marquee_offset(travel: f32, speed: f32, t: u64) -> f32 {
    const PAUSE: f32 = 1500.0;
    if travel <= 0.0 {
        return 0.0;
    }
    let run = travel / speed.max(1.0) * 1000.0;
    let cycle = PAUSE + run + PAUSE;
    let at = (t as f64 % cycle as f64) as f32;
    if at < PAUSE {
        0.0
    } else if at < PAUSE + run {
        (at - PAUSE) / run * travel
    } else {
        travel
    }
}

/// Draw `src` at (x, y) into `dst`, only within `clip` (x0, y0, x1, y1).
fn blit_clipped(dst: &mut Pixmap, src: &Pixmap, x: f32, y: f32, alpha: f32, clip: [f32; 4]) {
    if alpha <= 0.001 {
        return;
    }
    let (x, y) = (x.round() as i32, y.round() as i32);
    let (cx0, cy0) = (clip[0].round() as i32, clip[1].round() as i32);
    let (cx1, cy1) = (clip[2].round() as i32, clip[3].round() as i32);
    let (l, t) = (x.max(cx0), y.max(cy0));
    let (r, b) = ((x + src.width() as i32).min(cx1), (y + src.height() as i32).min(cy1));
    if r <= l || b <= t {
        return;
    }
    let paint = PixmapPaint { opacity: alpha.min(1.0), ..Default::default() };
    if (l, t, r, b) == (x, y, x + src.width() as i32, y + src.height() as i32) {
        dst.draw_pixmap(x, y, src.as_ref(), &paint, Transform::identity(), None);
        return;
    }
    let Some(rect) = IntRect::from_xywh(l - x, t - y, (r - l) as u32, (b - t) as u32) else { return };
    let Some(part) = src.clone_rect(rect) else { return };
    dst.draw_pixmap(l, t, part.as_ref(), &paint, Transform::identity(), None);
}

/// Draw the plate at a moment of its life.
/// WCAG contrast of two opaque colours (1…21).
pub fn contrast(a: tiny_skia::Color, b: tiny_skia::Color) -> f32 {
    let lum = |c: tiny_skia::Color| {
        let ch = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * ch(c.red()) + 0.7152 * ch(c.green()) + 0.0722 * ch(c.blue())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Lines hard to read on their background: (field index, contrast)
/// below `min`. The background is the line's own backing, else the
/// plate's shape or video frame under the line (as it holds); a line
/// over a mostly see-through part is not judged (the picture behind
/// decides). A thick outline counts as the line's edge.
pub fn hard_to_read(parts: &PlateParts, fields: &[PlateField], min: f32) -> Vec<(usize, f32)> {
    let Some(mut back) = Pixmap::new(parts.pw.max(1), parts.ph.max(1)) else { return Vec::new() };
    if let Some(bg) = &parts.bg {
        back.draw_pixmap(0, 0, bg.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    if let Some(v) = &parts.video {
        let t = v.video.frame_at(PlatePhase::SHOWN.t_ms, None, v.duration_ms);
        if let Some(f) = v.frame(t) {
            back.draw_pixmap(f.x as i32, f.y as i32, Pixmap::as_ref(&f.pixmap), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
    let mut out = Vec::new();
    for l in &parts.lines {
        let Some(f) = fields.get(l.field) else { continue };
        let st = &f.style;
        let text = crate::color::parse_color(&st.color);
        let backing = st.background.as_deref().and_then(crate::color::try_parse).filter(|c| c.alpha() >= 0.5);
        let under = match backing {
            Some(c) => Some(c),
            None => average(&back, l.x, l.y, l.window.map_or(l.pm.width() as f32, |w| w.1), l.pm.height() as f32),
        };
        let Some(under) = under else { continue };
        let mut ratio = contrast(text, under);
        if st.outline_width >= 2.0
            && let Some(o) = st.outline_color.as_deref().and_then(crate::color::try_parse).filter(|c| c.alpha() >= 0.5)
        {
            ratio = ratio.max(contrast(o, under));
        }
        if ratio < min {
            out.push((l.field, ratio));
        }
    }
    out
}

/// Mean colour of a box of `pm` (`None`: mostly see-through).
fn average(pm: &Pixmap, x: f32, y: f32, w: f32, h: f32) -> Option<tiny_skia::Color> {
    let (pw, ph) = (pm.width() as i64, pm.height() as i64);
    let (x0, y0) = ((x as i64).clamp(0, pw), (y as i64).clamp(0, ph));
    let (x1, y1) = (((x + w) as i64).clamp(0, pw), ((y + h) as i64).clamp(0, ph));
    let (mut r, mut g, mut b, mut a, mut n) = (0f64, 0f64, 0f64, 0f64, 0f64);
    let data = pm.data();
    for yy in y0..y1 {
        for xx in x0..x1 {
            let i = ((yy * pw + xx) * 4) as usize;
            r += data[i] as f64;
            g += data[i + 1] as f64;
            b += data[i + 2] as f64;
            a += data[i + 3] as f64;
            n += 1.0;
        }
    }
    if n == 0.0 || a / n < 128.0 {
        return None;
    }
    // premultiplied: colour of the opaque part
    tiny_skia::Color::from_rgba((r / a) as f32, (g / a) as f32, (b / a) as f32, 1.0)
}

pub fn compose(parts: &PlateParts, cascade: Option<&Cascade>, phase: PlatePhase) -> Option<Pixmap> {
    let mut pm = Pixmap::new(parts.pw.max(1), parts.ph.max(1))?;
    let whole = [0.0, 0.0, parts.pw as f32, parts.ph as f32];
    if let Some(bg) = &parts.bg {
        pm.draw_pixmap(0, 0, bg.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    // text over a video comes in after its delay and leaves with the outro
    let (text_p, base, hiding) = match &parts.video {
        Some(v) => {
            let outro = v.video.mode.has_outro();
            let file_t = v.video.frame_at(phase.t_ms, phase.hiding_ms.filter(|_| outro), v.duration_ms);
            if let Some(f) = v.frame(file_t) {
                pm.draw_pixmap(f.x as i32, f.y as i32, Pixmap::as_ref(&f.pixmap), &PixmapPaint::default(), Transform::identity(), None);
            }
            let hiding = phase.hiding_ms.filter(|_| outro);
            (text_progress(&v.video.text_in, phase.t_ms, hiding), v.video.text_in.delay_ms as u64, hiding)
        }
        None => (1.0, 0, phase.hiding_ms),
    };
    let text_effect = parts.video.as_ref().map_or(RevealKind::Fade, |v| v.video.text_in.effect);
    if let Some((ipm, x, y)) = &parts.icon {
        let (a, dx, dy) = reveal(text_effect, text_p, ipm.width() as f32, ipm.height() as f32);
        blit_clipped(&mut pm, ipm, x + dx, y + dy, a, if text_p < 1.0 { parts.clip } else { whole });
    }
    let n = parts.lines.len();
    for (i, l) in parts.lines.iter().enumerate() {
        let (lw, lh) = (l.pm.width() as f32, l.pm.height() as f32);
        let (effect, p) = match cascade {
            Some(c) => (c.effect, c.progress(i, n, phase.t_ms.saturating_sub(base), hiding)),
            None => (text_effect, text_p),
        };
        let (a, dx, dy) = reveal(effect, p, lw, lh);
        let mut clip = if p < 1.0 { parts.clip } else { whole };
        let mut x = l.x;
        if let Some((wx, ww)) = l.window {
            clip = [clip[0].max(wx), clip[1], clip[2].min(wx + ww), clip[3]];
            if let Some(speed) = l.marquee {
                // runs from when the line is in
                let since = phase.t_ms.saturating_sub(base);
                x -= marquee_offset(lw - ww, speed, since);
            }
        }
        blit_clipped(&mut pm, &l.pm, x + dx, l.y + dy, a, clip);
    }
    Some(pm)
}

/// Render a still plate with field texts already filled in (`texts[i]` is
/// the text of `fields[i]`).
pub fn render_plate(
    look: &PlateLook,
    fields: &[PlateField],
    texts: &[String],
    fonts: &mut FontStore,
    images: &mut ImageCache,
) -> Option<PlateSprite> {
    let parts = layout_plate(look, fields, texts, None, fonts, images)?;
    let pixmap = compose(&parts, None, PlatePhase::SHOWN)?;
    Some(PlateSprite { pixmap, ox: parts.ox, oy: parts.oy, w: parts.w, h: parts.h })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn contrast_follows_wcag() {
        use tiny_skia::Color;
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::WHITE, Color::WHITE) - 1.0).abs() < 0.01);
        // white on light grey is hard to read, on dark blue it is fine
        assert!(contrast(Color::WHITE, Color::from_rgba8(0xdd, 0xdd, 0xdd, 255)) < 3.0);
        assert!(contrast(Color::WHITE, Color::from_rgba8(0x10, 0x20, 0x60, 255)) > 3.0);
    }

    fn look(shape: &ShapeStyle) -> PlateLook<'_> {
        PlateLook {
            color: "#102030",
            radius: 0.0,
            shape,
            width: None,
            min_width: 0.0,
            min_height: 0.0,
            padding_x: 20.0,
            padding_y: 10.0,
            spacing: 4.0,
            align: TextAlign::Left,
            layout: PlateLayout::Column,
            valign: VAlign::Center,
            fit: false,
            icon: None,
        }
    }

    #[test]
    fn grows_with_text_and_skips_empty_lines() {
        let mut fonts = FontStore::new(Path::new("."));
        if fonts.get(None).is_none() {
            return; // no system fonts on this machine
        }
        let mut images = ImageCache::new(Path::new("."));
        let shape = ShapeStyle::default();
        let fields = vec![PlateField::new("Имя", "", 40.0, "#FFFFFF"), PlateField::new("Подпись", "", 24.0, "#FFD166")];
        let one = render_plate(&look(&shape), &fields, &["Иван Петров".into(), "".into()], &mut fonts, &mut images).unwrap();
        let two = render_plate(&look(&shape), &fields, &["Иван Петров".into(), "ведущий".into()], &mut fonts, &mut images).unwrap();
        assert!(two.h > one.h, "second line adds height");
        let long =
            render_plate(&look(&shape), &fields, &["Иван Петрович Сидоров-Петров".into(), "".into()], &mut fonts, &mut images).unwrap();
        assert!(long.w > one.w, "width follows the text");
        let mut fixed = look(&shape);
        fixed.width = Some(800.0);
        let f = render_plate(&fixed, &fields, &["x".into(), "".into()], &mut fonts, &mut images).unwrap();
        assert_eq!(f.w, 800.0);
    }

    #[test]
    fn row_layout_is_wide_and_low_and_fit_shrinks() {
        let mut fonts = FontStore::new(Path::new("."));
        if fonts.get(None).is_none() {
            return;
        }
        let mut images = ImageCache::new(Path::new("."));
        let shape = ShapeStyle::default();
        let fields = vec![PlateField::new("Метка", "", 30.0, "#FFFFFF"), PlateField::new("Текст", "", 30.0, "#FFFFFF")];
        let texts = ["ПРЯМОЙ ЭФИР".to_string(), "Новости дня".to_string()];
        let col = render_plate(&look(&shape), &fields, &texts, &mut fonts, &mut images).unwrap();
        let mut row = look(&shape);
        row.layout = PlateLayout::Row;
        let r = render_plate(&row, &fields, &texts, &mut fonts, &mut images).unwrap();
        assert!(r.w > col.w && r.h < col.h, "row {}x{} column {}x{}", r.w, r.h, col.w, col.h);
        // a long line in a narrow fixed plate: shrunk, so the plate keeps one line's height
        let mut narrow = look(&shape);
        narrow.width = Some(200.0);
        narrow.fit = true;
        let long = ["Очень длинное имя гостя студии".to_string(), String::new()];
        let shrunk = render_plate(&narrow, &fields, &long, &mut fonts, &mut images).unwrap();
        narrow.fit = false;
        let plain = render_plate(&narrow, &fields, &long, &mut fonts, &mut images).unwrap();
        assert!(shrunk.h < plain.h, "smaller font: {} vs {}", shrunk.h, plain.h);
    }

    #[test]
    fn running_line_pauses_runs_and_returns() {
        assert_eq!(marquee_offset(100.0, 100.0, 0), 0.0);
        assert_eq!(marquee_offset(100.0, 100.0, 1400), 0.0);
        assert!((marquee_offset(100.0, 100.0, 2000) - 50.0).abs() < 0.01);
        assert_eq!(marquee_offset(100.0, 100.0, 3000), 100.0);
        assert_eq!(marquee_offset(100.0, 100.0, 3900), 100.0);
        // the next round
        assert_eq!(marquee_offset(100.0, 100.0, 4100), 0.0);
        assert_eq!(marquee_offset(0.0, 100.0, 2000), 0.0);
    }

    #[test]
    fn text_over_video_comes_in_and_leaves_with_the_outro() {
        let r = TextReveal { effect: RevealKind::Fade, delay_ms: 500, duration_ms: 400 };
        assert_eq!(text_progress(&r, 400, None), 0.0);
        assert!((text_progress(&r, 700, None) - 0.5).abs() < 1e-6);
        assert_eq!(text_progress(&r, 5000, None), 1.0);
        assert!((text_progress(&r, 5000, Some(100)) - 0.75).abs() < 1e-6);
        assert_eq!(text_progress(&r, 5000, Some(400)), 0.0);
        assert_eq!(reveal(RevealKind::SlideLeft, 0.0, 100.0, 10.0), (1.0, 100.0, 0.0));
        assert_eq!(reveal(RevealKind::SlideDown, 1.0, 100.0, 10.0), (1.0, 0.0, 0.0));
    }

    #[test]
    fn clipped_lines_stay_in_their_room() {
        let mut fonts = FontStore::new(Path::new("."));
        if fonts.get(None).is_none() {
            return;
        }
        let mut images = ImageCache::new(Path::new("."));
        let shape = ShapeStyle::default();
        let mut f = PlateField::new("Имя", "", 30.0, "#FFFFFF");
        f.overflow = Some(Overflow::Marquee);
        let mut narrow = look(&shape);
        narrow.width = Some(200.0);
        let long = ["Очень длинное имя гостя студии".to_string()];
        let parts = layout_plate(&narrow, &[f], &long, None, &mut fonts, &mut images).unwrap();
        assert!(!parts.is_static(None));
        let l = &parts.lines[0];
        assert_eq!(l.window, Some((20.0, 160.0)));
        let pm = compose(&parts, None, PlatePhase { t_ms: 0, hiding_ms: None }).unwrap();
        // nothing drawn over the right padding
        let x = (parts.ox + 190.0) as u32;
        assert!((0..pm.height()).all(|y| pm.pixel(x, y).unwrap() == pm.pixel(x, 0).unwrap()));
    }
}
