//! Media library model.
//!
//! * [`folders`] — virtual folders of the library
//! * [`categories`] — the library's own categories with icons
//! * [`display`] — per-item display settings (scaling, crop, filters)
//! * [`scene`] — scenes: background + music composed on air
//! * [`edit`] — video editor changes (trim, hidden areas, crop, sound)

pub mod categories;
pub mod display;
pub mod edit;
pub mod folders;
pub mod scene;
pub mod shared;
pub mod subtitles;
pub mod web;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

use crate::{Dur, Ms};
pub use categories::Category;
pub use display::MediaDisplay;
pub use scene::Scene;
pub use subtitles::{SubtitleFile, SubtitleSource};
pub use web::WebSource;

/// What role a media item plays on air.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// Regular content: shows, movies, episodes, clips.
    #[default]
    Program,
    /// Intros, outros, bumpers, idents (заставки).
    Jingle,
    /// Commercials.
    Ad,
    /// Promos / announcements of upcoming programmes.
    Promo,
    /// Short neutral content to fill gaps.
    Filler,
    /// Static image (background, slate).
    Image,
    /// Network stream (http/rtmp/srt/udp …).
    Stream,
}

impl MediaKind {
    pub fn is_interstitial(self) -> bool {
        matches!(self, MediaKind::Jingle | MediaKind::Ad | MediaKind::Promo | MediaKind::Filler)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    #[serde(default)]
    pub codec: String,
    /// Display aspect ratio from the file ("16:9"); empty: square pixels.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dar: String,
}

impl VideoInfo {
    /// Width / height as shown (the display aspect when the file sets one).
    pub fn aspect(&self) -> Option<f64> {
        if let Some((w, h)) = self.dar.split_once(':')
            && let (Ok(w), Ok(h)) = (w.parse::<f64>(), h.parse::<f64>())
            && w > 0.0
            && h > 0.0
        {
            return Some(w / h);
        }
        (self.width > 0 && self.height > 0).then(|| self.width as f64 / self.height as f64)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ProbeInfo {
    #[serde(default)]
    pub video: Option<VideoInfo>,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub audio_codec: String,
    #[serde(default)]
    pub format: String,
    /// Every audio stream of the file, in file order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_streams: Vec<AudioStreamInfo>,
    /// Every subtitle stream of the file, in file order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitle_streams: Vec<SubtitleStreamInfo>,
    /// When probing failed, the error text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The only picture is embedded cover art (a music file).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cover: bool,
    /// Tags of the file that graphics can show: `artist`, `title`,
    /// `album`, `genre`, `date`, lowercased keys.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tags: std::collections::BTreeMap<String, String>,
    /// Sound starts this much after the picture (negative: before), ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub av_offset_ms: Option<i64>,
    /// Sound lasts this much longer than the picture (negative: shorter), ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub av_length_gap_ms: Option<i64>,
}

impl ProbeInfo {
    /// Sound without a picture of its own: radio mode draws one.
    pub fn is_audio_only(&self) -> bool {
        self.has_audio && (self.video.is_none() || self.cover)
    }
}

/// One audio stream of a file. `index` counts audio streams only
/// (`0:a:{index}` in ffmpeg terms).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AudioStreamInfo {
    pub index: u32,
    /// ISO 639 language code from the file (`rus`, `eng`); empty = unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub codec: String,
    /// Marked as the default stream in the file.
    #[serde(default)]
    pub default: bool,
}

/// One subtitle stream of a file. `index` counts subtitle streams only
/// (`0:s:{index}`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SubtitleStreamInfo {
    pub index: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub default: bool,
    #[serde(default)]
    pub forced: bool,
}

impl SubtitleStreamInfo {
    /// Text subtitles (can be burned in through libass and turned into
    /// WebVTT); picture subtitles (`hdmv_pgs_subtitle`, `dvd_subtitle`) can not.
    pub fn is_text(&self) -> bool {
        matches!(self.codec.as_str(), "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text")
    }
}

/// Whether a language code of a file (`rus`) matches a wanted language
/// (`ru`, `rus`, `RU`). Two- and three-letter ISO 639 codes are accepted.
pub fn lang_matches(file: &str, wanted: &str) -> bool {
    let (f, w) = (file.trim().to_ascii_lowercase(), wanted.trim().to_ascii_lowercase());
    if f.is_empty() || w.is_empty() {
        return false;
    }
    if f == w {
        return true;
    }
    let code = |s: &str| LANG_PAIRS.iter().find(|(two, three)| *two == s || three.contains(&s)).map(|(two, _)| *two);
    code(&f).is_some_and(|a| code(&w) == Some(a))
}

/// Stream language tag (ISO 639-2, `rus`) for the first language of a
/// setting (`ru, en` → `rus`); unknown codes as written.
pub fn lang_tag(langs: &str) -> Option<String> {
    let l = langs.split(',').map(|l| l.trim().to_ascii_lowercase()).find(|l| !l.is_empty())?;
    Some(LANG_PAIRS.iter().find(|(two, _)| *two == l).map_or(l, |(_, three)| three[0].to_string()))
}

const LANG_PAIRS: &[(&str, &[&str])] = &[
    ("ru", &["rus"]),
    ("en", &["eng"]),
    ("uk", &["ukr"]),
    ("be", &["bel"]),
    ("kk", &["kaz"]),
    ("de", &["deu", "ger"]),
    ("fr", &["fra", "fre"]),
    ("es", &["spa"]),
    ("it", &["ita"]),
    ("pt", &["por"]),
    ("ja", &["jpn"]),
    ("zh", &["zho", "chi"]),
    ("ko", &["kor"]),
    ("tr", &["tur"]),
    ("pl", &["pol"]),
    ("ar", &["ara"]),
];

/// Link from a promo to the programme it advertises.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PromoTarget {
    /// Schedule block id (any instance of the block).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// Or a media item id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Or a category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaItem {
    pub id: String,
    /// Absolute path, path relative to the project root, or URL.
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: MediaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Full media duration (from probing or declared for images/streams).
    #[serde(default)]
    pub duration: Dur,
    /// Optional in/out points (trim) — explicitly allowed cuts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_point: Option<Dur>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_point: Option<Dur>,
    /// Gain in dB applied to this item.
    #[serde(default)]
    pub volume_db: f32,
    /// Relative weight for random selection.
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promo: Option<PromoTarget>,
    /// Presenter / additional info for graphics templates.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub meta: HashMap<String, String>,
    #[serde(default)]
    pub probe: ProbeInfo,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Library folder (`Фильмы/Комедии`; empty = top level).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// File name the media had before it was copied into the channel's
    /// storage under a generated name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// How the picture is shown (scaling, crop, filters).
    #[serde(default, skip_serializing_if = "MediaDisplay::is_default")]
    pub display: MediaDisplay,
    /// A scene composed on air instead of a file (`path` is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Scene>,
    /// When the item entered the library (local time; unknown for old items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<crate::WallTime>,
    /// Audio stream to air (`0:a:N`); `None` = the channel's preferred
    /// language, else the file's default stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_track: Option<u32>,
    /// Subtitle files found next to the media file (or added by hand).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<SubtitleFile>,
    /// Subtitles to air; `None` = by the channel's subtitle language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<SubtitleSource>,
    /// Backup addresses of a stream, tried in order when it fails or
    /// stalls; the channel returns to the main address once it is back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backup_urls: Vec<String>,
    /// The page the video was downloaded from (site, video id, SponsorBlock).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebSource>,
    /// Timecode events inside the clip: a title at 12:30, an ad break at
    /// 40:00 (the clip continues from there after the break).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<crate::automation::Cue>,
    /// Broadcast rights: the period it may air, the channels (shared library).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights: Option<shared::Rights>,
    /// From the project's shared library (set when a channel loads; the
    /// channel's own `library.json` never holds these).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}

impl MediaItem {
    pub fn new(id: impl Into<String>, path: impl Into<String>, kind: MediaKind, duration: Dur) -> Self {
        let id = id.into();
        MediaItem {
            title: id.clone(),
            id,
            path: path.into(),
            kind,
            category: None,
            tags: vec![],
            duration,
            in_point: None,
            out_point: None,
            volume_db: 0.0,
            weight: 1.0,
            promo: None,
            meta: HashMap::new(),
            probe: ProbeInfo::default(),
            enabled: true,
            folder: String::new(),
            original_name: None,
            display: MediaDisplay::default(),
            scene: None,
            added_at: None,
            audio_track: None,
            subtitles: vec![],
            subtitle: None,
            cues: vec![],
            backup_urls: vec![],
            web: None,
            rights: None,
            shared: false,
        }
    }

