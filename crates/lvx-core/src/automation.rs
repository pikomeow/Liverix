//! Automation of a channel (`automation.json`): operator macros for the
//! control panel, "if — then" scenarios, the action schedule and premieres.
//!
//! Everything is built from one list of [`Action`]s, which the engine runs in
//! order (`wait` pauses the chain without blocking the channel).

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use serde::{Deserialize, Serialize};

use crate::media::MediaKind;

fn yes() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// One step of a macro, scenario or scheduled action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// Interrupt and play a media item (a screensaver, a live input).
    PlayNow { media: String },
    /// Play a media item after the current one.
    Queue { media: String },
    /// Ad break; `now` interrupts the current item.
    AdBreak {
        ad_break: String,
        #[serde(default)]
        now: bool,
    },
    Skip,
    /// Standby slate, schedule paused.
    Standby,
    /// Pause the schedule (the current item plays on, then the queue).
    PauseSchedule,
    ResumeSchedule,
    ShowGraphic { element: String },
    HideGraphic { element: String },
    /// Rules decide about the element again.
    AutoGraphic { element: String },
    /// Template variable (`{ticker}`, `{live}`); `None` removes it.
    SetVar {
        key: String,
        #[serde(default)]
        value: Option<String>,
    },
    /// Replace the picture of an image element (a logo change), saved in
    /// the channel's graphics.
    SetImage { element: String, path: String },
    /// Operator-selected schedule; `None` = by activation time.
    SwitchSchedule {
        #[serde(default)]
        schedule: Option<String>,
    },
    RestartEncoder,
    StartAir,
    StopAir,
    /// Message to the channel's Telegram chats (`{variables}` allowed).
    Telegram { text: String },
    /// Pause the chain.
    Wait { secs: f64 },
    RunMacro {
        #[serde(rename = "macro")]
        id: String,
    },
    /// A line in the event log.
    Log { text: String },
    /// A sound over the programme (a jingle, a voice-over): mixed in, the
    /// programme ducked under it when the channel ducks (`audio.duck`).
    PlaySound {
        path: String,
        #[serde(default)]
        volume_db: f32,
    },
}

impl Action {
    /// Short Russian description for lists and the log.
    pub fn label(&self) -> String {
        match self {
            Action::PlayNow { media } => format!("Включить «{media}»"),
            Action::Queue { media } => format!("В очередь «{media}»"),
            Action::AdBreak { ad_break, now: true } => format!("Реклама «{ad_break}» сейчас"),
            Action::AdBreak { ad_break, .. } => format!("Реклама «{ad_break}» после ролика"),
            Action::Skip => "Пропустить ролик".into(),
            Action::Standby => "Заставка ожидания".into(),
            Action::PauseSchedule => "Пауза расписания".into(),
            Action::ResumeSchedule => "Вернуть расписание".into(),
            Action::ShowGraphic { element } => format!("Показать «{element}»"),
            Action::HideGraphic { element } => format!("Скрыть «{element}»"),
            Action::AutoGraphic { element } => format!("«{element}» по правилам"),
            Action::SetVar { key, value: Some(v) } => format!("{{{key}}} = «{v}»"),
            Action::SetVar { key, value: None } => format!("Очистить {{{key}}}"),
            Action::SetImage { element, path } => format!("«{element}»: картинка {path}"),
            Action::SwitchSchedule { schedule: Some(s) } => format!("Расписание «{s}»"),
            Action::SwitchSchedule { schedule: None } => "Расписание по времени".into(),
            Action::RestartEncoder => "Перезапустить кодировщик".into(),
            Action::StartAir => "Начать эфир".into(),
            Action::StopAir => "Остановить эфир".into(),
            Action::Telegram { .. } => "Сообщение в Telegram".into(),
            Action::Wait { secs } => format!("Пауза {secs} с"),
            Action::RunMacro { id } => format!("Макрос «{id}»"),
            Action::Log { text } => format!("В журнал: {text}"),
            Action::PlaySound { path, .. } => format!("Звук «{}»", path.rsplit(['/', '\\']).next().unwrap_or(path)),
        }
    }
}

/// A timecode event inside a clip, at a moment of the file (`in_point`
/// counts: 12:30 is 12:30 of the file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub at: crate::Dur,
    /// Mid-roll: this ad break plays, then the clip continues from `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ad_break: Option<String>,
    /// Other actions at that moment (show a title, a variable…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Cue {
    pub fn label(&self) -> String {
        let mut p: Vec<String> = self.ad_break.iter().map(|b| format!("рекламный разрыв «{b}»")).collect();
        p.extend(self.actions.iter().map(Action::label));
        if p.is_empty() {
            p.push("—".into());
        }
        format!("{} {}", self.at, p.join(", "))
    }
}

