//! Nightly check of a channel and the morning report: are the library's
//! files still there and readable, and will the next day's plan play —
//! every planned file probed again, too short files, gaps filled by the
//! slate, planner warnings, configuration problems.
//!
//! Runs once a day at `night.at` of the channel (see [`spawn`]) or on
//! request; reports are kept in `reports/morning-<date>.json` of the
//! channel directory and announced as an event (a warning when something
//! needs a look).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use lvx_core::media::MediaKind;
use lvx_core::project::paths;
use lvx_core::rundown::WarningKind;
use lvx_core::{Ms, WallTime};

use crate::channel::ChannelHandle;
use crate::channel::events::{EventKind, Level};

/// Hours of plan the run-through covers.
pub const HOURS: i64 = 24;
/// Reports kept per channel.
const KEEP: usize = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub media: String,
    pub title: String,
    pub message: String,
    /// First time it airs in the checked plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub airs: Option<WallTime>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub at: WallTime,
    /// Checked plan window.
    pub from: WallTime,
    pub to: WallTime,
    /// Library items looked at (files only, not streams or scenes).
    pub files: usize,
    /// Files probed again (planned, or with an earlier error).
    pub probed: usize,
    /// Planned items in the window.
    pub items: usize,
    /// Time on the slate (gaps with nothing to play), ms.
    pub slate_ms: Ms,
    pub missing: Vec<Problem>,
    pub broken: Vec<Problem>,
    /// Planned for longer than the file lasts.
    pub short: Vec<Problem>,
    /// Planner warnings (gaps, overlaps, empty sources …).
    pub warnings: Vec<String>,
    /// Configuration problems (validation errors).
    pub config: Vec<String>,
}

impl Report {
    /// Problems that put the air at risk.
    pub fn problems(&self) -> usize {
        self.missing.len() + self.broken.len() + self.short.len() + self.config.len()
    }

    /// One line for events and notifications.
    pub fn summary(&self) -> String {
        if self.problems() == 0 && self.warnings.is_empty() && self.slate_ms == 0 {
            return format!("Ночная проверка: всё в порядке · {} в плане на сутки, {} файлов", self.items, self.files);
        }
        let mut parts = Vec::new();
        if !self.missing.is_empty() {
            parts.push(format!("нет файлов: {}", self.missing.len()));
        }
        if !self.broken.is_empty() {
            parts.push(format!("не читаются: {}", self.broken.len()));
        }
        if !self.short.is_empty() {
            parts.push(format!("короче плана: {}", self.short.len()));
        }
        if self.slate_ms > 0 {
            parts.push(format!("заставка {} мин", (self.slate_ms + 59_999) / 60_000));
        }
        if !self.warnings.is_empty() {
            parts.push(format!("предупреждений планировщика: {}", self.warnings.len()));
        }
        if !self.config.is_empty() {
            parts.push(format!("ошибок настроек: {}", self.config.len()));
        }
        format!("Ночная проверка: {}", parts.join(", "))
    }
}

pub fn dir(channel_dir: &Path) -> PathBuf {
    channel_dir.join("reports")
}

fn file(channel_dir: &Path, date: chrono::NaiveDate) -> PathBuf {
    dir(channel_dir).join(format!("morning-{}.json", date.format("%Y-%m-%d")))
}

/// The newest report.
pub fn latest(channel_dir: &Path) -> Option<Report> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir(channel_dir))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("morning-") && n.ends_with(".json")))
        .collect();
    names.sort();
    let text = std::fs::read(names.last()?).ok()?;
    serde_json::from_slice(&text).ok()
}

fn save(channel_dir: &Path, r: &Report) {
    let p = file(channel_dir, r.at.date());
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(json) = serde_json::to_vec_pretty(r) {
        let _ = lvx_core::project::files::write_atomic(&p, &json);
    }
    // rotate
    if let Ok(rd) = std::fs::read_dir(dir(channel_dir)) {
        let mut old: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("morning-")))
            .collect();
        old.sort();
        let n = old.len().saturating_sub(KEEP);
        for p in old.into_iter().take(n) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Check the channel now; the report is saved and announced.