    /// May air at `t`: switched on and within its rights period.
    pub fn airable(&self, t: crate::WallTime) -> bool {
        self.enabled && self.rights.as_ref().is_none_or(|r| r.allows_date(t.date()))
    }

    /// A scene item (no file).
    pub fn scene(id: impl Into<String>, kind: MediaKind, duration: Dur, scene: Scene) -> Self {
        let mut m = MediaItem::new(id, "", kind, duration);
        m.scene = Some(scene);
        m
    }

    pub fn is_scene(&self) -> bool {
        self.scene.is_some()
    }

    pub fn with_category(mut self, c: &str) -> Self {
        self.category = Some(c.to_string());
        self
    }

    /// Effective on-air duration taking in/out points into account.
    pub fn play_duration(&self) -> Ms {
        let start = self.in_point.map(|d| d.ms()).unwrap_or(0);
        let end = self.out_point.map(|d| d.ms()).unwrap_or(self.duration.ms());
        (end - start).max(0)
    }

    pub fn is_url(&self) -> bool {
        is_url(&self.path)
    }

    pub fn has_tag(&self, t: &str) -> bool {
        self.tags.iter().any(|x| x.eq_ignore_ascii_case(t))
    }

    /// Audio stream to air: the chosen one (if the file has it), else the
    /// first stream in `preferred_lang`, else the file's default, else 0.
    pub fn audio_index(&self, preferred_lang: Option<&str>) -> u32 {
        let streams = &self.probe.audio_streams;
        if let Some(n) = self.audio_track
            && (streams.is_empty() || streams.iter().any(|s| s.index == n))
        {
            return n;
        }
        if let Some(n) = preferred_lang.and_then(|l| self.audio_in(l)) {
            return n;
        }
        streams.iter().find(|s| s.default).map_or(0, |s| s.index)
    }