/// A MIDI control bound to a macro: a note (pad) or a controller (knob,
/// button sending CC). `channel` 1–16, `None` = any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MidiBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

impl MidiBinding {
    /// Whether a raw MIDI message presses this control (note on with a
    /// velocity, or a controller rising above the middle).
    pub fn matches(&self, msg: &[u8]) -> bool {
        let [status, data1, data2, ..] = *msg else { return false };
        let ch = (status & 0x0f) + 1;
        if self.channel.is_some_and(|c| c != ch) {
            return false;
        }
        match status & 0xf0 {
            0x90 => data2 > 0 && self.note == Some(data1),
            0xb0 => data2 >= 64 && self.cc == Some(data1),
            _ => false,
        }
    }

    pub fn label(&self) -> String {
        let ch = self.channel.map(|c| format!(" · кан. {c}")).unwrap_or_default();
        match (self.note, self.cc) {
            (Some(n), _) => format!("нота {n}{ch}"),
            (None, Some(c)) => format!("CC {c}{ch}"),
            _ => String::new(),
        }
    }
}

/// A button of the control panel: one key runs the whole chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Macro {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Button colour (`#d32f2f`); empty = the theme's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Keyboard shortcut (`Ctrl+Alt+1`), global while Liverix runs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hotkey: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi: Option<MidiBinding>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// Which items a trigger reacts to; empty fields match anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ItemFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<MediaKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Part of the title, case ignored.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
}

impl ItemFilter {
    pub fn matches(&self, media: &str, title: &str, kind: MediaKind, category: Option<&str>) -> bool {
        self.category.as_deref().is_none_or(|c| category == Some(c))
            && self.kind.is_none_or(|k| k == kind)
            && self.media.as_deref().is_none_or(|m| m == media)
            && (self.title.is_empty() || title.to_lowercase().contains(&self.title.to_lowercase()))
    }

    pub fn is_empty(&self) -> bool {
        *self == ItemFilter::default()
    }
}

pub fn kind_label(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Program => "передача",
        MediaKind::Jingle => "заставка",
        MediaKind::Ad => "реклама",
        MediaKind::Promo => "анонс",
        MediaKind::Filler => "заполнитель",
        MediaKind::Image => "картинка",
        MediaKind::Stream => "прямой эфир",
    }
}

/// Signal problems a scenario can react to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Silence,
    Black,
    Freeze,
    /// Audio overload (clipping).
    Clipping,
}

/// What starts a scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    /// An item matching the filter goes on air.
    ItemStarted {
        #[serde(default, flatten)]
        filter: ItemFilter,
    },
    /// A live input (stream, capture) goes on air / leaves the air.
    LiveStarted,
    LiveEnded,
    /// A problem of the broadcast signal; `None` = any.
    SignalProblem {
        #[serde(default)]
        problem: Option<SignalKind>,
    },
    SignalRestored,
    EncoderDown,
    EncoderUp,
    AirStarted,
    AirStopped,
}

impl Trigger {
    pub fn label(&self) -> String {
        match self {
            Trigger::ItemStarted { filter } if filter.is_empty() => "Начался любой ролик".into(),
            Trigger::ItemStarted { filter } => {
                let mut p = Vec::new();
                if let Some(c) = &filter.category {
                    p.push(format!("категория «{c}»"));
                }
                if let Some(k) = filter.kind {
                    p.push(format!("тип {}", kind_label(k)));
                }
                if let Some(m) = &filter.media {
                    p.push(format!("ролик «{m}»"));
                }
                if !filter.title.is_empty() {
                    p.push(format!("название содержит «{}»", filter.title));
                }
                format!("Начался ролик: {}", p.join(", "))
            }
            Trigger::LiveStarted => "Появился прямой эфир".into(),
            Trigger::LiveEnded => "Прямой эфир закончился".into(),
            Trigger::SignalProblem { problem: None } => "Проблема сигнала".into(),
            Trigger::SignalProblem { problem: Some(p) } => match p {
                SignalKind::Silence => "Тишина в эфире".into(),
                SignalKind::Black => "Чёрный кадр".into(),
                SignalKind::Freeze => "Застывший кадр".into(),
                SignalKind::Clipping => "Перегрузка звука".into(),
            },
            Trigger::SignalRestored => "Сигнал восстановлен".into(),
            Trigger::EncoderDown => "Кодировщик остановился".into(),
            Trigger::EncoderUp => "Кодировщик запущен".into(),
            Trigger::AirStarted => "Эфир начат".into(),
            Trigger::AirStopped => "Эфир остановлен".into(),
        }
    }
}

