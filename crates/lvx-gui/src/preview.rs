//! Playing a library file in the library's viewer: the server decodes it
//! from a position (`…/media/{id}/play/audio.pcm` and `video.mjpeg`) and
//! this plays the sound through the default device and paces the frames.
//!
//! The sound is the clock: a frame is shown when the sound reaches its time
//! (late frames are skipped without decoding). Without sound a wall clock
//! runs. Pausing or seeking drops the [`Playback`] and starts a new one at
//! the position; dropping stops both threads and the server's ffmpeg.

use std::io::Read;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::listen::{decode, level};
use crate::net::Frame;
use crate::net::api::Api;
use crate::net::poller::decode_jpeg;

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// 50 ms of s16le stereo.
const CHUNK: usize = RATE as usize / 20 * 4;
const CHUNK_MS: u64 = 50;
/// Sound queued ahead of the device (≈ 400 ms): enough against network
/// hiccups, short enough for the volume to follow quickly.
const AHEAD: usize = 8;
/// ureq's body timeout is a budget for the whole body, not for each read:
/// longer than any file.
const BODY: Duration = Duration::from_secs(24 * 3600);

/// What to play.
pub struct Start {
    /// `/channels/{ch}/media/{id}/play` (encoded).
    pub base: String,
    pub at_ms: u64,
    pub sound: bool,
    pub picture: bool,
    pub fps: u32,
    pub width: u32,
    pub volume: f32,
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    volume: AtomicU32,
    level: AtomicU32,
    /// ms of sound played (the clock while there is sound)
    played: AtomicU64,
    /// the sound started / ran out
    sound_on: AtomicBool,
    sound_done: AtomicBool,
    picture_done: AtomicBool,
    /// When the sound ran out (the clock goes on from there).
    sound_end: Mutex<Option<(Instant, u64)>>,
    frame: Mutex<Option<Frame>>,
    error: Mutex<Option<String>>,
}

pub struct Playback {
    shared: Arc<Shared>,
    started: Instant,
    at_ms: u64,
    sound: bool,
    picture: bool,
}

impl Playback {
    pub fn start(api: &Api, s: Start) -> Playback {
        let shared = Arc::new(Shared::default());
        shared.volume.store(s.volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        let p = Playback { shared: shared.clone(), started: Instant::now(), at_ms: s.at_ms, sound: s.sound, picture: s.picture };
        if s.sound {
            let (api, sh) = (api.clone(), shared.clone());
            let path = format!("{}/audio.pcm?at={}", s.base, s.at_ms);
            spawn("lvx-preview-sound", &shared, move || sound(&api, &path, &sh));
        } else {
            shared.sound_done.store(true, Ordering::Relaxed);
        }
        if s.picture {
            let (api, sh) = (api.clone(), shared.clone());
            let path = format!("{}/video.mjpeg?at={}&fps={}&w={}", s.base, s.at_ms, s.fps, s.width);
            let clock = p.clock();
            spawn("lvx-preview-picture", &shared, move || picture(&api, &path, s.fps, &sh, &clock));
        } else {
            shared.picture_done.store(true, Ordering::Relaxed);
        }
        p
    }

    fn clock(&self) -> Clock {
        Clock { shared: self.shared.clone(), started: self.started, sound: self.sound }
    }

    /// Position in the file, ms.
    pub fn position(&self) -> u64 {
        self.at_ms + self.clock().now()
    }

    /// Everything was played.
    pub fn finished(&self) -> bool {
        self.shared.sound_done.load(Ordering::Relaxed) && self.shared.picture_done.load(Ordering::Relaxed)
    }

    /// Waiting for the first sound or picture.
    pub fn waiting(&self) -> bool {
        let sound = self.sound && !self.shared.sound_on.load(Ordering::Relaxed) && !self.shared.sound_done.load(Ordering::Relaxed);
        sound || (self.picture && !self.sound && self.shared.frame.lock().map(|f| f.is_none()).unwrap_or(false) && !self.finished())
    }

    /// The newest frame not shown yet.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn set_volume(&self, v: f32) {
        self.shared.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Peak of the sound now playing, 0.0 … 1.0.
    pub fn level(&self) -> f32 {
        if self.shared.sound_done.load(Ordering::Relaxed) { 0.0 } else { f32::from_bits(self.shared.level.load(Ordering::Relaxed)) }
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn spawn(name: &str, shared: &Arc<Shared>, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        *shared.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
    }
}

/// Time played since the start: the sound's, or a wall clock.
struct Clock {
    shared: Arc<Shared>,
    started: Instant,
    sound: bool,
}

impl Clock {
    fn now(&self) -> u64 {
        if !self.sound {
            return self.started.elapsed().as_millis() as u64;
        }
        if let Some((at, played)) = *self.shared.sound_end.lock().unwrap_or_else(|e| e.into_inner()) {
            return played + at.elapsed().as_millis() as u64;
        }
        self.shared.played.load(Ordering::Relaxed)
    }
}

fn sound(api: &Api, path: &str, s: &Shared) {
    let finish = |played: u64| {
        *s.sound_end.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), played));
        s.sound_done.store(true, Ordering::Relaxed);
    };
    let mut body = match api.stream(path, BODY) {
        Ok(b) => b,
        Err(e) => {
            *s.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            return finish(0);
        }
    };
    let mut sink = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => sink,
        Err(e) => {
            *s.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("Нет звукового устройства: {e}"));
            return finish(0);
        }
    };
    sink.log_on_drop(false);
    let player = rodio::Player::connect_new(sink.mixer());
    let mut buf = vec![0u8; CHUNK];
    let mut appended: u64 = 0;
    let played = |player: &rodio::Player, appended: u64| appended.saturating_sub(player.len() as u64) * CHUNK_MS;
    loop {
        if s.stop.load(Ordering::Relaxed) {
            player.stop();
            return;
        }
        let n = read_full(&mut body, &mut buf);
        if n == 0 {
            break;
        }
        let samples = decode(&buf[..n - n % 4]);
        // wait for room: the server's ffmpeg waits with us
        while player.len() >= AHEAD && !s.stop.load(Ordering::Relaxed) {
            s.played.store(played(&player, appended), Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(10));
        }
        player.set_volume(f32::from_bits(s.volume.load(Ordering::Relaxed)));
        s.level.store(level(&samples).to_bits(), Ordering::Relaxed);
        player.append(rodio::buffer::SamplesBuffer::new(
            NonZero::new(CHANNELS).expect("channels"),
            NonZero::new(RATE).expect("rate"),
            samples,
        ));
        appended += 1;
        s.sound_on.store(true, Ordering::Relaxed);
        s.played.store(played(&player, appended), Ordering::Relaxed);
        if n < CHUNK {
            break;
        }
    }
    // the end of the file: let the queue play out
    while !player.empty() && !s.stop.load(Ordering::Relaxed) {
        player.set_volume(f32::from_bits(s.volume.load(Ordering::Relaxed)));
        s.played.store(played(&player, appended), Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(10));
    }
    finish(appended * CHUNK_MS);
}