    /// The audio stream in `langs`, a comma list tried in order ("ru, en").
    pub fn audio_in(&self, langs: &str) -> Option<u32> {
        let streams = &self.probe.audio_streams;
        langs
            .split(',')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .find_map(|l| streams.iter().find(|s| lang_matches(&s.lang, l)))
            .map(|s| s.index)
    }

    /// The stream for the output's second audio track: one in `langs` that
    /// is not already the main one.
    pub fn second_audio(&self, langs: Option<&str>, main: u32) -> Option<u32> {
        self.audio_in(langs?).filter(|n| *n != main)
    }

    /// Subtitles to air: the chosen ones (if still there), else the first
    /// file or text stream in `lang` (when the channel sets one).
    pub fn subtitle_source(&self, lang: Option<&str>) -> Option<SubtitleSource> {
        let text_streams = || self.probe.subtitle_streams.iter().filter(|s| s.is_text());
        match &self.subtitle {
            Some(SubtitleSource::Off) => return None,
            Some(SubtitleSource::File(p)) if self.subtitles.iter().any(|f| &f.path == p) => return self.subtitle.clone(),
            Some(SubtitleSource::Stream(n)) if text_streams().any(|s| s.index == *n) => return self.subtitle.clone(),
            _ => {}
        }
        let lang = lang.filter(|l| !l.trim().is_empty())?;
        if let Some(f) = self.subtitles.iter().find(|f| lang_matches(&f.lang, lang)) {
            return Some(SubtitleSource::File(f.path.clone()));
        }
        text_streams().find(|s| lang_matches(&s.lang, lang)).map(|s| SubtitleSource::Stream(s.index))
    }
}

#[cfg(test)]
mod audio_tests {
    use super::*;

    fn with_tracks(langs: &[(&str, bool)]) -> MediaItem {
        let mut m = MediaItem::new("a", "a.mkv", MediaKind::Program, Dur::secs(10));
        m.probe.has_audio = true;
        m.probe.audio_streams = langs
            .iter()
            .enumerate()
            .map(|(i, (l, d))| AudioStreamInfo { index: i as u32, lang: l.to_string(), default: *d, ..Default::default() })
            .collect();
        m
    }

    #[test]
    fn language_codes() {
        assert!(lang_matches("rus", "ru"));
        assert!(lang_matches("eng", "EN"));
        assert!(lang_matches("ger", "deu"));
        assert!(!lang_matches("eng", "ru"));
        assert!(!lang_matches("", "ru"));
        assert!(lang_matches("xyz", "XYZ"));
    }

    #[test]
    fn subtitle_choice() {
        let mut m = with_tracks(&[]);
        m.subtitles = vec![SubtitleFile { path: "a.rus.srt".into(), lang: "rus".into() }];
        m.probe.subtitle_streams = vec![
            SubtitleStreamInfo { index: 0, lang: "eng".into(), codec: "hdmv_pgs_subtitle".into(), ..Default::default() },
            SubtitleStreamInfo { index: 1, lang: "eng".into(), codec: "subrip".into(), ..Default::default() },
        ];
        assert_eq!(m.subtitle_source(None), None);
        assert_eq!(m.subtitle_source(Some("ru")), Some(SubtitleSource::File("a.rus.srt".into())));
        // picture subtitles are not used
        assert_eq!(m.subtitle_source(Some("en")), Some(SubtitleSource::Stream(1)));
        m.subtitle = Some(SubtitleSource::Off);
        assert_eq!(m.subtitle_source(Some("ru")), None);
        m.subtitle = Some(SubtitleSource::Stream(0));
        assert_eq!(m.subtitle_source(None), None);
        m.subtitle = Some(SubtitleSource::Stream(1));
        assert_eq!(m.subtitle_source(Some("ru")), Some(SubtitleSource::Stream(1)));
    }

