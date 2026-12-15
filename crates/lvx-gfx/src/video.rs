//! Video with transparency behind plates (WebM VP8/VP9 with alpha, MOV
//! ProRes 4444 / PNG). FFmpeg decodes a file once, at the size it is drawn,
//! into memory: each frame is cut to its visible part and compressed, so a
//! lower third that is mostly transparent takes little room. Frames come in
//! while the decoder runs; the compositor never waits for it (a frame not
//! decoded yet is replaced by the nearest one before it).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use tiny_skia::Pixmap;

type Result<T> = std::result::Result<T, String>;

/// Finds a media program (`ffmpeg`, `ffprobe`) by its configured name.
type Resolver = fn(&str) -> PathBuf;

struct Tools {
    ffmpeg: String,
    ffprobe: String,
    resolve: Resolver,
}

static TOOLS: RwLock<Option<Tools>> = RwLock::new(None);

/// Tell the decoder which FFmpeg to run: the configured names and how to
/// turn a name into the program (shipped or installed copies).
pub fn set_tools(ffmpeg: &str, ffprobe: &str, resolve: Resolver) {
    *TOOLS.write().unwrap_or_else(|e| e.into_inner()) = Some(Tools { ffmpeg: ffmpeg.into(), ffprobe: ffprobe.into(), resolve });
}

fn program(ffprobe: bool) -> PathBuf {
    match &*TOOLS.read().unwrap_or_else(|e| e.into_inner()) {
        Some(t) => (t.resolve)(if ffprobe { &t.ffprobe } else { &t.ffmpeg }),
        None => PathBuf::from(if ffprobe { "ffprobe" } else { "ffmpeg" }),
    }
}

fn command(ffprobe: bool) -> Command {
    let mut c = Command::new(program(ffprobe));
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

pub fn is_video(path: &str) -> bool {
    Path::new(path).extension().and_then(|x| x.to_str()).is_some_and(|x| ["webm", "mov", "mkv"].iter().any(|e| x.eq_ignore_ascii_case(e)))
}

/// What ffprobe says about a file.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    pub fps: f64,
    pub codec: String,
}

/// `num/den` of ffprobe's frame rates.
fn ratio(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
    (n > 0.0 && d > 0.0).then_some(n / d)
}

/// Read ffprobe's JSON.
pub fn parse_probe(json: &Value) -> Result<VideoInfo> {
    let s = json["streams"].get(0).ok_or("в файле нет видео")?;
    let width = s["width"].as_u64().ok_or("нет ширины кадра")? as u32;
    let height = s["height"].as_u64().ok_or("нет высоты кадра")? as u32;
    let fps = s["avg_frame_rate"].as_str().and_then(ratio).or_else(|| s["r_frame_rate"].as_str().and_then(ratio)).unwrap_or(25.0);
    let secs = |v: &Value| v.as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| *d > 0.0);
    let duration = secs(&s["duration"])
        .or_else(|| secs(&json["format"]["duration"]))
        .or_else(|| s["nb_frames"].as_str().and_then(|n| n.parse::<f64>().ok()).map(|n| n / fps))
        .ok_or("неизвестна длительность")?;
    Ok(VideoInfo {
        width,
        height,
        duration_ms: (duration * 1000.0).round().max(1.0) as u32,
        fps: fps.clamp(1.0, 120.0),
        codec: s["codec_name"].as_str().unwrap_or_default().to_string(),
    })
}

type ProbeKey = (PathBuf, Option<SystemTime>);
static PROBES: OnceLock<Mutex<HashMap<ProbeKey, VideoInfo>>> = OnceLock::new();

/// Size, length and codec of the file `path` (cached while it is unchanged).
pub fn probe(path: &Path) -> Result<VideoInfo> {
    let key = (path.to_path_buf(), std::fs::metadata(path).and_then(|m| m.modified()).ok());
    if let Some(i) = PROBES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(i.clone());
    }
    if !path.is_file() {
        return Err(format!("{}: файл не найден", path.display()));
    }
    let out = command(true)
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
        .arg("stream=codec_name,width,height,avg_frame_rate,r_frame_rate,duration,nb_frames:format=duration")
        .args(["-of", "json"])
        .arg(path)
        .output()
        .map_err(|e| format!("ffprobe: {e}"))?;
    if !out.status.success() {
        return Err(format!("ffprobe: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let json: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("ffprobe: {e}"))?;
    let info = parse_probe(&json)?;
    PROBES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(key, info.clone());
    Ok(info)
}

type Pending = HashMap<PathBuf, Option<(Instant, Result<VideoInfo>)>>;
static PENDING: OnceLock<Mutex<Pending>> = OnceLock::new();

/// [`probe`] without waiting: `None` while ffprobe runs in the background
/// (the render thread must not stop for it). A failure is tried again
/// after a while, a changed file at once.
pub fn info(path: &Path) -> Option<Result<VideoInfo>> {
    let mut pending = lock(PENDING.get_or_init(Default::default));
    if let Some(entry) = pending.get(path) {
        let (at, r) = entry.as_ref()?;
        let stale = match r {
            Ok(i) => probe_cached(path).as_ref() != Some(i),
            Err(_) => at.elapsed() > Duration::from_secs(10),
        };
        if !stale {
            return Some(r.clone());
        }
    }
    if let Some(i) = probe_cached(path) {
        pending.insert(path.to_path_buf(), Some((Instant::now(), Ok(i.clone()))));
        return Some(Ok(i));
    }
    pending.insert(path.to_path_buf(), None);
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let r = probe(&path);
        lock(PENDING.get_or_init(Default::default)).insert(path, Some((Instant::now(), r)));
    });
    None
}