/// Read until `buf` is full or the stream ends; how much was read.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

fn picture(api: &Api, path: &str, fps: u32, s: &Shared, clock: &Clock) {
    let done = || s.picture_done.store(true, Ordering::Relaxed);
    let mut body = match api.stream(path, BODY) {
        Ok(b) => b,
        Err(e) => {
            *s.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            return done();
        }
    };
    let mut frames = Frames::default();
    let mut chunk = vec![0u8; 64 * 1024];
    let frame_ms = 1000.0 / fps.max(1) as f64;
    let mut k: u64 = 0;
    loop {
        if s.stop.load(Ordering::Relaxed) {
            return;
        }
        let jpeg = match frames.next() {
            Some(j) => j,
            None => match body.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    frames.push(&chunk[..n]);
                    continue;
                }
            },
        };
        let due = (k as f64 * frame_ms) as u64;
        k += 1;
        // late by more than two frames: skip it without decoding
        if clock.now() > due + 2 * frame_ms as u64 && k > 1 {
            continue;
        }
        let Some(frame) = decode_jpeg(&jpeg) else { continue };
        while clock.now() < due && !s.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        *s.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
    }
    done();
}

/// One picture at `at_ms` (a paused video after seeking).
pub fn still(api: &Api, base: &str, at_ms: u64, width: u32) -> Option<Frame> {
    let mut body = api.stream(&format!("{base}/video.mjpeg?at={at_ms}&fps=1&w={width}"), Duration::from_secs(20)).ok()?;
    let mut frames = Frames::default();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        if let Some(j) = frames.next() {
            return decode_jpeg(&j);
        }
        match body.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => frames.push(&chunk[..n]),
        }
    }
}

/// JPEG frames out of a byte stream (`FFD8` … `FFD9`, one after another).
#[derive(Default)]
struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    fn next(&mut self) -> Option<Vec<u8>> {
        let start = self.buf.windows(2).position(|w| w == [0xFF, 0xD8])?;
        // inside the coded data 0xFF is always followed by 0x00 or a
        // restart marker: FFD9 only ends the picture
        let end = self.buf[start + 2..].windows(2).position(|w| w == [0xFF, 0xD9])? + start + 4;
        let jpeg = self.buf[start..end].to_vec();
        self.buf.drain(..end);
        Some(jpeg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_split_on_markers() {
        let mut f = Frames::default();
        f.push(&[0xFF, 0xD8, 1, 2, 0xFF, 0x00, 3]);
        assert_eq!(f.next(), None);
        f.push(&[0xFF, 0xD9, 0xFF, 0xD8, 9]);
        assert_eq!(f.next(), Some(vec![0xFF, 0xD8, 1, 2, 0xFF, 0x00, 3, 0xFF, 0xD9]));
        assert_eq!(f.next(), None);
        f.push(&[0xFF, 0xD9]);
        assert_eq!(f.next(), Some(vec![0xFF, 0xD8, 9, 0xFF, 0xD9]));
    }

    #[test]
    fn a_short_read_is_completed() {
        let data: Vec<u8> = (0..10).collect();
        let mut r = std::io::Cursor::new(data).chain(std::io::Cursor::new(vec![10, 11]));
        let mut buf = [0u8; 8];
        assert_eq!(read_full(&mut r, &mut buf), 8);
        assert_eq!(read_full(&mut r, &mut buf), 4);
        assert_eq!(read_full(&mut r, &mut buf), 0);
    }
}