/// "If — then": when the trigger fires, run `actions`; `after` runs once the
/// condition is over (the next item no longer matches, the live input left).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub when: Trigger,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<Action>,
    /// Do not fire again within this many seconds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cooldown_secs: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// An entry of the action schedule: at a time of day, on some weekdays (or
/// one date).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedAction {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub at: NaiveTime,
    /// Empty = every day.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<Weekday>,
    /// Only on this date (then `days` is ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

impl TimedAction {
    pub fn runs_on(&self, d: NaiveDate) -> bool {
        match self.date {
            Some(x) => x == d,
            None => self.days.is_empty() || self.days.contains(&d.weekday()),
        }
    }

    /// Moments in `(from, to]` at which it runs.
    pub fn due(&self, from: NaiveDateTime, to: NaiveDateTime) -> Option<NaiveDateTime> {
        if !self.enabled || to <= from {
            return None;
        }
        let mut d = from.date();
        while d <= to.date() {
            let t = d.and_time(self.at);
            if t > from && t <= to && self.runs_on(d) {
                return Some(t);
            }
            d = d.succ_opt()?;
        }
        None
    }
}

/// A premiere: at `at` the channel switches to `media`, with a countdown
/// shown before it and an announcement in Telegram.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Premiere {
    pub id: String,
    pub title: String,
    pub at: NaiveDateTime,
    pub media: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Graphic element shown before the start (a countdown plate using
    /// `{premiere_countdown}` / `{premiere_title}`); empty = none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub countdown_element: String,
    /// How long before the start the countdown is shown.
    #[serde(default = "default_countdown")]
    pub countdown_min: u32,
    /// Telegram announcement N minutes before; 0 = none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub telegram_min: u32,
    /// Announcement text (`{title}`, `{time}`, `{minutes}`); empty = standard.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub telegram_text: String,
    /// Interrupt the item on air at the start (otherwise wait for its end).
    #[serde(default = "yes")]
    pub interrupt: bool,
    /// Other channels showing the same premiere at the same time, each with
    /// its own graphics (simulcast).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<String>,
    /// Countdown element of each simulcast channel, from that channel's own
    /// graphics (an empty value: none there). A channel not listed uses an
    /// element with the id of `countdown_element` if it has one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub countdown_on: BTreeMap<String, String>,
}

/// A premiere as one channel sees it: its own, or simulcast from another.
#[derive(Debug, Clone, PartialEq)]
pub struct Showing<'a> {
    /// The channel the premiere belongs to; `None`: this channel.
    pub origin: Option<&'a str>,
    pub premiere: &'a Premiere,
}

impl Showing<'_> {
    /// Key unique among the premieres a channel sees.
    pub fn key(&self) -> String {
        match self.origin {
            Some(o) => format!("{o}/{}", self.premiere.id),
            None => self.premiere.id.clone(),
        }
    }

    /// The countdown element on `channel`, whose graphics have the elements
    /// for which `has` is true.
    pub fn countdown_element(&self, channel: &str, has: impl Fn(&str) -> bool) -> Option<String> {
        let p = self.premiere;
        let id = match self.origin {
            None => &p.countdown_element,
            Some(_) => match p.countdown_on.get(channel) {
                Some(e) => e,
                None if has(&p.countdown_element) => &p.countdown_element,
                None => return None,
            },
        };
        (!id.is_empty()).then(|| id.clone())
    }
}

fn default_countdown() -> u32 {
    10
}

impl Premiere {
    pub fn announcement(&self) -> String {
        let text = if self.telegram_text.trim().is_empty() {
            "Через {minutes} мин — премьера: {title} ({time})".to_string()
        } else {
            self.telegram_text.clone()
        };
        text.replace("{title}", &self.title)
            .replace("{time}", &self.at.format("%H:%M").to_string())
            .replace("{minutes}", &self.telegram_min.to_string())
    }
}

/// Countdown text `ММ:СС` (or `Ч:ММ:СС`) until a moment.
pub fn countdown_text(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

/// Protection of the sound: silence and overload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioGuard {
    /// Silence longer than `silence_secs` switches to `fallback` (or the
    /// standby slate when empty).
    pub switch_on_silence: bool,
    pub silence_secs: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fallback: String,
    /// Log peaks above 0 dBFS (clipping).
    pub log_clipping: bool,
}