pub async fn run(h: &ChannelHandle) -> Report {
    let now = chrono::Local::now().naive_local();
    let to = lvx_core::add_ms(now, HOURS * 3_600_000);
    let root = h.shared.root.clone();
    let ffprobe = h.shared.app.ffmpeg.ffprobe.clone();
    let hh = h.clone();
    let Ok((data, plan, config)) = tokio::task::spawn_blocking(move || {
        hh.read(|d| {
            let plan = crate::epg::plan_window(d, now, to, None, None);
            let config: Vec<String> = lvx_core::validate::validate_channel(d)
                .issues
                .into_iter()
                .filter(|i| i.severity == lvx_core::validate::Severity::Error)
                .map(|i| format!("{}: {}", i.location, i.message))
                .collect();
            (d.clone(), plan, config)
        })
    })
    .await
    else {
        return Report { at: now, from: now, to, config: vec!["план не собрался".into()], ..Default::default() };
    };

    // first airing and the longest planned use of each media
    let mut airs: BTreeMap<&str, (WallTime, Ms)> = BTreeMap::new();
    let mut slate_ms = 0;
    for it in &plan.items {
        if it.is_slate() || it.media.is_empty() {
            slate_ms += it.duration_ms;
            continue;
        }
        let e = airs.entry(it.media.as_str()).or_insert((it.start, 0));
        e.1 = e.1.max(it.seek_ms + it.duration_ms);
    }

    let mut r = Report { at: now, from: now, to, items: plan.items.len(), slate_ms, config, ..Default::default() };
    r.warnings = plan.warnings.iter().filter(|w| w.kind != WarningKind::MissingMedia).map(|w| w.message.clone()).collect();
    let mut probed = Vec::new();
    for m in &data.library.items {
        if m.is_url() || m.is_scene() || m.kind == MediaKind::Stream {
            continue;
        }
        r.files += 1;
        let planned = airs.get(m.id.as_str()).copied();
        let problem = |message: String| Problem { media: m.id.clone(), title: m.title.clone(), message, airs: planned.map(|p| p.0) };
        let path = paths::resolve_str(&root, &m.path);
        if !Path::new(&path).exists() {
            r.missing.push(problem(format!("нет файла {}", m.path)));
            continue;
        }
        // images need no probe; planned files and earlier failures do
        if m.kind == MediaKind::Image || (planned.is_none() && m.probe.error.is_none()) {
            continue;
        }
        r.probed += 1;
        match lvx_media::probe::probe(&ffprobe, &path).await {
            Ok(p) => {
                if let Some((_, need)) = planned
                    && p.duration_ms > 0
                    && p.duration_ms + 1000 < need
                {
                    r.short.push(problem(format!(
                        "файл {} с, а в плане {} с",
                        p.duration_ms / 1000,
                        need / 1000
                    )));
                }
                probed.push((m.id.clone(), Ok(p)));
            }
            Err(e) => {
                r.broken.push(problem(e.to_string()));
                probed.push((m.id.clone(), Err(e.to_string())));
            }
        }
    }
    // keep what was learned
    if !probed.is_empty() {
        let root2 = root.clone();
        let _ = h
            .modify(move |d| {
                for (id, res) in probed {
                    if let Some(m) = d.library.get_mut(&id) {
                        match res {
                            Ok(p) => {
                                m.duration = lvx_core::Dur(p.duration_ms);
                                m.probe = p.info;
                                crate::library::attach_subtitles(m, &root2);
                            }
                            Err(e) => m.probe.error = Some(e),
                        }
                    }
                }
                Ok(())
            })
            .await;
    }
    for list in [&mut r.missing, &mut r.broken, &mut r.short] {
        // what airs first comes first; what does not air at all, last
        list.sort_by_key(|p| (p.airs.is_none(), p.airs));
    }
    let channel_dir = data.dir.clone();
    let saved = r.clone();
    let _ = tokio::task::spawn_blocking(move || save(&channel_dir, &saved)).await;
    let level = if r.problems() > 0 { Level::Warning } else { Level::Info };
    h.publish(level, EventKind::Message { text: r.summary() });
    r
}

/// Check every channel once a day at its `night.at` (local time), when the
/// day's report is not there yet.
pub fn spawn(channels: Arc<RwLock<BTreeMap<String, ChannelHandle>>>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let now = chrono::Local::now().naive_local();
            let due: Vec<ChannelHandle> = channels
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .filter(|h| {
                    h.read(|d| {
                        let n = &d.config.night;
                        n.enabled && n.time().is_some_and(|t| now.time() >= t) && !file(&d.dir, now.date()).exists()
                    })
                })
                .cloned()
                .collect();
            for h in due {
                let r = run(&h).await;
                tracing::info!(channel = %h.shared.id, "{}", r.summary());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_names_what_to_look_at() {
        let mut r = Report { items: 40, files: 120, ..Default::default() };
        assert!(r.summary().contains("всё в порядке"));
        r.missing.push(Problem { media: "a".into(), title: "A".into(), message: "нет файла".into(), airs: None });
        r.slate_ms = 61_000;
        let s = r.summary();
        assert!(s.contains("нет файлов: 1") && s.contains("заставка 2 мин"), "{s}");
        assert_eq!(r.problems(), 1);
    }

    #[test]
    fn reports_are_saved_rotated_and_read_back() {
        let t = tempfile::tempdir().unwrap();
        let base = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(4, 30, 0).unwrap();
        for d in 0..(KEEP as i64 + 3) {
            let r = Report { at: base + chrono::Duration::days(d), items: d as usize, ..Default::default() };
            save(t.path(), &r);
        }
        assert_eq!(std::fs::read_dir(dir(t.path())).unwrap().count(), KEEP);
        assert_eq!(latest(t.path()).unwrap().items, KEEP + 2);
    }
}