    #[test]
    fn audio_track_choice() {
        let mut m = with_tracks(&[("eng", true), ("rus", false)]);
        assert_eq!(m.audio_index(None), 0);
        assert_eq!(m.audio_index(Some("ru")), 1);
        assert_eq!(m.audio_index(Some("fr")), 0);
        m.audio_track = Some(0);
        assert_eq!(m.audio_index(Some("ru")), 0);
        // a stream the file does not have falls back to the automatic choice
        m.audio_track = Some(5);
        assert_eq!(m.audio_index(Some("ru")), 1);
        let m = with_tracks(&[("eng", false), ("rus", true)]);
        assert_eq!(m.audio_index(None), 1);
        // old items without stream info keep the chosen number
        let mut m = MediaItem::new("b", "b.mp4", MediaKind::Program, Dur::secs(1));
        m.audio_track = Some(2);
        assert_eq!(m.audio_index(None), 2);
    }

    #[test]
    fn language_lists_and_second_track() {
        let m = with_tracks(&[("eng", true), ("rus", false), ("deu", false)]);
        assert_eq!(m.audio_index(Some("fr, de, ru")), 2);
        assert_eq!(m.second_audio(Some("en"), 1), Some(0));
        // the second track never repeats the main one
        assert_eq!(m.second_audio(Some("ru"), 1), None);
        assert_eq!(m.second_audio(Some("fr"), 0), None);
        assert_eq!(m.second_audio(None, 0), None);
    }
}

pub fn is_url(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    ["http://", "https://", "rtmp://", "rtmps://", "rtsp://", "srt://", "udp://", "tcp://", "rtp://"].iter().any(|s| l.starts_with(s))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Library {
    #[serde(default)]
    pub items: Vec<MediaItem>,
    /// Folders that exist even when empty (folders of items exist anyway).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// Icon of a folder (path → Material Symbols name); folders without
    /// one show the plain folder icon.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_icons: BTreeMap<String, String>,
    /// Categories made by the user, with their icons (categories used by
    /// items exist anyway).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl Library {
    pub fn new(items: Vec<MediaItem>) -> Self {
        let mut l = Library { items, ..Default::default() };
        l.reindex();
        l
    }

    pub fn reindex(&mut self) {
        self.index = self.items.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect();
    }

    pub fn get(&self, id: &str) -> Option<&MediaItem> {
        self.index.get(id).map(|i| &self.items[*i]).or_else(|| self.items.iter().find(|m| m.id == id))
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut MediaItem> {
        self.items.iter_mut().find(|m| m.id == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// Insert or replace by id.
    pub fn upsert(&mut self, item: MediaItem) {
        if let Some(existing) = self.get_mut(&item.id) {
            *existing = item;
        } else {
            self.items.push(item);
        }
        self.reindex();
    }

    pub fn remove(&mut self, id: &str) -> Option<MediaItem> {
        let pos = self.items.iter().position(|m| m.id == id)?;
        let it = self.items.remove(pos);
        self.reindex();
        Some(it)
    }

    /// Enabled items matching kind and (optionally) category.
    pub fn by_kind_category<'a>(&'a self, kind: Option<MediaKind>, category: Option<&str>) -> impl Iterator<Item = &'a MediaItem> {
        self.items.iter().filter(move |m| {
            m.enabled
                && kind.is_none_or(|k| m.kind == k)
                && category.is_none_or(|c| m.category.as_deref().is_some_and(|mc| mc.eq_ignore_ascii_case(c)))
        })
    }

    /// Generate a unique id from a file name.
    pub fn unique_id(&self, base: &str) -> String {
        let mut slug: String = base.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        while slug.contains("--") {
            slug = slug.replace("--", "-");
        }
        let slug = slug.trim_matches('-').to_string();
        let slug = if slug.is_empty() { "item".to_string() } else { slug };
        if !self.contains(&slug) {
            return slug;
        }
        (2..).map(|n| format!("{slug}-{n}")).find(|s| !self.contains(s)).unwrap()
    }
}