impl Default for AudioGuard {
    fn default() -> Self {
        AudioGuard { switch_on_silence: false, silence_secs: 10, fallback: String::new(), log_clipping: true }
    }
}

/// `automation.json` of a channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Automation {
    pub macros: Vec<Macro>,
    pub scenarios: Vec<Scenario>,
    pub timers: Vec<TimedAction>,
    pub premieres: Vec<Premiere>,
    pub audio_guard: AudioGuard,
    /// Pause the whole automation (scenarios, schedule) without deleting it.
    #[serde(skip_serializing_if = "is_false")]
    pub paused: bool,
}

impl Automation {
    pub fn macro_(&self, id: &str) -> Option<&Macro> {
        self.macros.iter().find(|m| m.id == id)
    }

    /// Actions of a macro with nested macros expanded.
    pub fn expand_macro(&self, id: &str) -> Vec<Action> {
        self.expand(&[Action::RunMacro { id: id.to_string() }])
    }

    /// Actions with nested `run_macro` expanded (cycles cut).
    pub fn expand(&self, actions: &[Action]) -> Vec<Action> {
        fn go(a: &Automation, list: &[Action], stack: &mut Vec<String>, out: &mut Vec<Action>) {
            for x in list {
                match x {
                    Action::RunMacro { id } if !stack.contains(id) => {
                        if let Some(m) = a.macro_(id) {
                            stack.push(id.clone());
                            go(a, &m.actions, stack, out);
                            stack.pop();
                        }
                    }
                    Action::RunMacro { .. } => {}
                    other => out.push(other.clone()),
                }
            }
        }
        let mut out = Vec::new();
        go(self, actions, &mut Vec::new(), &mut out);
        out
    }

