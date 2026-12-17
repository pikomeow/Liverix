//! Where the UI thread spends its time, in any build: `LVX_PROFILE=<file>`
//! appends every five seconds how long the messages of each kind took to
//! apply and how long the frames took to render:
//! `5.0 s: frames 12 (avg 9.1 ms, max 31 ms) · Status 10 × 0.8 ms · Rundown 3 × 21 ms`.
//! `LVX_PROFILE_SECTIONS=air,schedule,settings` opens these screens in turn,
//! 20 s each, and starts every report line with the screen.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use crate::net::Msg;

#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    frame_start: Option<Instant>,
    frames: (u32, Duration, Duration),
    kinds: BTreeMap<&'static str, (u32, Duration, Duration)>,
}

thread_local! {
    static FILE: Option<std::path::PathBuf> = std::env::var_os("LVX_PROFILE").map(Into::into);
    static STATS: RefCell<Stats> = RefCell::default();
    static SECTION: RefCell<String> = RefCell::default();
}

pub fn enabled() -> bool {
    FILE.with(|f| f.is_some())
}

/// Times the frames of the window.
pub fn watch(ui: &crate::shell::AppWindow) {
    if !enabled() {
        return;
    }
    let _ = ui.window().set_rendering_notifier(|state, _| match state {
        slint::RenderingState::BeforeRendering => STATS.with(|s| s.borrow_mut().frame_start = Some(Instant::now())),
        slint::RenderingState::AfterRendering => STATS.with(|s| {
            let mut s = s.borrow_mut();
            if let Some(t) = s.frame_start.take() {
                let took = t.elapsed();
                s.frames.0 += 1;
                s.frames.1 += took;
                s.frames.2 = s.frames.2.max(took);
            }
        }),
        _ => {}
    });
    let sections: Vec<String> =
        std::env::var("LVX_PROFILE_SECTIONS").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(String::from).collect();
    if sections.is_empty() {
        return;
    }
    let next = std::cell::Cell::new(0usize);
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(20), move || {
        let section = sections[next.get() % sections.len()].clone();
        next.set(next.get() + 1);
        SECTION.with(|s| *s.borrow_mut() = section.clone());
        STATS.with(|s| *s.borrow_mut() = Stats::default());
        super::with(move |c| super::shell::navigate(c, &section));
    });
    std::mem::forget(timer);
}

/// Name of a message for the report.
pub fn kind(m: &Msg) -> &'static str {
    match m {
        Msg::Scoped(_, m) | Msg::ForChannel(_, _, m) => kind(m),
        Msg::Channels(_) => "Channels",
        Msg::Status(_) => "Status",
        Msg::Rundown(_) => "Rundown",
        Msg::Library(_) => "Library",
        Msg::Playlists(_) => "Playlists",
        Msg::Schedules(_) => "Schedules",
        Msg::Rules(_) => "Rules",
        Msg::Graphics(_) => "Graphics",
        Msg::Preview(_) => "Preview",
        Msg::Jobs(_) => "Jobs",
        Msg::Thumb(..) => "Thumb",
        Msg::Event(_) => "Event",
        Msg::Apply(_) => "Apply",
        _ => "other",
    }
}

/// Work of kind `what` took `took`.
pub fn record(what: &'static str, took: Duration) {
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        let e = s.kinds.entry(what).or_default();
        e.0 += 1;
        e.1 += took;
        e.2 = e.2.max(took);
    });
    report();
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn report() {
    let Some(path) = FILE.with(Clone::clone) else { return };
    let line = STATS.with(|s| {
        let mut s = s.borrow_mut();
        let since = *s.since.get_or_insert_with(Instant::now);
        if since.elapsed() < Duration::from_secs(5) {
            return None;
        }
        let (n, total, max) = s.frames;
        let mut line = format!(
            "{} {:.1} s: frames {n} (avg {:.1} ms, max {:.0} ms)",
            SECTION.with(|s| s.borrow().clone()),
            since.elapsed().as_secs_f64(),
            if n > 0 { ms(total) / n as f64 } else { 0.0 },
            ms(max)
        );
        for (k, (n, total, max)) in &s.kinds {
            line += &format!(" · {k} {n} × {:.1} ms (max {:.0})", ms(*total) / *n as f64, ms(*max));
        }
        *s = Stats { since: Some(Instant::now()), ..Stats::default() };
        Some(line)
    });
    if let Some(line) = line
        && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}
