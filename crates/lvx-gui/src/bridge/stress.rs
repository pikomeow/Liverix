//! Load test of debug builds: `LVX_STRESS=<events per second>` feeds fake
//! channel events into the message queue, and every second the time the UI
//! thread spent applying messages is printed to stderr, or appended to the
//! file `LVX_STRESS_LOG` (a windowed build has no console):
//! `stress: 1000 msgs in 37 batches, busy 12 ms/s, longest batch 3 ms`.

use std::cell::Cell;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::net::{Msg, Wake};

pub fn start(tx: Sender<Msg>, wake: Wake) {
    let Some(rate) = std::env::var("LVX_STRESS").ok().and_then(|v| v.parse::<u32>().ok()).filter(|r| *r > 0) else { return };
    // `LVX_STRESS_SECTION=log`: the screen to load (the log redraws most)
    if let Ok(section) = std::env::var("LVX_STRESS_SECTION") {
        slint::Timer::single_shot(Duration::from_secs(1), move || super::with(move |c| super::shell::navigate(c, &section)));
    }
    // ten portions a second
    let per_tick = rate.div_ceil(10);
    std::thread::spawn(move || {
        let mut i: u64 = 0;
        loop {
            for _ in 0..per_tick {
                i += 1;
                let level = if i % 50 == 0 { "warning" } else { "info" };
                let event = json!({
                    "type": "message",
                    "level": level,
                    "channel": "stress",
                    "at": chrono::Utc::now().to_rfc3339(),
                    "text": format!("stress event {i}"),
                });
                if tx.send(Msg::Event(event)).is_err() {
                    return;
                }
            }
            wake();
            std::thread::sleep(Duration::from_millis(100));
        }
    });
}

thread_local! {
    static STATS: Cell<(Instant, usize, usize, Duration, Duration)> =
        Cell::new((Instant::now(), 0, 0, Duration::ZERO, Duration::ZERO));
}

/// One pump applied `n` messages in `took`.
pub fn pumped(n: usize, took: Duration) {
    if std::env::var_os("LVX_STRESS").is_none() {
        return;
    }
    STATS.with(|s| {
        let (since, msgs, batches, busy, longest) = s.get();
        let (msgs, batches, busy, longest) = (msgs + n, batches + 1, busy + took, longest.max(took));
        if since.elapsed() >= Duration::from_secs(1) {
            let secs = since.elapsed().as_secs_f64();
            let line = format!(
                "stress: {msgs} msgs in {batches} batches, busy {:.0} ms/s, longest batch {} ms",
                busy.as_secs_f64() * 1000.0 / secs,
                longest.as_millis()
            );
            match std::env::var_os("LVX_STRESS_LOG") {
                Some(path) => {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        let _ = writeln!(f, "{line}");
                    }
                }
                None => eprintln!("{line}"),
            }
            s.set((Instant::now(), 0, 0, Duration::ZERO, Duration::ZERO));
        } else {
            s.set((since, msgs, batches, busy, longest));
        }
    });
}