fn probe_cached(path: &Path) -> Option<VideoInfo> {
    let key = (path.to_path_buf(), std::fs::metadata(path).and_then(|m| m.modified()).ok());
    lock(PROBES.get_or_init(Default::default)).get(&key).cloned()
}

/// Decoder of a codec that keeps the alpha channel: FFmpeg's own VP8/VP9
/// decoders drop it, libvpx keeps it.
fn decoder(codec: &str) -> Option<&'static str> {
    match codec {
        "vp9" => Some("libvpx-vp9"),
        "vp8" => Some("libvpx"),
        _ => None,
    }
}

/// FFmpeg arguments decoding `path` to raw RGBA frames of `w` x `h` from
/// `start_ms`, at most `frames` of them.
fn decode_args(path: &Path, info: &VideoInfo, w: u32, h: u32, start_ms: u32, frames: Option<u32>) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = ["-v", "error", "-nostdin"].iter().map(Into::into).collect();
    if start_ms > 0 {
        a.extend(["-ss".into(), format!("{:.3}", start_ms as f64 / 1000.0).into()]);
    }
    if let Some(d) = decoder(&info.codec) {
        a.extend(["-c:v".into(), d.into()]);
    }
    a.extend(["-i".into(), path.as_os_str().to_owned(), "-an".into(), "-sn".into(), "-dn".into()]);
    if let Some(n) = frames {
        a.extend(["-frames:v".into(), n.to_string().into()]);
    }
    let mut vf = String::new();
    if info.fps > 60.0 {
        vf.push_str("fps=50,");
    }
    vf.push_str(&format!("scale={w}:{h}:flags=bicubic,format=rgba"));
    a.extend(["-vf".into(), vf.into(), "-f".into(), "rawvideo".into(), "-pix_fmt".into(), "rgba".into(), "pipe:1".into()]);
    a
}