    /// Premieres of the channel and those simulcast to it from `others`.
    pub fn premieres_for<'a>(&'a self, channel: &'a str, others: &'a [(String, Automation)]) -> impl Iterator<Item = Showing<'a>> + 'a {
        self.premieres.iter().map(|p| Showing { origin: None, premiere: p }).chain(Self::incoming(channel, others))
    }

    /// Premieres of `others` simulcast to `channel`.
    pub fn incoming<'a>(channel: &'a str, others: &'a [(String, Automation)]) -> impl Iterator<Item = Showing<'a>> + 'a {
        others.iter().filter(move |(id, _)| id != channel).flat_map(move |(id, a)| {
            a.premieres.iter().filter(move |p| p.channels.iter().any(|c| c == channel)).map(move |p| Showing { origin: Some(id.as_str()), premiere: p })
        })
    }

    /// New unique id with a prefix (`macro-3`).
    pub fn new_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
        (1..).map(|n| format!("{prefix}-{n}")).find(|id| !taken(id)).unwrap_or_default()
    }

    /// Ids of media, elements, ad breaks, schedules and macros referenced.
    pub fn references(&self) -> Vec<(String, &Action)> {
        let mut out = Vec::new();
        for m in &self.macros {
            out.extend(m.actions.iter().map(|a| (format!("макрос «{}»", m.id), a)));
        }
        for s in &self.scenarios {
            out.extend(s.actions.iter().chain(&s.after).map(|a| (format!("сценарий «{}»", s.id), a)));
        }
        for t in &self.timers {
            out.extend(t.actions.iter().map(|a| (format!("действие по времени «{}»", t.id), a)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let a = Automation {
            macros: vec![Macro {
                id: "break".into(),
                name: "Заставка + плашка + пауза".into(),
                hotkey: "Ctrl+Alt+1".into(),
                actions: vec![
                    Action::PlayNow { media: "screensaver".into() },
                    Action::ShowGraphic { element: "plate".into() },
                    Action::PauseSchedule,
                ],
                ..Default::default()
            }],
            scenarios: vec![Scenario {
                id: "live".into(),
                name: String::new(),
                enabled: true,
                when: Trigger::LiveStarted,
                actions: vec![Action::ShowGraphic { element: "live".into() }],
                after: vec![Action::HideGraphic { element: "live".into() }],
                cooldown_secs: 0,
            }],
            ..Default::default()
        };
        let j = serde_json::to_string(&a).unwrap();
        assert!(j.contains(r#"{"do":"play_now","media":"screensaver"}"#), "{j}");
        assert!(j.contains(r#""when":{"on":"live_started"}"#), "{j}");
        let back: Automation = serde_json::from_str(&j).unwrap();
        assert_eq!(back, a);
        let f: Trigger = serde_json::from_str(r#"{"on":"item_started","category":"news"}"#).unwrap();
        assert_eq!(f, Trigger::ItemStarted { filter: ItemFilter { category: Some("news".into()), ..Default::default() } });
    }

    #[test]
    fn nested_macros_expand_without_cycles() {
        let mut a = Automation::default();
        a.macros.push(Macro { id: "a".into(), actions: vec![Action::Skip, Action::RunMacro { id: "b".into() }], ..Default::default() });
        a.macros.push(Macro { id: "b".into(), actions: vec![Action::Standby, Action::RunMacro { id: "a".into() }], ..Default::default() });
        assert_eq!(a.expand_macro("a"), vec![Action::Skip, Action::Standby]);
    }

    #[test]
    fn timed_action_due_on_weekdays() {
        let t = TimedAction {
            id: "fri".into(),
            name: String::new(),
            enabled: true,
            at: NaiveTime::from_hms_opt(18, 0, 0).unwrap(),
            days: vec![Weekday::Fri],
            date: None,
            actions: vec![],
        };
        let fri = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let at = |d: NaiveDate, h, m, s| d.and_hms_opt(h, m, s).unwrap();
        assert!(t.due(at(fri, 17, 59, 59), at(fri, 18, 0, 0)).is_some());
        assert!(t.due(at(fri, 18, 0, 0), at(fri, 18, 0, 1)).is_none());
        let thu = fri.pred_opt().unwrap();
        assert!(t.due(at(thu, 17, 59, 59), at(thu, 18, 0, 0)).is_none());
    }

    #[test]
    fn midi_matching() {
        let b = MidiBinding { note: Some(36), cc: None, channel: Some(10) };
        assert!(b.matches(&[0x99, 36, 100]));
        assert!(!b.matches(&[0x99, 36, 0]));
        assert!(!b.matches(&[0x90, 36, 100]));
        let cc = MidiBinding { note: None, cc: Some(20), channel: None };
        assert!(cc.matches(&[0xb3, 20, 127]));
        assert!(!cc.matches(&[0xb3, 20, 10]));
    }

    #[test]
    fn countdown() {
        assert_eq!(countdown_text(65_000), "01:05");
        assert_eq!(countdown_text(3_600_500), "1:00:01");
        assert_eq!(countdown_text(-5), "00:00");
    }

    #[test]
    fn simulcast_premieres_reach_other_channels_with_their_own_countdown() {
        let at = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap().and_hms_opt(20, 0, 0).unwrap();
        let p = |id: &str, channels: &[&str]| Premiere {
            id: id.into(),
            title: "Концерт".into(),
            at,
            media: "concert".into(),
            enabled: true,
            countdown_element: "count".into(),
            countdown_min: 10,
            telegram_min: 0,
            telegram_text: String::new(),
            interrupt: true,
            channels: channels.iter().map(|c| c.to_string()).collect(),
            countdown_on: BTreeMap::new(),
        };
        let mut main = Automation::default();
        main.premieres.push(p("premiere-1", &["kids", "region"]));
        main.premieres[0].countdown_on.insert("kids".into(), "kids-count".into());
        main.premieres[0].countdown_on.insert("region".into(), String::new());
        let mut kids = Automation::default();
        kids.premieres.push(p("premiere-1", &[]));
        let others = vec![("main".to_string(), main.clone()), ("kids".to_string(), kids.clone())];

        let seen: Vec<_> = kids.premieres_for("kids", &others).collect();
        assert_eq!(seen.len(), 2);
        // the same id on two channels stays two premieres
        assert_eq!(seen.iter().map(|s| s.key()).collect::<Vec<_>>(), vec!["premiere-1", "main/premiere-1"]);
        assert_eq!(seen[0].countdown_element("kids", |_| true).as_deref(), Some("count"));
        assert_eq!(seen[1].countdown_element("kids", |_| true).as_deref(), Some("kids-count"));
        // region: none chosen; a third channel uses the same id when it has it
        let region: Vec<_> = Automation::incoming("region", &others).collect();
        assert_eq!(region[0].countdown_element("region", |_| true), None);
        main.premieres[0].channels.push("news".into());
        let others = vec![("main".to_string(), main)];
        let news: Vec<_> = Automation::incoming("news", &others).collect();
        assert_eq!(news[0].countdown_element("news", |e| e == "count").as_deref(), Some("count"));
        assert_eq!(news[0].countdown_element("news", |_| false), None);
        // the main channel does not see its own premiere twice
        assert_eq!(Automation::incoming("main", &others).count(), 0);
    }
}
