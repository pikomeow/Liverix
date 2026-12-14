//! Radio mode: the picture of an item that is only sound — a background,
//! the file's cover art and a visualisation of the sound.
//!
//! The cover is read from a second opening of the same file: decoding the
//! attached picture from the paced (`-re`) input makes ffmpeg read it as
//! fast as it can, and after `-ss` the picture is gone.

use lvx_core::config::{RadioVisual, VideoFormat};

use super::color::ffmpeg_color;
use super::{fps_str, sv};

/// What radio mode draws for one item.
#[derive(Debug, Clone, PartialEq)]
pub struct RadioJob {
    /// The file has embedded cover art and it is shown.
    pub cover: bool,
    /// Resolved background picture; the video background colour without one.
    pub background: Option<String>,
    pub visual: RadioVisual,
    /// `#RRGGBB`.
    pub color: String,
}

/// Inputs after the item itself (`1` background, `2` cover).
pub fn inputs(r: &RadioJob, input: &str, v: &VideoFormat) -> Vec<String> {
    let fps = fps_str(v.fps);
    let mut a = match &r.background {
        Some(bg) => sv(&["-loop", "1", "-framerate", &fps, "-i", bg]),
        None => {
            let src = format!("color=c={}:s={}x{}:r={fps}", ffmpeg_color(&v.background), v.width, v.height);
            sv(&["-f", "lavfi", "-i", &src])
        }
    };
    if r.cover {
        a.extend(sv(&["-i", input]));
    }
    a
}

/// Filter graph part that ends in `[rpic]` (the picture, frame-sized) and
/// `[ra]` (the sound, still to be processed), from audio stream `a_in`.
pub fn graph(r: &RadioJob, a_in: &str, v: &VideoFormat) -> String {
    let (w, h) = (v.width, v.height);
    let even = |x: u32| x.max(2) & !1;
    let tall = h > w;
    let c = ffmpeg_color(&r.color);
    let fps = fps_str(v.fps);
    let mut g = vec![
        format!("[{a_in}]asplit=2[ra][rvis]"),
        format!("[1:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1,format=yuv420p[rbg]"),
    ];
    let (vw, vh) = (even(w * 4 / 5), even(h / 6));
    let vis = match r.visual {
        RadioVisual::Spectrum => {
            Some(format!("showfreqs=s={vw}x{vh}:mode=bar:ascale=log:fscale=log:win_size=2048:colors={c}|{c}:rate={fps}"))
        }
        RadioVisual::Wave => Some(format!("showwaves=s={vw}x{vh}:mode=cline:draw=full:scale=sqrt:colors={c}|{c}:rate={fps}")),
        RadioVisual::None => None,
    };
    let mut last = "rbg";
    match vis {
        Some(f) => {
            g.push(format!("[rvis]{f},format=rgba[rw]"));
            g.push(format!("[rbg][rw]overlay=x=(W-w)/2:y=H-h-H/12:shortest=1[rb1]"));
            last = "rb1";
        }
        None => g.push("[rvis]anullsink".into()),
    }
    if r.cover {
        let side = even(if tall { w * 3 / 5 } else { h * 23 / 50 });
        let at = if tall { "x=(W-w)/2:y=H/6" } else { "x=W/10:y=(H-h)/2-H/14" };
        g.push(format!(
            "[2:v:0]scale={side}:{side}:force_original_aspect_ratio=decrease,setsar=1,loop=loop=-1:size=1:start=0,setpts=N/({fps})/TB,format=rgba[rc]"
        ));
        g.push(format!("[{last}][rc]overlay={at}[rb2]"));
        last = "rb2";
    }
    g.push(format!("[{last}]null[rpic]"));
    g.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> RadioJob {
        RadioJob { cover: true, background: None, visual: RadioVisual::Spectrum, color: "#1D9EE4".into() }
    }

    #[test]
    fn colour_background_cover_and_spectrum() {
        let v = VideoFormat::default();
        let i = inputs(&job(), "a.mp3", &v).join(" ");
        assert_eq!(i, "-f lavfi -i color=c=0x000000:s=1280x720:r=25 -i a.mp3");
        let g = graph(&job(), "0:a:0", &v);
        assert!(g.starts_with("[0:a:0]asplit=2[ra][rvis];"), "{g}");
        assert!(g.contains("[rvis]showfreqs=s=1024x120:"), "{g}");
        assert!(g.contains("colors=0x1D9EE4|0x1D9EE4"), "{g}");
        assert!(g.contains("[2:v:0]scale=330:330:"), "{g}");
        assert!(g.ends_with("[rb2]null[rpic]"), "{g}");
    }

    #[test]
    fn picture_background_no_cover_no_visual() {
        let r = RadioJob { cover: false, background: Some("bg.png".into()), visual: RadioVisual::None, ..job() };
        let v = VideoFormat::default();
        assert_eq!(inputs(&r, "a.mp3", &v).join(" "), "-loop 1 -framerate 25 -i bg.png");
        let g = graph(&r, "0:a:1", &v);
        assert!(g.contains("[rvis]anullsink"), "{g}");
        assert!(!g.contains("2:v"), "{g}");
        assert!(g.ends_with("[rbg]null[rpic]"), "{g}");
    }
}