/// Visible part of a straight-alpha RGBA frame: (x, y, w, h), `None` when
/// it is all transparent.
pub fn alpha_bbox(rgba: &[u8], w: u32, h: u32, threshold: u8) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..h {
        let row = &rgba[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        let mut any = false;
        for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
            if p[3] > threshold {
                any = true;
                x0 = x0.min(x as u32);
                x1 = x1.max(x as u32);
            }
        }
        if any {
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    (x0 <= x1 && y0 <= y1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// One frame: its visible part, premultiplied and compressed.
struct Frame {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    data: Vec<u8>,
}

impl Frame {
    fn pack(rgba: &[u8], w: u32, h: u32) -> Frame {
        let Some((x, y, cw, ch)) = alpha_bbox(rgba, w, h, 0) else { return Frame { x: 0, y: 0, w: 0, h: 0, data: Vec::new() } };
        let mut part = Vec::with_capacity((cw * ch * 4) as usize);
        for row in y..y + ch {
            let start = ((row * w + x) * 4) as usize;
            for p in rgba[start..start + (cw * 4) as usize].as_chunks::<4>().0 {
                let a = p[3] as u16;
                let m = |c: u8| ((c as u16 * a + 127) / 255) as u8;
                part.extend_from_slice(&[m(p[0]), m(p[1]), m(p[2]), p[3]]);
            }
        }
        Frame { x, y, w: cw, h: ch, data: lz4_flex::compress_prepend_size(&part) }
    }

    fn unpack(&self) -> Option<Pixmap> {
        if self.w == 0 {
            return None;
        }
        let data = lz4_flex::decompress_size_prepended(&self.data).ok()?;
        let size = tiny_skia::IntSize::from_wh(self.w, self.h)?;
        Pixmap::from_vec(data, size)
    }
}

/// A part of the frame with where it goes.
#[derive(Clone)]
pub struct VideoFrame {
    pub pixmap: Arc<Pixmap>,
    pub x: u32,
    pub y: u32,
}

/// Compressed frames all clips may hold together.
const MEMORY_LIMIT: usize = 1 << 30;
/// A clip nobody drew for this long is dropped.
const IDLE: Duration = Duration::from_secs(90);

pub struct VideoClip {
    size: (u32, u32),
    info: Mutex<Option<VideoInfo>>,
    frames: Mutex<Vec<Arc<Frame>>>,
    /// Frames per second of the decoded frames.
    rate: Mutex<f64>,
    bytes: Mutex<usize>,
    done: AtomicBool,
    error: Mutex<Option<String>>,
    used: Mutex<Instant>,
    stop: AtomicBool,
    /// The last frame unpacked (index, picture): a held frame is unpacked once.
    last: Mutex<Option<(usize, Option<VideoFrame>)>>,
}

type Key = (PathBuf, u32, u32);
static CLIPS: OnceLock<Mutex<HashMap<Key, Arc<VideoClip>>>> = OnceLock::new();

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for VideoClip {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl VideoClip {
    /// The clip of `path` drawn at `w` x `h`; decoding starts on first use.
    pub fn get(path: &Path, w: u32, h: u32) -> Arc<VideoClip> {
        let key = (path.to_path_buf(), w.clamp(1, 4096), h.clamp(1, 4096));
        let mut clips = lock(CLIPS.get_or_init(Default::default));
        clips.retain(|k, c| k == &key || lock(&c.used).elapsed() < IDLE);
        if let Some(c) = clips.get(&key) {
            *lock(&c.used) = Instant::now();
            return c.clone();
        }
        let clip = Arc::new(VideoClip {
            size: (key.1, key.2),
            info: Mutex::new(None),
            frames: Mutex::new(Vec::new()),
            rate: Mutex::new(25.0),
            bytes: Mutex::new(0),
            done: AtomicBool::new(false),
            error: Mutex::new(None),
            used: Mutex::new(Instant::now()),
            stop: AtomicBool::new(false),
            last: Mutex::new(None),
        });
        let weak = Arc::downgrade(&clip);
        let path = key.0.clone();
        let spawned = std::thread::Builder::new().name("gfx-video".into()).spawn(move || {
            let result = decode(&path, &weak);
            if let Some(c) = weak.upgrade() {
                if let Err(message) = result {
                    tracing::warn!(path = %path.display(), %message, "plate video failed");
                    *lock(&c.error) = Some(message);
                }
                c.done.store(true, Ordering::Relaxed);
            }
        });
        if let Err(e) = spawned {
            *lock(&clip.error) = Some(e.to_string());
            clip.done.store(true, Ordering::Relaxed);
        }
        clips.insert(key, clip.clone());
        clip
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Length of the file (`None` until ffprobe answered).
    pub fn duration_ms(&self) -> Option<u32> {
        lock(&self.info).as_ref().map(|i| i.duration_ms)
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    /// Wait until decoding ends (editor snapshots), at most `timeout`.
    pub fn wait(&self, timeout: Duration) {
        let started = Instant::now();
        while !self.is_done() && started.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The frame at `t_ms` into the file: the nearest decoded one at or
    /// before it. `None`: nothing decoded yet, or the frame is empty.
    pub fn frame(&self, t_ms: u32) -> Option<VideoFrame> {
        *lock(&self.used) = Instant::now();
        let rate = *lock(&self.rate);
        let frames = lock(&self.frames);
        if frames.is_empty() {
            return None;
        }
        let i = ((t_ms as f64 * rate / 1000.0).floor() as usize).min(frames.len() - 1);
        let mut last = lock(&self.last);
        if let Some((j, f)) = &*last
            && *j == i
        {
            return f.clone();
        }
        let f = &frames[i];
        let out = f.unpack().map(|p| VideoFrame { pixmap: Arc::new(p), x: f.x, y: f.y });
        *last = Some((i, out.clone()));
        out
    }
}

fn decode(path: &Path, clip: &std::sync::Weak<VideoClip>) -> Result<()> {
    let info = probe(path)?;
    let Some(c) = clip.upgrade() else { return Ok(()) };
    let (w, h) = c.size;
    *lock(&c.info) = Some(info.clone());
    *lock(&c.rate) = if info.fps > 60.0 { 50.0 } else { info.fps };
    drop(c);
    let mut child = command(false)
        .args(decode_args(path, &info, w, h, 0, None))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let mut stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let mut out = child.stdout.take().ok_or("ffmpeg: no output")?;
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let mut result = Ok(());
    loop {
        if let Err(e) = out.read_exact(&mut buf) {
            if e.kind() != std::io::ErrorKind::UnexpectedEof {
                result = Err(format!("ffmpeg: {e}"));
            }
            break;
        }
        let Some(c) = clip.upgrade() else { break };
        if c.stop.load(Ordering::Relaxed) {
            break;
        }
        let f = Frame::pack(&buf, w, h);
        let total = total_bytes() + f.data.len();
        if total > MEMORY_LIMIT {
            result = Err("видео слишком большое для памяти: показана часть".into());
            break;
        }
        *lock(&c.bytes) += f.data.len();
        lock(&c.frames).push(Arc::new(f));
    }
    let _ = child.kill();
    let status = child.wait();
    let stderr = errors.join().unwrap_or_default();
    let decoded = clip.upgrade().is_some_and(|c| !lock(&c.frames).is_empty());
    if result.is_ok() && !decoded && clip.upgrade().is_some() {
        let why = stderr.lines().last().unwrap_or("").trim().to_string();
        result = Err(if why.is_empty() { format!("ffmpeg: нет кадров ({status:?})") } else { format!("ffmpeg: {why}") });
    }
    result
}

fn total_bytes() -> usize {
    lock(CLIPS.get_or_init(Default::default)).values().map(|c| *lock(&c.bytes)).sum()
}

/// Where the picture is in the frame at `at_ms` (x, y, w, h in pixels of
/// the file); the whole frame when it is empty. For a default text area.
pub fn visible_area(path: &Path, at_ms: u32) -> Result<[f32; 4]> {
    let info = probe(path)?;
    let (w, h) = (info.width, info.height);
    let out = command(false).args(decode_args(path, &info, w, h, at_ms, Some(1))).output().map_err(|e| format!("ffmpeg: {e}"))?;
    let size = (w * h * 4) as usize;
    if out.stdout.len() < size {
        return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("нет кадра").trim()));
    }
    Ok(match alpha_bbox(&out.stdout[..size], w, h, 16) {
        Some((x, y, bw, bh)) => [x as f32, y as f32, bw as f32, bh as f32],
        None => [0.0, 0.0, w as f32, h as f32],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ffprobe() {
        let json = serde_json::json!({
            "streams": [{"codec_name": "vp9", "width": 1280, "height": 160, "avg_frame_rate": "25/1", "duration": "3.6"}],
            "format": {"duration": "3.600000"}
        });
        let i = parse_probe(&json).unwrap();
        assert_eq!((i.width, i.height, i.duration_ms, i.fps, i.codec.as_str()), (1280, 160, 3600, 25.0, "vp9"));
        // WebM keeps the length on the container only
        let json = serde_json::json!({
            "streams": [{"codec_name": "vp8", "width": 10, "height": 10, "avg_frame_rate": "30000/1001"}],
            "format": {"duration": "2.0"}
        });
        let i = parse_probe(&json).unwrap();
        assert_eq!(i.duration_ms, 2000);
        assert!((i.fps - 29.97).abs() < 0.01);
        assert!(parse_probe(&serde_json::json!({"streams": []})).is_err());
    }

    #[test]
    fn frames_keep_their_visible_part_only() {
        let (w, h) = (8u32, 4u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for (x, y) in [(2, 1), (5, 2)] {
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 128]);
        }
        assert_eq!(alpha_bbox(&rgba, w, h, 0), Some((2, 1, 4, 2)));
        let f = Frame::pack(&rgba, w, h);
        assert_eq!((f.x, f.y, f.w, f.h), (2, 1, 4, 2));
        let p = f.unpack().unwrap();
        let px = p.pixel(0, 0).unwrap();
        // premultiplied
        assert_eq!((px.red(), px.alpha()), (128, 128));
        assert_eq!(p.pixel(1, 0).unwrap().alpha(), 0);
        assert!(Frame::pack(&[0; 16], 2, 2).unpack().is_none());
    }

    /// Needs an FFmpeg with libvpx on PATH; skipped otherwise.
    #[test]
    fn decodes_vp9_with_alpha() {
        let dir = std::env::temp_dir().join(format!("lvx-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("alpha.webm");
        // a red box on a transparent frame, one second
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x32:d=1:r=10,format=rgba"])
            .args(["-vf", "geq=r=255:g=0:b=0:a='if(between(X,8,23)*between(Y,8,15),255,0)'"])
            .args(["-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p", "-auto-alt-ref", "0"])
            .arg(&file)
            .output();
        if !made.is_ok_and(|o| o.status.success()) {
            eprintln!("no ffmpeg with libvpx-vp9: skipped");
            return;
        }
        let info = probe(&file).unwrap();
        assert_eq!((info.width, info.height, info.codec.as_str()), (64, 32, "vp9"));
        let area = visible_area(&file, 500).unwrap();
        assert!((area[0] - 8.0).abs() <= 1.0 && (area[2] - 16.0).abs() <= 2.0, "{area:?}");
        let clip = VideoClip::get(&file, 64, 32);
        clip.wait(Duration::from_secs(20));
        assert_eq!(clip.error(), None);
        let f = clip.frame(500).expect("a frame");
        assert!(f.x >= 7 && f.x <= 9, "transparent around the box: {}", f.x);
        assert_eq!(clip.duration_ms(), Some(1000));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
