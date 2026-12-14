//! Control panel: macro buttons (click, keyboard shortcut, MIDI, Stream
//! Deck through the API), "if — then" scenarios, the action schedule,
//! premieres and the sound protection — `automation.json` of the channel.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use slint::{Color, ComponentHandle, Model, SharedString};

use lvx_core::automation::{
    Action, Automation, ItemFilter, Macro, MidiBinding, Premiere, Scenario, SignalKind, TimedAction, Trigger, kind_label,
};
use lvx_core::media::MediaKind;

use super::{Ctx, same_rows, vec_model, with};
use crate::keymap::Chord;
use crate::shell::{ActionRow, AppWindow, AutoRow, MacroTile, Panel, SimRow};

const PALETTE: [&str; 8] = ["#d32f2f", "#f57c00", "#fbc02d", "#388e3c", "#0097a7", "#1976d2", "#7b1fa2", "#5d4037"];

const TRIGGERS: [&str; 9] = [
    "Начался ролик",
    "Появился прямой эфир",
    "Прямой эфир закончился",
    "Проблема сигнала",
    "Сигнал восстановлен",
    "Кодировщик остановился",
    "Кодировщик запущен",
    "Эфир начат",
    "Эфир остановлен",
];
const SIGNALS: [&str; 5] = ["Любая", "Тишина", "Чёрный кадр", "Застывший кадр", "Перегрузка звука"];
const KINDS: [MediaKind; 7] =
    [MediaKind::Program, MediaKind::Jingle, MediaKind::Ad, MediaKind::Promo, MediaKind::Filler, MediaKind::Image, MediaKind::Stream];

#[derive(Clone, Copy, PartialEq)]
enum Arg {
    None,
    Media,
    AdBreak,
    Element,
    Schedule,
    Macro,
    Text(&'static str),
    Secs,
}

/// Action kinds of the editor: label, argument, second text field.
const ACTIONS: [(&str, Arg, &str); 22] = [
    ("Включить ролик сейчас", Arg::Media, ""),
    ("Ролик в очередь", Arg::Media, ""),
    ("Рекламный разрыв сейчас", Arg::AdBreak, ""),
    ("Рекламный разрыв после ролика", Arg::AdBreak, ""),
    ("Пропустить ролик", Arg::None, ""),
    ("Заставка ожидания", Arg::None, ""),
    ("Пауза расписания", Arg::None, ""),
    ("Продолжить расписание", Arg::None, ""),
    ("Показать графику", Arg::Element, ""),
    ("Скрыть графику", Arg::Element, ""),
    ("Графика по правилам", Arg::Element, ""),
    ("Задать переменную", Arg::Text("Переменная"), "Значение (пусто — убрать)"),
    ("Сменить картинку", Arg::Element, "Файл картинки"),
    ("Переключить расписание", Arg::Schedule, ""),
    ("Перезапустить кодировщик", Arg::None, ""),
    ("Запустить эфир", Arg::None, ""),
    ("Остановить эфир", Arg::None, ""),
    ("Сообщение в Telegram", Arg::Text("Текст ({title}, {next} …)"), ""),
    ("Подождать", Arg::Secs, ""),
    ("Нажать другую кнопку", Arg::Macro, ""),
    ("Запись в журнал", Arg::Text("Текст"), ""),
    ("Звуковая вставка (поверх эфира)", Arg::Text("Файл звука"), "Громкость, дБ (пусто — как есть)"),
];

/// An action of the editor as typed: the kind, its argument (an id or
/// text) and the second text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Step {
    kind: usize,
    arg: String,
    text2: String,
}

impl Step {
    fn of(a: &Action) -> Step {
        let s = |kind: usize, arg: &str| Step { kind, arg: arg.to_string(), text2: String::new() };
        match a {
            Action::PlayNow { media } => s(0, media),
            Action::Queue { media } => s(1, media),
            Action::AdBreak { ad_break, now: true } => s(2, ad_break),
            Action::AdBreak { ad_break, now: false } => s(3, ad_break),
            Action::Skip => s(4, ""),
            Action::Standby => s(5, ""),
            Action::PauseSchedule => s(6, ""),
            Action::ResumeSchedule => s(7, ""),
            Action::ShowGraphic { element } => s(8, element),
            Action::HideGraphic { element } => s(9, element),
            Action::AutoGraphic { element } => s(10, element),
            Action::SetVar { key, value } => Step { kind: 11, arg: key.clone(), text2: value.clone().unwrap_or_default() },
            Action::SetImage { element, path } => Step { kind: 12, arg: element.clone(), text2: path.clone() },
            Action::SwitchSchedule { schedule } => s(13, schedule.as_deref().unwrap_or("")),
            Action::RestartEncoder => s(14, ""),
            Action::StartAir => s(15, ""),
            Action::StopAir => s(16, ""),
            Action::Telegram { text } => s(17, text),
            Action::Wait { secs } => s(18, &fmt_secs(*secs)),
            Action::RunMacro { id } => s(19, id),
            Action::Log { text } => s(20, text),
            Action::PlaySound { path, volume_db } => Step {
                kind: 21,
                arg: path.clone(),
                text2: if *volume_db == 0.0 { String::new() } else { fmt_secs(*volume_db as f64) },
            },
        }
    }

    fn action(&self) -> Result<Action, String> {
        let a = self.arg.trim().to_string();
        let need = |what: &str| if a.is_empty() { Err(format!("Выберите {what}")) } else { Ok(a.clone()) };
        Ok(match self.kind {
            0 => Action::PlayNow { media: need("ролик")? },
            1 => Action::Queue { media: need("ролик")? },
            2 => Action::AdBreak { ad_break: need("рекламный разрыв")?, now: true },
            3 => Action::AdBreak { ad_break: need("рекламный разрыв")?, now: false },
            4 => Action::Skip,
            5 => Action::Standby,
            6 => Action::PauseSchedule,
            7 => Action::ResumeSchedule,
            8 => Action::ShowGraphic { element: need("элемент графики")? },
            9 => Action::HideGraphic { element: need("элемент графики")? },
            10 => Action::AutoGraphic { element: need("элемент графики")? },
            11 => Action::SetVar {
                key: need("переменную")?,
                value: (!self.text2.is_empty()).then(|| self.text2.clone()),
            },
            12 => {
                let path = self.text2.trim();
                if path.is_empty() {
                    return Err("Укажите файл картинки".into());
                }
                Action::SetImage { element: need("элемент-картинку")?, path: path.to_string() }
            }
            13 => Action::SwitchSchedule { schedule: (!a.is_empty()).then_some(a) },
            14 => Action::RestartEncoder,
            15 => Action::StartAir,
            16 => Action::StopAir,
            17 => Action::Telegram { text: need("текст")? },
            18 => {
                let secs = parse_secs(&a).ok_or("Секунды: число, например 5 или 2,5")?;
                Action::Wait { secs }
            }
            19 => Action::RunMacro { id: need("кнопку")? },
            21 => {
                let v = self.text2.trim();
                let volume_db = if v.is_empty() { 0.0 } else { parse_db(v).ok_or("Громкость: число дБ, например -6")? };
                Action::PlaySound { path: need("файл звука")?, volume_db }
            }
            _ => Action::Log { text: need("текст")? },
        })
    }
}

fn parse_db(s: &str) -> Option<f32> {
    s.replace(',', ".").replace('−', "-").trim().parse::<f32>().ok().filter(|v| v.is_finite() && (-60.0..=12.0).contains(v))
}

fn fmt_secs(s: f64) -> String {
    if s.fract() == 0.0 { format!("{}", s as i64) } else { format!("{s}").replace('.', ",") }
}

fn parse_secs(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0 && *v <= 86_400.0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Macro,
    Scenario,
    Timer,
    Premiere,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "macro" => Kind::Macro,
            "scenario" => Kind::Scenario,
            "timer" => Kind::Timer,
            "premiere" => Kind::Premiere,
            _ => return None,
        })
    }
}

/// The item being edited, as typed.
struct Draft {
    kind: Kind,
    index: Option<usize>,
    id: String,
    name: String,
    color: usize,
    hotkey: String,
    midi: Option<MidiBinding>,
    trigger: usize,
    signal: usize,
    filter_title: String,
    filter_category: String,
    filter_kind: i32,
    cooldown: String,
    at: String,
    days: [bool; 7],
    date: String,
    enabled: bool,
    premiere_date: String,
    media: String,
    countdown_element: String,
    countdown_min: String,
    telegram_min: String,
    telegram_text: String,
    interrupt: bool,
    /// Simulcast channels and their own countdown elements.
    channels: Vec<String>,
    countdown_on: BTreeMap<String, String>,
    actions: Vec<Step>,
    after: Vec<Step>,
}

impl Draft {
    fn blank(kind: Kind) -> Draft {
        Draft {
            kind,
            index: None,
            id: String::new(),
            name: String::new(),
            color: 5,
            hotkey: String::new(),
            midi: None,
            trigger: 1,
            signal: 0,
            filter_title: String::new(),
            filter_category: String::new(),
            filter_kind: -1,
            cooldown: String::new(),
            at: String::new(),
            days: [false; 7],
            date: String::new(),
            enabled: true,
            premiere_date: String::new(),
            media: String::new(),
            countdown_element: String::new(),
            countdown_min: "10".into(),
            telegram_min: String::new(),
            telegram_text: String::new(),
            interrupt: true,
            channels: Vec::new(),
            countdown_on: BTreeMap::new(),
            actions: vec![],
            after: vec![],
        }
    }

    fn of_macro(i: usize, m: &Macro) -> Draft {
        Draft {
            index: Some(i),
            id: m.id.clone(),
            name: m.name.clone(),
            color: PALETTE.iter().position(|p| p.eq_ignore_ascii_case(&m.color)).unwrap_or(5),
            hotkey: m.hotkey.clone(),
            midi: m.midi.clone(),
            actions: m.actions.iter().map(Step::of).collect(),
            ..Draft::blank(Kind::Macro)
        }
    }

    fn of_scenario(i: usize, s: &Scenario) -> Draft {
        let mut d = Draft {
            index: Some(i),
            id: s.id.clone(),
            name: s.name.clone(),
            enabled: s.enabled,
            cooldown: if s.cooldown_secs > 0 { s.cooldown_secs.to_string() } else { String::new() },
            actions: s.actions.iter().map(Step::of).collect(),
            after: s.after.iter().map(Step::of).collect(),
            ..Draft::blank(Kind::Scenario)
        };
        d.trigger = match &s.when {
            Trigger::ItemStarted { filter } => {
                d.filter_title = filter.title.clone();
                d.filter_category = filter.category.clone().unwrap_or_default();
                d.filter_kind = filter.kind.and_then(|k| KINDS.iter().position(|x| *x == k)).map_or(-1, |p| p as i32);
                0
            }
            Trigger::LiveStarted => 1,
            Trigger::LiveEnded => 2,
            Trigger::SignalProblem { problem } => {
                d.signal = match problem {
                    None => 0,
                    Some(SignalKind::Silence) => 1,
                    Some(SignalKind::Black) => 2,
                    Some(SignalKind::Freeze) => 3,
                    Some(SignalKind::Clipping) => 4,
                };
                3
            }
            Trigger::SignalRestored => 4,
            Trigger::EncoderDown => 5,
            Trigger::EncoderUp => 6,
            Trigger::AirStarted => 7,
            Trigger::AirStopped => 8,
        };
        d
    }

    fn of_timer(i: usize, t: &TimedAction) -> Draft {
        let mut days = [false; 7];
        for d in &t.days {
            days[d.num_days_from_monday() as usize] = true;
        }
        Draft {
            index: Some(i),
            id: t.id.clone(),
            name: t.name.clone(),
            enabled: t.enabled,
            at: t.at.format("%H:%M").to_string(),
            days,
            date: t.date.map(|d| d.format("%d.%m.%Y").to_string()).unwrap_or_default(),
            actions: t.actions.iter().map(Step::of).collect(),
            ..Draft::blank(Kind::Timer)
        }
    }

    fn of_premiere(i: usize, p: &Premiere) -> Draft {
        Draft {
            index: Some(i),
            id: p.id.clone(),
            name: p.title.clone(),
            enabled: p.enabled,
            at: p.at.format("%H:%M").to_string(),
            premiere_date: p.at.format("%d.%m.%Y").to_string(),
            media: p.media.clone(),
            countdown_element: p.countdown_element.clone(),
            countdown_min: p.countdown_min.to_string(),
            telegram_min: if p.telegram_min > 0 { p.telegram_min.to_string() } else { String::new() },
            telegram_text: p.telegram_text.clone(),
            interrupt: p.interrupt,
            channels: p.channels.clone(),
            countdown_on: p.countdown_on.clone(),
            ..Draft::blank(Kind::Premiere)
        }
    }

    fn trigger(&self) -> Trigger {
        match self.trigger {
            0 => Trigger::ItemStarted {
                filter: ItemFilter {
                    title: self.filter_title.trim().to_string(),
                    category: Some(self.filter_category.trim().to_string()).filter(|c| !c.is_empty()),
                    kind: (self.filter_kind >= 0).then(|| KINDS[self.filter_kind as usize]),
                    media: None,
                },
            },
            1 => Trigger::LiveStarted,
            2 => Trigger::LiveEnded,
            3 => Trigger::SignalProblem {
                problem: match self.signal {
                    1 => Some(SignalKind::Silence),
                    2 => Some(SignalKind::Black),
                    3 => Some(SignalKind::Freeze),
                    4 => Some(SignalKind::Clipping),
                    _ => None,
                },
            },
            4 => Trigger::SignalRestored,
            5 => Trigger::EncoderDown,
            6 => Trigger::EncoderUp,
            7 => Trigger::AirStarted,
            _ => Trigger::AirStopped,
        }
    }

    fn chain(steps: &[Step]) -> Result<Vec<Action>, String> {
        steps.iter().enumerate().map(|(i, s)| s.action().map_err(|e| format!("Действие {}: {e}", i + 1))).collect()
    }

    /// The edited item put back into `auto`.
    fn apply(&self, auto: &mut Automation) -> Result<(), String> {
        let actions = Draft::chain(&self.actions)?;
        let taken = |auto: &Automation, prefix: &str| {
            let ids: Vec<String> = match self.kind {
                Kind::Macro => auto.macros.iter().map(|m| m.id.clone()).collect(),
                Kind::Scenario => auto.scenarios.iter().map(|m| m.id.clone()).collect(),
                Kind::Timer => auto.timers.iter().map(|m| m.id.clone()).collect(),
                Kind::Premiere => auto.premieres.iter().map(|m| m.id.clone()).collect(),
            };
            Automation::new_id(prefix, |id| ids.iter().any(|x| x == id))
        };
        let put = |list_len: usize| self.index.filter(|i| *i < list_len);
        match self.kind {
            Kind::Macro => {
                if self.name.trim().is_empty() {
                    return Err("Назовите кнопку".into());
                }
                let m = Macro {
                    id: if self.id.is_empty() { taken(auto, "button") } else { self.id.clone() },
                    name: self.name.trim().to_string(),
                    color: PALETTE[self.color.min(PALETTE.len() - 1)].to_string(),
                    hotkey: self.hotkey.clone(),
                    midi: self.midi.clone(),
                    actions,
                };
                match put(auto.macros.len()) {
                    Some(i) => auto.macros[i] = m,
                    None => auto.macros.push(m),
                }
            }
            Kind::Scenario => {
                let cooldown = if self.cooldown.trim().is_empty() {
                    0
                } else {
                    self.cooldown.trim().parse::<u32>().map_err(|_| "«Не чаще»: целое число секунд")?
                };
                let s = Scenario {
                    id: if self.id.is_empty() { taken(auto, "scenario") } else { self.id.clone() },
                    name: self.name.trim().to_string(),
                    enabled: self.enabled,
                    when: self.trigger(),
                    actions,
                    after: Draft::chain(&self.after).map_err(|e| format!("«Когда закончится»: {e}"))?,
                    cooldown_secs: cooldown,
                };
                match put(auto.scenarios.len()) {
                    Some(i) => auto.scenarios[i] = s,
                    None => auto.scenarios.push(s),
                }
            }
            Kind::Timer => {
                let at = parse_time(&self.at).ok_or("Время: ЧЧ:ММ")?;
                let date = if self.date.trim().is_empty() { None } else { Some(parse_date(&self.date).ok_or("Дата: ДД.ММ.ГГГГ")?) };
                let t = TimedAction {
                    id: if self.id.is_empty() { taken(auto, "timer") } else { self.id.clone() },
                    name: self.name.trim().to_string(),
                    enabled: self.enabled,
                    at,
                    days: (0..7).filter(|i| self.days[*i]).map(weekday).collect(),
                    date,
                    actions,
                };
                match put(auto.timers.len()) {
                    Some(i) => auto.timers[i] = t,
                    None => auto.timers.push(t),
                }
            }
            Kind::Premiere => {
                if self.name.trim().is_empty() {
                    return Err("Назовите премьеру".into());
                }
                let date = parse_date(&self.premiere_date).ok_or("Дата: ДД.ММ.ГГГГ")?;
                let at = parse_time(&self.at).ok_or("Время: ЧЧ:ММ")?;
                if self.media.is_empty() {
                    return Err("Выберите ролик премьеры".into());
                }
                let num = |s: &str, what: &str| -> Result<u32, String> {
                    if s.trim().is_empty() { Ok(0) } else { s.trim().parse::<u32>().map_err(|_| format!("{what}: целое число минут")) }
                };
                let p = Premiere {
                    id: if self.id.is_empty() { taken(auto, "premiere") } else { self.id.clone() },
                    title: self.name.trim().to_string(),
                    at: date.and_time(at),
                    media: self.media.clone(),
                    enabled: self.enabled,
                    countdown_element: self.countdown_element.clone(),
                    countdown_min: num(&self.countdown_min, "Отсчёт")?.max(1),
                    telegram_min: num(&self.telegram_min, "Telegram")?,
                    telegram_text: self.telegram_text.trim().to_string(),
                    interrupt: self.interrupt,
                    channels: self.channels.clone(),
                    countdown_on: self.countdown_on.iter().filter(|(k, _)| self.channels.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect(),
                };
                match put(auto.premieres.len()) {
                    Some(i) => auto.premieres[i] = p,
                    None => auto.premieres.push(p),
                }
            }
        }
        Ok(())
    }
}

fn weekday(i: usize) -> Weekday {
    [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun][i]
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim();
    NaiveTime::parse_from_str(s, "%H:%M").or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S")).ok()
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    NaiveDate::parse_from_str(s, "%d.%m.%Y").or_else(|_| NaiveDate::parse_from_str(s, "%Y-%m-%d")).ok()
}

fn color(hex: &str) -> Color {
    let h = hex.trim_start_matches('#');
    match u32::from_str_radix(h, 16) {
        Ok(v) if h.len() == 6 => Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => Color::from_rgb_u8(0x19, 0x76, 0xd2),
    }
}

thread_local! {
    static DRAFT: RefCell<Option<Draft>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------ simulcast

/// `GET /channels/{id}/simulcast`: the other channels, premieres they send
/// here, where this channel's premieres go.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct Simulcast {
    channels: Vec<Other>,
    incoming: Vec<Incoming>,
    outgoing: Vec<Outgoing>,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
struct Other {
    id: String,
    name: String,
    #[serde(deserialize_with = "elements")]
    elements: Vec<(String, String)>,
}

fn elements<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
    #[derive(serde::Deserialize)]
    struct E {
        id: String,
        #[serde(default)]
        name: String,
    }
    let v: Vec<E> = serde::Deserialize::deserialize(d)?;
    Ok(v.into_iter().map(|e| (e.id.clone(), named(&e.id, &e.name))).collect())
}

#[derive(Debug, Clone, serde::Deserialize)]
struct Incoming {
    origin: String,
    #[serde(default)]
    origin_name: String,
    title: String,
    at: NaiveDateTime,
    media: String,
    enabled: bool,
    interrupt: bool,
    media_found: bool,
    countdown_element: Option<String>,
    countdown_min: u32,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct Outgoing {
    id: String,
    targets: Vec<Target>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct Target {
    channel: String,
    found: bool,
    media_found: bool,
}

thread_local! {
    static SIM: RefCell<Simulcast> = RefCell::new(Simulcast::default());
}

/// Ask the server about simulcast premieres (an older server has none).
pub fn load_simulcast(c: &Ctx) {
    let ch = c.model.ch().to_string();
    if ch.is_empty() {
        return;
    }
    c.worker.spawn(move |api| {
        let v: Simulcast = api.get(&format!("/channels/{ch}/simulcast")).unwrap_or_default();
        Ok(crate::net::Msg::Apply(Box::new(move |c: &mut Ctx| {
            SIM.with(|s| *s.borrow_mut() = v);
            refresh(c);
            if DRAFT.with(|d| d.borrow().is_some()) {
                show_editor(c);
            }
        })))
    });
}

fn channel_name(id: &str) -> String {
    SIM.with(|s| s.borrow().channels.iter().find(|o| o.id == id && !o.name.is_empty()).map(|o| o.name.clone())).unwrap_or_else(|| id.to_string())
}

/// The channels a premiere may go to: the other channels of the project,
/// then those it names that the project no longer has.
fn sim_channels(chosen: &[String]) -> Vec<Other> {
    let mut v = SIM.with(|s| s.borrow().channels.clone());
    for c in chosen {
        if !v.iter().any(|o| o.id == *c) {
            v.push(Other { id: c.clone(), name: format!("{c} — нет такого канала"), elements: Vec::new() });
        }
    }
    v
}

fn sim_rows(d: &Draft) -> Vec<SimRow> {
    sim_channels(&d.channels)
        .into_iter()
        .map(|o| {
            let on = d.channels.contains(&o.id);
            let element = match d.countdown_on.get(&o.id) {
                Some(e) => e.clone(),
                None => d.countdown_element.clone(),
            };
            let options = std::iter::once("Не показывать".to_string()).chain(o.elements.iter().map(|(_, l)| l.clone()));
            SimRow {
                id: o.id.as_str().into(),
                name: if o.name.is_empty() { o.id.as_str().into() } else { o.name.as_str().into() },
                on,
                options: vec_model(options.map(SharedString::from).collect()),
                element: o.elements.iter().position(|(id, _)| *id == element).map_or(0, |p| p as i32 + 1),
            }
        })
        .collect()
}

/// Targets of an own premiere that will not show it.
fn target_problems(id: &str) -> Vec<String> {
    SIM.with(|s| {
        let s = s.borrow();
        let Some(o) = s.outgoing.iter().find(|o| o.id == id) else { return Vec::new() };
        o.targets
            .iter()
            .filter_map(|t| {
                if !t.found {
                    Some(format!("канала «{}» нет", t.channel))
                } else if !t.media_found {
                    Some(format!("на канале «{}» нет ролика", channel_name(&t.channel)))
                } else {
                    None
                }
            })
            .collect()
    })
}

fn draft<R>(f: impl FnOnce(&mut Draft) -> R) -> Option<R> {
    DRAFT.with(|d| d.borrow_mut().as_mut().map(f))
}

// ------------------------------------------------------------- choices

/// (id, label) lists the selects of the editor offer.
struct Choices {
    media: Vec<(String, String)>,
    ad_breaks: Vec<(String, String)>,
    elements: Vec<(String, String)>,
    schedules: Vec<(String, String)>,
    macros: Vec<(String, String)>,
}

fn named(id: &str, name: &str) -> String {
    if name.is_empty() || name == id { id.to_string() } else { format!("{name} ({id})") }
}

impl Choices {
    fn of(c: &Ctx) -> Choices {
        let m = &c.model;
        Choices {
            media: m.library.iter().map(|x| (x.id.clone(), named(&x.id, &x.title))).collect(),
            ad_breaks: m.rules.ad_breaks.iter().map(|b| (b.id.clone(), named(&b.id, &b.name))).collect(),
            elements: m.graphics.elements.iter().map(|e| (e.id.clone(), named(&e.id, &e.name))).collect(),
            schedules: std::iter::once((String::new(), "Авто (по недельному плану)".to_string()))
                .chain(m.schedules.schedules.iter().map(|s| (s.id.clone(), named(&s.id, &s.name))))
                .collect(),
            macros: m.automation.macros.iter().map(|x| (x.id.clone(), named(&x.id, &x.name))).collect(),
        }
    }

    fn list(&self, a: Arg) -> &[(String, String)] {
        match a {
            Arg::Media => &self.media,
            Arg::AdBreak => &self.ad_breaks,
            Arg::Element => &self.elements,
            Arg::Schedule => &self.schedules,
            Arg::Macro => &self.macros,
            _ => &[],
        }
    }

    fn label(&self, a: &Action) -> String {
        let find = |list: &[(String, String)], id: &str| list.iter().find(|(i, _)| i == id).map(|(_, l)| l.clone());
        let base = a.label();
        match a {
            Action::PlayNow { media } | Action::Queue { media } => {
                find(&self.media, media).map(|l| base.replace(&format!("«{media}»"), &format!("«{l}»"))).unwrap_or(base)
            }
            _ => base,
        }
    }
}

fn labels(list: &[(String, String)]) -> slint::ModelRc<SharedString> {
    vec_model(list.iter().map(|(_, l)| SharedString::from(l.as_str())).collect())
}

fn row(ch: &Choices, s: &Step) -> ActionRow {
    let (label, arg, text2) = ACTIONS[s.kind.min(ACTIONS.len() - 1)];
    let _ = label;
    let list = ch.list(arg);
    let arg_index = list.iter().position(|(id, _)| *id == s.arg).map_or(-1, |p| p as i32);
    let mut error = match s.action() {
        Ok(_) => String::new(),
        Err(e) if s.arg.is_empty() && matches!(arg, Arg::Media | Arg::AdBreak | Arg::Element | Arg::Macro) => {
            let _ = e;
            String::new()
        }
        Err(e) => e,
    };
    if error.is_empty() && arg_index < 0 && !s.arg.is_empty() && !list.is_empty() {
        error = format!("«{}» не найден", s.arg);
    }
    ActionRow {
        kind: s.kind as i32,
        arg_kind: match arg {
            Arg::None => "",
            Arg::Text(_) => "text",
            Arg::Secs => "secs",
            _ => "select",
        }
        .into(),
        arg_label: match arg {
            Arg::Media => "Ролик",
            Arg::AdBreak => "Рекламный разрыв",
            Arg::Element => "Элемент графики",
            Arg::Schedule => "Расписание",
            Arg::Macro => "Кнопка",
            Arg::Text(l) => l,
            Arg::Secs => "Секунд",
            Arg::None => "",
        }
        .into(),
        options: labels(list),
        arg_index,
        text: s.arg.as_str().into(),
        text2_label: text2.into(),
        text2: s.text2.as_str().into(),
        error: error.into(),
    }
}

// ---------------------------------------------------------------- wiring

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Panel>();
    g.on_run_macro(|i| {
        with(move |c| {
            if let Some(id) = c.model.automation.macros.get(i as usize).map(|m| m.id.clone()) {
                run_macro(c, &id);
            }
        })
    });
    g.on_add(|k| with(move |c| open(c, Kind::parse(&k), None)));
    g.on_edit(|k, i| with(move |c| open(c, Kind::parse(&k), Some(i as usize))));
    g.on_remove(|k, i| with(move |c| remove(c, &k, i as usize)));
    g.on_toggle(|k, i, on| {
        with(move |c| {
            let mut a = c.model.automation.clone();
            let i = i as usize;
            let hit = match k.as_str() {
                "scenario" => a.scenarios.get_mut(i).map(|s| s.enabled = on),
                "timer" => a.timers.get_mut(i).map(|s| s.enabled = on),
                "premiere" => a.premieres.get_mut(i).map(|s| s.enabled = on),
                _ => None,
            };
            if hit.is_some() {
                save(c, a);
            }
        })
    });
    g.on_paused_changed(|p| {
        with(move |c| {
            let mut a = c.model.automation.clone();
            a.paused = p;
            save(c, a);
        })
    });
    g.on_guard_edited(|f, v| with(move |c| guard_edited(c, &f, &v)));
    g.on_copy_url(|_| {});
    g.on_field_edited(|f, v| with(move |c| field_edited(c, &f, &v)));
    g.on_key_captured(|text, ctrl, shift, alt| {
        with(move |c| {
            let Some(chord) = Chord::from_event(&text, ctrl, shift, alt) else { return };
            if let Err(e) = chord.check() {
                c.toast(e, true);
                return;
            }
            let key = chord.to_string();
            let taken = super::hotkeys::taken_by(c, &chord, draft(|d| d.id.clone()).unwrap_or_default().as_str());
            if let Some(other) = taken {
                c.toast(format!("{key} уже занято: «{other}»"), true);
                return;
            }
            draft(|d| d.hotkey = key);
            show_editor(c);
        })
    });
    g.on_learn_midi(|| with(learn_midi));
    g.on_action_edited(|list, i, f, v| with(move |c| action_edited(c, list, i as usize, &f, &v)));
    g.on_action_add(|list| {
        with(move |c| {
            draft(|d| {
                let l = if list == 0 { &mut d.actions } else { &mut d.after };
                l.push(Step { kind: if l.is_empty() { 8 } else { 18 }, ..Default::default() });
            });
            show_editor(c);
        })
    });
    g.on_action_remove(|list, i| {
        with(move |c| {
            draft(|d| {
                let l = if list == 0 { &mut d.actions } else { &mut d.after };
                if (i as usize) < l.len() {
                    l.remove(i as usize);
                }
            });
            show_editor(c);
        })
    });
    g.on_action_move(|list, i, delta| {
        with(move |c| {
            draft(|d| {
                let l = if list == 0 { &mut d.actions } else { &mut d.after };
                let (a, b) = (i as usize, (i + delta) as usize);
                if a < l.len() && b < l.len() {
                    l.swap(a, b);
                }
            });
            show_editor(c);
        })
    });
    g.on_editor_save(|| with(editor_save));
    g.on_editor_test(|| with(editor_test));
}

fn save(c: &mut Ctx, a: Automation) {
    c.model.automation = a.clone();
    refresh(c);
    load_simulcast(c);
    hotkeys_changed(c);
    c.save_doc("/automation", a, "Пульт");
}

/// The automation document arrived (or changed).
pub fn loaded(c: &mut Ctx, a: Automation) {
    // premieres of other channels change without this channel's document
    load_simulcast(c);
    if c.model.automation == a {
        return;
    }
    c.model.automation = a;
    hotkeys_changed(c);
    midi::ensure(c);
    refresh(c);
}

fn hotkeys_changed(c: &mut Ctx) {
    let keys = c
        .model
        .automation
        .macros
        .iter()
        .filter_map(|m| Chord::parse(&m.hotkey).map(|k| (k, m.id.clone(), if m.name.is_empty() { m.id.clone() } else { m.name.clone() })))
        .collect();
    super::hotkeys::set_macro_keys(c, keys);
}

pub fn run_macro(c: &mut Ctx, id: &str) {
    let ch = c.model.ch();
    if ch.is_empty() {
        return;
    }
    flash(c, id);
    let id = id.to_string();
    c.worker.spawn(move |api| {
        let r = api.post(&format!("/channels/{ch}/macros/{id}/run"), &serde_json::json!({}));
        Ok(crate::net::Msg::Apply(Box::new(move |c: &mut Ctx| match r {
            Ok(_) => {
                let name = c.model.automation.macro_(&id).map(|m| m.name.clone()).filter(|n| !n.is_empty()).unwrap_or(id);
                c.toast(format!("«{name}» выполняется"), false);
            }
            Err(e) => c.toast(crate::ru::server(&e), true),
        })))
    });
}

/// Highlight the button that was pressed (also from a key or MIDI).
fn flash(c: &Ctx, id: &str) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Panel>();
    let tiles = g.get_macros();
    let Some(i) = (0..tiles.row_count()).find(|i| tiles.row_data(*i).is_some_and(|t| t.id == id)) else { return };
    if let Some(mut t) = tiles.row_data(i) {
        t.fired = true;
        tiles.set_row_data(i, t);
    }
    let weak = c.ui.clone();
    slint::Timer::single_shot(Duration::from_millis(700), move || {
        if let Some(ui) = weak.upgrade() {
            let tiles = ui.global::<Panel>().get_macros();
            if let Some(mut t) = tiles.row_data(i) {
                t.fired = false;
                tiles.set_row_data(i, t);
            }
        }
    });
}

fn remove(c: &mut Ctx, kind: &str, i: usize) {
    let a = c.model.automation.clone();
    let name = match kind {
        "macro" => a.macros.get(i).map(|m| m.name.clone()),
        "scenario" => a.scenarios.get(i).map(|m| if m.name.is_empty() { m.when.label() } else { m.name.clone() }),
        "timer" => a.timers.get(i).map(|m| if m.name.is_empty() { m.at.format("%H:%M").to_string() } else { m.name.clone() }),
        "premiere" => a.premieres.get(i).map(|m| m.title.clone()),
        _ => None,
    };
    let Some(name) = name else { return };
    let kind = kind.to_string();
    c.ask("Удалить?", &format!("«{name}» будет удалено."), "Удалить", move |c| {
        let mut a = c.model.automation.clone();
        match kind.as_str() {
            "macro" if i < a.macros.len() => drop(a.macros.remove(i)),
            "scenario" if i < a.scenarios.len() => drop(a.scenarios.remove(i)),
            "timer" if i < a.timers.len() => drop(a.timers.remove(i)),
            "premiere" if i < a.premieres.len() => drop(a.premieres.remove(i)),
            _ => return,
        }
        if let Some(ui) = c.window() {
            ui.global::<Panel>().set_editor_open(false);
        }
        save(c, a);
    });
}

fn guard_edited(c: &mut Ctx, f: &str, v: &str) {
    let mut a = c.model.automation.clone();
    let g = &mut a.audio_guard;
    match f {
        "switch" => g.switch_on_silence = !v.is_empty(),
        "clipping" => g.log_clipping = !v.is_empty(),
        "secs" => match v.trim().parse::<u32>() {
            Ok(s) if (1..=3600).contains(&s) => g.silence_secs = s,
            _ => return,
        },
        "fallback" => {
            let ch = Choices::of(c);
            g.fallback = v.parse::<usize>().ok().and_then(|i| ch.media.get(i)).map(|(id, _)| id.clone()).unwrap_or_default();
        }
        _ => return,
    }
    save(c, a);
}

// ---------------------------------------------------------------- editor

fn open(c: &mut Ctx, kind: Option<Kind>, index: Option<usize>) {
    let Some(kind) = kind else { return };
    let a = &c.model.automation;
    let d = match (kind, index) {
        (Kind::Macro, Some(i)) => a.macros.get(i).map(|m| Draft::of_macro(i, m)),
        (Kind::Scenario, Some(i)) => a.scenarios.get(i).map(|m| Draft::of_scenario(i, m)),
        (Kind::Timer, Some(i)) => a.timers.get(i).map(|m| Draft::of_timer(i, m)),
        (Kind::Premiere, Some(i)) => a.premieres.get(i).map(|m| Draft::of_premiere(i, m)),
        (k, None) => {
            let mut d = Draft::blank(k);
            match k {
                Kind::Macro => d.color = a.macros.len() % PALETTE.len(),
                Kind::Timer => d.at = "06:00".into(),
                Kind::Premiere => {
                    let t = Local::now().naive_local() + chrono::Duration::hours(1);
                    d.premiere_date = t.format("%d.%m.%Y").to_string();
                    d.at = t.format("%H:00").to_string();
                }
                Kind::Scenario => {}
            }
            Some(d)
        }
    };
    let Some(d) = d else { return };
    DRAFT.with(|x| *x.borrow_mut() = Some(d));
    midi::LEARN.with(|l| l.set(false));
    show_editor(c);
    if let Some(ui) = c.window() {
        ui.global::<Panel>().set_editor_open(true);
    }
}

fn field_edited(c: &mut Ctx, f: &str, v: &str) {
    let ch = Choices::of(c);
    let pick = |list: &[(String, String)]| v.parse::<usize>().ok().and_then(|i| list.get(i)).map(|(id, _)| id.clone()).unwrap_or_default();
    let redraw = draft(|d| {
        match f {
            "name" => d.name = v.to_string(),
            "color" => d.color = v.parse().unwrap_or(d.color),
            "hotkey" => d.hotkey = v.to_string(),
            "midi" => d.midi = None,
            "trigger" => {
                d.trigger = v.parse().unwrap_or(0);
                return true;
            }
            "signal" => d.signal = v.parse().unwrap_or(0),
            "filter-title" => d.filter_title = v.to_string(),
            "filter-category" => d.filter_category = v.to_string(),
            "filter-kind" => d.filter_kind = v.parse().unwrap_or(-1),
            "cooldown" => d.cooldown = v.to_string(),
            "at" => d.at = v.to_string(),
            "date" => {
                let was = d.date.is_empty();
                d.date = v.to_string();
                return was != d.date.is_empty();
            }
            "premiere-date" => d.premiere_date = v.to_string(),
            "media" => d.media = pick(&ch.media),
            "countdown-element" => d.countdown_element = pick(&ch.elements),
            "countdown-min" => d.countdown_min = v.to_string(),
            "telegram-min" => d.telegram_min = v.to_string(),
            "telegram-text" => d.telegram_text = v.to_string(),
            "interrupt" => d.interrupt = !v.is_empty(),
            _ if f.starts_with("sim-") => {
                let Some((what, i)) = f[4..].split_once(':') else { return false };
                let Some(o) = i.parse::<usize>().ok().and_then(|i| sim_channels(&d.channels).into_iter().nth(i)) else { return false };
                match what {
                    "on" if !v.is_empty() => {
                        if !d.channels.contains(&o.id) {
                            d.channels.push(o.id.clone());
                        }
                        // its own element with the same id, if it has one
                        let same = o.elements.iter().any(|(id, _)| *id == d.countdown_element);
                        d.countdown_on.insert(o.id, if same { d.countdown_element.clone() } else { String::new() });
                    }
                    "on" => {
                        d.channels.retain(|c| *c != o.id);
                        d.countdown_on.remove(&o.id);
                    }
                    _ => {
                        let k = v.parse::<usize>().unwrap_or(0);
                        let e = k.checked_sub(1).and_then(|k| o.elements.get(k)).map(|(id, _)| id.clone()).unwrap_or_default();
                        d.countdown_on.insert(o.id, e);
                    }
                }
                return true;
            }
            _ if f.starts_with("day") => {
                if let Some(i) = f[3..].parse::<usize>().ok().filter(|i| *i < 7) {
                    d.days[i] = !v.is_empty();
                }
            }
            _ => {}
        }
        false
    });
    if redraw.is_some() {
        show_editor(c);
    }
}

fn action_edited(c: &mut Ctx, list: i32, i: usize, f: &str, v: &str) {
    let ch = Choices::of(c);
    let structural = draft(|d| {
        let l = if list == 0 { &mut d.actions } else { &mut d.after };
        let Some(s) = l.get_mut(i) else { return false };
        match f {
            "kind" => {
                let k = v.parse::<usize>().unwrap_or(0).min(ACTIONS.len() - 1);
                if ACTIONS[k].1 != ACTIONS[s.kind].1 {
                    s.arg.clear();
                    s.text2.clear();
                }
                s.kind = k;
                if ACTIONS[k].1 == Arg::Secs && s.arg.is_empty() {
                    s.arg = "5".into();
                }
            }
            "arg" => {
                let list = ch.list(ACTIONS[s.kind].1);
                s.arg = v.parse::<usize>().ok().and_then(|i| list.get(i)).map(|(id, _)| id.clone()).unwrap_or_default();
            }
            "text" => s.arg = v.to_string(),
            "text2" => s.text2 = v.to_string(),
            _ => {}
        }
        true
    });
    if structural.is_some() {
        show_editor(c);
    }
}

/// The draft into the editor's properties.
fn show_editor(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let ch = Choices::of(c);
    let g = ui.global::<Panel>();
    let ch_id = c.model.ch();
    let base = c.worker.api().base.trim_end_matches('/').to_string();
    DRAFT.with(|d| {
        let d = d.borrow();
        let Some(d) = d.as_ref() else { return };
        let (kind, title) = match d.kind {
            Kind::Macro => ("macro", if d.index.is_some() { "Кнопка пульта" } else { "Новая кнопка" }),
            Kind::Scenario => ("scenario", if d.index.is_some() { "Сценарий «если — то»" } else { "Новый сценарий" }),
            Kind::Timer => ("timer", if d.index.is_some() { "Действие по расписанию" } else { "Новое действие по расписанию" }),
            Kind::Premiere => ("premiere", if d.index.is_some() { "Премьера" } else { "Новая премьера" }),
        };
        g.set_editor_kind(kind.into());
        g.set_editor_title(title.into());
        g.set_name(d.name.as_str().into());
        g.set_palette(vec_model(PALETTE.iter().map(|p| color(p)).collect()));
        g.set_color_index(d.color as i32);
        g.set_hotkey(d.hotkey.as_str().into());
        g.set_midi(d.midi.as_ref().map(|m| m.label()).unwrap_or_default().into());
        g.set_learning(midi::LEARN.with(|l| l.get()));
        g.set_triggers(vec_model(TRIGGERS.iter().map(|s| SharedString::from(*s)).collect()));
        g.set_trigger_index(d.trigger as i32);
        g.set_signal_options(vec_model(SIGNALS.iter().map(|s| SharedString::from(*s)).collect()));
        g.set_signal_index(d.signal as i32);
        g.set_filter_title(d.filter_title.as_str().into());
        g.set_filter_category(d.filter_category.as_str().into());
        g.set_kind_options(vec_model(KINDS.iter().map(|k| SharedString::from(kind_label(*k))).collect()));
        g.set_filter_kind(d.filter_kind);
        g.set_cooldown(d.cooldown.as_str().into());
        g.set_at(d.at.as_str().into());
        g.set_days(vec_model(d.days.to_vec()));
        g.set_date(d.date.as_str().into());
        g.set_premiere_date(d.premiere_date.as_str().into());
        g.set_premiere_media(ch.media.iter().position(|(id, _)| *id == d.media).map_or(-1, |p| p as i32));
        g.set_element_options(labels(&ch.elements));
        g.set_countdown_element(ch.elements.iter().position(|(id, _)| *id == d.countdown_element).map_or(-1, |p| p as i32));
        g.set_countdown_min(d.countdown_min.as_str().into());
        g.set_telegram_min(d.telegram_min.as_str().into());
        g.set_telegram_text(d.telegram_text.as_str().into());
        g.set_interrupt(d.interrupt);
        g.set_sim_rows(same_rows(g.get_sim_rows(), sim_rows(d)));
        g.set_action_kinds(vec_model(ACTIONS.iter().map(|(l, _, _)| SharedString::from(*l)).collect()));
        g.set_actions(same_rows(g.get_actions(), d.actions.iter().map(|s| row(&ch, s)).collect()));
        g.set_after(same_rows(g.get_after(), d.after.iter().map(|s| row(&ch, s)).collect()));
        let mut test = c.model.automation.clone();
        g.set_editor_error(d.apply(&mut test).err().unwrap_or_default().into());
        let hint = match d.kind {
            Kind::Macro if !d.id.is_empty() => {
                format!("Stream Deck: POST {base}/api/v1/channels/{ch_id}/macros/{}/run (заголовок Authorization: Bearer <токен>)", d.id)
            }
            Kind::Macro => "Адрес для Stream Deck появится после сохранения.".into(),
            Kind::Premiere => "Элемент отсчёта — текст или плашка с {premiere_countdown} (ММ:СС до начала) и {premiere_title}. За минуты отсчёта элемент показывается, в начале премьеры убирается и ролик выходит в эфир. «Также на каналах» — одновременный показ на других каналах проекта: там остаётся своя графика канала, а элемент отсчёта выбирается из графики того канала. Анонс в Telegram отправляет только этот канал.".into(),
            Kind::Timer => "Без отмеченных дней — каждый день. Дата — один раз.".into(),
            Kind::Scenario => "«Не чаще» не даёт сценарию срабатывать подряд (секунды). «Когда условие закончится» — например, убрать плашку LIVE после прямого эфира.".into(),
        };
        g.set_editor_hint(hint.into());
    });
}

fn editor_save(c: &mut Ctx) {
    let mut a = c.model.automation.clone();
    let r = draft(|d| d.apply(&mut a));
    match r {
        Some(Ok(())) => {
            if let Some(ui) = c.window() {
                ui.global::<Panel>().set_editor_open(false);
            }
            midi::LEARN.with(|l| l.set(false));
            save(c, a);
        }
        Some(Err(e)) => c.toast(e, true),
        None => {}
    }
}

/// Run the chain being edited without saving it.
fn editor_test(c: &mut Ctx) {
    let r = draft(|d| Draft::chain(&d.actions));
    match r {
        Some(Ok(actions)) if !actions.is_empty() => {
            let ch = c.model.ch();
            let body = serde_json::json!({ "cmd": "run_actions", "actions": actions, "source": "проверка из редактора пульта" });
            c.worker.spawn(move |api| {
                let r = api.post(&format!("/channels/{ch}/command"), &body);
                Ok(crate::net::Msg::Apply(Box::new(move |c: &mut Ctx| match r {
                    Ok(_) => c.toast("Действия выполняются", false),
                    Err(e) => c.toast(crate::ru::server(&e), true),
                })))
            });
        }
        Some(Ok(_)) => c.toast("Действий нет", true),
        Some(Err(e)) => c.toast(e, true),
        None => {}
    }
}

fn learn_midi(c: &mut Ctx) {
    midi::ensure_open(c);
    if !midi::has_ports() {
        c.toast("MIDI-устройства не найдены: подключите пульт и нажмите ещё раз", true);
        return;
    }
    midi::LEARN.with(|l| l.set(!l.get()));
    show_editor(c);
}

// ---------------------------------------------------------------- screen

fn next_timer(t: &TimedAction, now: NaiveDateTime) -> Option<NaiveDateTime> {
    t.due(now, now + chrono::Duration::days(8))
}

fn in_words(ms: i64) -> String {
    let m = ms / 60_000;
    match m {
        ..1 => "меньше минуты".into(),
        1..60 => format!("через {m} мин"),
        60..1440 => format!("через {} ч {} мин", m / 60, m % 60),
        _ => format!("через {} дн", m / 1440),
    }
}

pub fn refresh(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Panel>();
    let ch = Choices::of(c);
    let a = &c.model.automation;
    let now = Local::now().naive_local();
    let summary = |actions: &[Action]| {
        let s: Vec<String> = actions.iter().map(|x| ch.label(x)).collect();
        if s.is_empty() { "Действий нет".to_string() } else { s.join(" → ") }
    };
    let problems = |actions: &[Action]| -> String {
        actions
            .iter()
            .filter_map(|x| {
                let s = Step::of(x);
                let list = ch.list(ACTIONS[s.kind].1);
                (!list.is_empty() && !s.arg.is_empty() && !list.iter().any(|(id, _)| *id == s.arg)).then(|| format!("«{}» не найден", s.arg))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let tiles: Vec<MacroTile> = a
        .macros
        .iter()
        .enumerate()
        .map(|(i, m)| MacroTile {
            index: i as i32,
            id: m.id.as_str().into(),
            name: if m.name.is_empty() { m.id.as_str().into() } else { m.name.as_str().into() },
            color: color(if m.color.is_empty() { PALETTE[5] } else { &m.color }),
            keys: m.hotkey.as_str().into(),
            midi: m.midi.as_ref().map(|x| format!("MIDI {}", x.label())).unwrap_or_default().into(),
            summary: summary(&m.actions).into(),
            fired: false,
        })
        .collect();
    g.set_macros(same_rows(g.get_macros(), tiles));
    let scenarios: Vec<AutoRow> = a
        .scenarios
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut detail = format!("Если: {} → {}", s.when.label(), summary(&s.actions));
            if !s.after.is_empty() {
                detail.push_str(&format!("; по окончании → {}", summary(&s.after)));
            }
            if s.cooldown_secs > 0 {
                detail.push_str(&format!(" · не чаще раза в {} с", s.cooldown_secs));
            }
            AutoRow {
                index: i as i32,
                name: if s.name.is_empty() { s.when.label().into() } else { s.name.as_str().into() },
                detail: detail.into(),
                next: SharedString::new(),
                enabled: s.enabled,
                problem: problems(&s.actions.iter().chain(&s.after).cloned().collect::<Vec<_>>()).into(),
            }
        })
        .collect();
    g.set_scenarios(same_rows(g.get_scenarios(), scenarios));
    const DAYS: [&str; 7] = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
    let timers: Vec<AutoRow> = a
        .timers
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let when = match t.date {
                Some(d) => d.format("%d.%m.%Y").to_string(),
                None if t.days.is_empty() || t.days.len() == 7 => "каждый день".into(),
                None => t.days.iter().map(|d| DAYS[d.num_days_from_monday() as usize]).collect::<Vec<_>>().join(", "),
            };
            let next = if t.enabled { next_timer(t, now).map(|n| in_words((n - now).num_milliseconds())).unwrap_or_default() } else { String::new() };
            AutoRow {
                index: i as i32,
                name: if t.name.is_empty() { summary(&t.actions).into() } else { t.name.as_str().into() },
                detail: format!("{} · {} → {}", t.at.format("%H:%M"), when, summary(&t.actions)).into(),
                next: next.into(),
                enabled: t.enabled,
                problem: problems(&t.actions).into(),
            }
        })
        .collect();
    g.set_timers(same_rows(g.get_timers(), timers));
    let premieres: Vec<AutoRow> = a
        .premieres
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let media = ch.media.iter().find(|(id, _)| *id == p.media).map(|(_, l)| l.clone());
            let mut detail = vec![
                p.at.format("%d.%m.%Y %H:%M").to_string(),
                format!("ролик «{}»", media.clone().unwrap_or_else(|| p.media.clone())),
            ];
            if !p.countdown_element.is_empty() {
                detail.push(format!("отсчёт за {} мин", p.countdown_min));
            }
            if p.telegram_min > 0 {
                detail.push(format!("Telegram за {} мин", p.telegram_min));
            }
            if !p.channels.is_empty() {
                detail.push(format!("также: {}", p.channels.iter().map(|c| channel_name(c)).collect::<Vec<_>>().join(", ")));
            }
            if !p.interrupt {
                detail.push("после текущего ролика".into());
            }
            let left = (p.at - now).num_milliseconds();
            AutoRow {
                index: i as i32,
                name: p.title.as_str().into(),
                detail: detail.join(" · ").into(),
                next: if left > 0 { in_words(left) } else { "прошла".into() }.into(),
                enabled: p.enabled,
                problem: {
                    let mut v = Vec::new();
                    if media.is_none() && !ch.media.is_empty() {
                        v.push(format!("ролик «{}» не найден", p.media));
                    }
                    v.extend(target_problems(&p.id));
                    v.join(" · ")
                }
                .into(),
            }
        })
        .collect();
    g.set_premieres(same_rows(g.get_premieres(), premieres));
    let incoming: Vec<AutoRow> = SIM.with(|s| {
        s.borrow()
            .incoming
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let origin = if p.origin_name.is_empty() { p.origin.clone() } else { p.origin_name.clone() };
                let mut detail = vec![format!("с канала «{origin}»"), p.at.format("%d.%m.%Y %H:%M").to_string()];
                let media = ch.media.iter().find(|(id, _)| *id == p.media).map(|(_, l)| l.clone());
                detail.push(format!("ролик «{}»", media.unwrap_or_else(|| p.media.clone())));
                detail.push(match &p.countdown_element {
                    Some(e) => format!("отсчёт «{}» за {} мин", ch.elements.iter().find(|(id, _)| id == e).map_or(e.as_str(), |(_, l)| l.as_str()), p.countdown_min),
                    None => "без отсчёта".into(),
                });
                if !p.interrupt {
                    detail.push("после текущего ролика".into());
                }
                let left = (p.at - now).num_milliseconds();
                AutoRow {
                    index: i as i32,
                    name: p.title.as_str().into(),
                    detail: detail.join(" · ").into(),
                    next: if !p.enabled { String::new() } else if left > 0 { in_words(left) } else { "прошла".into() }.into(),
                    enabled: p.enabled,
                    problem: if p.media_found { String::new() } else { format!("ролика «{}» нет в медиатеке этого канала — премьера здесь не выйдет", p.media) }.into(),
                }
            })
            .collect()
    });
    g.set_incoming(same_rows(g.get_incoming(), incoming));
    g.set_paused(a.paused);
    g.set_can_edit(true);
    g.set_silence_switch(a.audio_guard.switch_on_silence);
    g.set_silence_secs(a.audio_guard.silence_secs.to_string().into());
    g.set_media_options(labels(&ch.media));
    g.set_fallback_index(ch.media.iter().position(|(id, _)| *id == a.audio_guard.fallback).map_or(-1, |p| p as i32));
    g.set_log_clipping(a.audio_guard.log_clipping);
    let base = c.worker.api().base.trim_end_matches('/').to_string();
    g.set_stream_deck_url(format!("{base}/api/v1/channels/{}/macros/<id>/run", c.model.ch()).into());
    g.set_midi_status(midi::status().into());
}

/// Snapshots: sample buttons, scenarios, timers and premieres built from
/// the channel's own media and graphics (nothing is saved).
#[cfg_attr(not(feature = "snapshot"), allow(dead_code))]
pub fn demo(c: &mut Ctx) {
    let media: Vec<String> = c.model.library.iter().map(|m| m.id.clone()).collect();
    let el: Vec<String> = c.model.graphics.elements.iter().map(|e| e.id.clone()).collect();
    let m = |i: usize| media.get(i).cloned().unwrap_or_else(|| "intro".into());
    let e = |i: usize| el.get(i).cloned().unwrap_or_else(|| "logo".into());
    let mac = |id: &str, name: &str, color: &str, key: &str, actions: Vec<Action>| Macro {
        id: id.into(),
        name: name.into(),
        color: color.into(),
        hotkey: key.into(),
        midi: None,
        actions,
    };
    let now = Local::now().naive_local();
    let a = Automation {
        macros: vec![
            mac("intro", "Заставка + плашка", PALETTE[5], "F5", vec![
                Action::PlayNow { media: m(0) },
                Action::ShowGraphic { element: e(0) },
                Action::PauseSchedule,
            ]),
            Macro {
                midi: Some(MidiBinding { note: Some(36), cc: None, channel: Some(1) }),
                ..mac("break", "Реклама сейчас", PALETTE[0], "F6", vec![Action::AdBreak { ad_break: "main".into(), now: true }])
            },
            mac("back", "Вернуться в эфир", PALETTE[3], "F7", vec![
                Action::HideGraphic { element: e(0) },
                Action::ResumeSchedule,
            ]),
            mac("standby", "Технический перерыв", PALETTE[1], "Ctrl+F8", vec![
                Action::Standby,
                Action::Telegram { text: "Технический перерыв, скоро вернёмся".into() },
            ]),
            mac("news", "Срочно: молния", PALETTE[6], "", vec![
                Action::SetVar { key: "breaking".into(), value: Some("Срочная новость".into()) },
                Action::ShowGraphic { element: e(1) },
                Action::Wait { secs: 15.0 },
                Action::HideGraphic { element: e(1) },
            ]),
        ],
        scenarios: vec![
            Scenario {
                id: "live".into(),
                name: "Плашка LIVE на прямом эфире".into(),
                enabled: true,
                when: Trigger::LiveStarted,
                actions: vec![Action::ShowGraphic { element: e(1) }],
                after: vec![Action::HideGraphic { element: e(1) }],
                cooldown_secs: 0,
            },
            Scenario {
                id: "silence".into(),
                name: "Тишина в эфире".into(),
                enabled: true,
                when: Trigger::SignalProblem { problem: Some(SignalKind::Silence) },
                actions: vec![Action::Telegram { text: "В эфире тишина: {title}".into() }],
                after: vec![],
                cooldown_secs: 300,
            },
            Scenario {
                id: "news".into(),
                name: String::new(),
                enabled: false,
                when: Trigger::ItemStarted { filter: ItemFilter { category: Some("Новости".into()), ..Default::default() } },
                actions: vec![Action::AutoGraphic { element: e(0) }],
                after: vec![],
                cooldown_secs: 0,
            },
        ],
        timers: vec![
            TimedAction {
                id: "restart".into(),
                name: "Ночной перезапуск кодировщика".into(),
                enabled: true,
                at: NaiveTime::from_hms_opt(3, 0, 0).unwrap_or_default(),
                days: vec![],
                date: None,
                actions: vec![Action::RestartEncoder],
            },
            TimedAction {
                id: "logo".into(),
                name: "Утренний логотип".into(),
                enabled: true,
                at: NaiveTime::from_hms_opt(6, 0, 0).unwrap_or_default(),
                days: vec![Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri],
                date: None,
                actions: vec![Action::SetImage { element: e(0), path: "media/logo-morning.png".into() }],
            },
            TimedAction {
                id: "friday".into(),
                name: "Анонс выходных в Telegram".into(),
                enabled: true,
                at: NaiveTime::from_hms_opt(18, 0, 0).unwrap_or_default(),
                days: vec![Weekday::Fri],
                date: None,
                actions: vec![Action::Telegram { text: "На выходных в эфире: {next}".into() }],
            },
        ],
        premieres: vec![Premiere {
            id: "film".into(),
            title: "Премьера: «Северный ветер»".into(),
            at: now + chrono::Duration::minutes(95),
            media: m(1),
            enabled: true,
            countdown_element: e(1),
            countdown_min: 10,
            telegram_min: 30,
            telegram_text: String::new(),
            interrupt: true,
            channels: vec!["second".into()],
            countdown_on: BTreeMap::new(),
        }],
        ..Default::default()
    };
    c.model.automation = Automation::default();
    loaded(c, a);
}

/// MIDI controllers: every input port is listened to; a note or a
/// controller bound to a button runs it.
mod midi {
    use std::cell::{Cell, RefCell};

    use midir::{MidiInput, MidiInputConnection};

    use super::super::{Ctx, with};

    thread_local! {
        pub static LEARN: Cell<bool> = const { Cell::new(false) };
        static PORTS: RefCell<Option<Vec<(String, MidiInputConnection<()>)>>> = const { RefCell::new(None) };
    }

    pub fn has_ports() -> bool {
        PORTS.with(|p| p.borrow().as_ref().is_some_and(|v| !v.is_empty()))
    }

    pub fn status() -> String {
        PORTS.with(|p| match p.borrow().as_ref() {
            None => String::new(),
            Some(v) if v.is_empty() => "MIDI-пульт не подключён".into(),
            Some(v) => format!("MIDI: {}", v.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")),
        })
    }

    /// Open the ports once a button has a MIDI control.
    pub fn ensure(c: &mut Ctx) {
        if c.model.automation.macros.iter().any(|m| m.midi.is_some()) && PORTS.with(|p| p.borrow().is_none()) {
            ensure_open(c);
        }
    }

    /// (Re)open every input port.
    pub fn ensure_open(_c: &mut Ctx) {
        PORTS.with(|p| {
            let mut p = p.borrow_mut();
            *p = None;
            let mut list = Vec::new();
            let Ok(probe) = MidiInput::new("Liverix") else {
                *p = Some(list);
                return;
            };
            let ports = probe.ports();
            for port in ports {
                let name = probe.port_name(&port).unwrap_or_else(|_| "MIDI".into());
                let Ok(input) = MidiInput::new("Liverix") else { continue };
                let conn = input.connect(
                    &port,
                    "liverix-panel",
                    |_, msg, _| {
                        let msg = msg.to_vec();
                        let _ = slint::invoke_from_event_loop(move || with(move |c| message(c, &msg)));
                    },
                    (),
                );
                if let Ok(conn) = conn {
                    list.push((name, conn));
                }
            }
            *p = Some(list);
        });
    }

    fn message(c: &mut Ctx, msg: &[u8]) {
        let [status, data1, data2, ..] = *msg else { return };
        let pressed = match status & 0xf0 {
            0x90 => data2 > 0,
            0xb0 => data2 >= 64,
            _ => false,
        };
        if !pressed {
            return;
        }
        if LEARN.with(|l| l.get()) {
            let ch = Some((status & 0x0f) + 1);
            let b = if status & 0xf0 == 0x90 {
                lvx_core::automation::MidiBinding { note: Some(data1), cc: None, channel: ch }
            } else {
                lvx_core::automation::MidiBinding { note: None, cc: Some(data1), channel: ch }
            };
            LEARN.with(|l| l.set(false));
            super::draft(|d| d.midi = Some(b));
            super::show_editor(c);
            return;
        }
        let ids: Vec<String> =
            c.model.automation.macros.iter().filter(|m| m.midi.as_ref().is_some_and(|b| b.matches(msg))).map(|m| m.id.clone()).collect();
        for id in ids {
            super::run_macro(c, &id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_survives_the_editor() {
        let all = [
            Action::PlayNow { media: "a".into() },
            Action::Queue { media: "a".into() },
            Action::AdBreak { ad_break: "b".into(), now: true },
            Action::AdBreak { ad_break: "b".into(), now: false },
            Action::Skip,
            Action::Standby,
            Action::PauseSchedule,
            Action::ResumeSchedule,
            Action::ShowGraphic { element: "e".into() },
            Action::HideGraphic { element: "e".into() },
            Action::AutoGraphic { element: "e".into() },
            Action::SetVar { key: "k".into(), value: Some("v".into()) },
            Action::SetVar { key: "k".into(), value: None },
            Action::SetImage { element: "e".into(), path: "logo.png".into() },
            Action::SwitchSchedule { schedule: None },
            Action::SwitchSchedule { schedule: Some("s".into()) },
            Action::RestartEncoder,
            Action::StartAir,
            Action::StopAir,
            Action::Telegram { text: "t".into() },
            Action::Wait { secs: 2.5 },
            Action::RunMacro { id: "m".into() },
            Action::Log { text: "x".into() },
        ];
        for a in all {
            assert_eq!(Step::of(&a).action().unwrap(), a);
        }
        assert_eq!(parse_secs("2,5"), Some(2.5));
        assert!(Step { kind: 0, ..Default::default() }.action().is_err());
    }

    #[test]
    fn scenario_draft_round_trip() {
        let s = Scenario {
            id: "s1".into(),
            name: "LIVE".into(),
            enabled: true,
            when: Trigger::ItemStarted {
                filter: ItemFilter { category: Some("Новости".into()), kind: Some(MediaKind::Stream), media: None, title: "утро".into() },
            },
            actions: vec![Action::ShowGraphic { element: "live".into() }],
            after: vec![Action::HideGraphic { element: "live".into() }],
            cooldown_secs: 30,
        };
        let mut a = Automation { scenarios: vec![s.clone()], ..Default::default() };
        Draft::of_scenario(0, &s).apply(&mut a).unwrap();
        assert_eq!(a.scenarios, vec![s]);
    }

    #[test]
    fn timer_and_premiere_drafts() {
        let mut a = Automation::default();
        let mut d = Draft::blank(Kind::Timer);
        d.at = "03:00".into();
        d.days[4] = true;
        d.actions.push(Step { kind: 14, ..Default::default() });
        d.apply(&mut a).unwrap();
        assert_eq!(a.timers[0].days, vec![Weekday::Fri]);
        assert_eq!(a.timers[0].id, "timer-1");
        let mut p = Draft::blank(Kind::Premiere);
        p.name = "Фильм".into();
        p.premiere_date = "31.12.2026".into();
        p.at = "23:00".into();
        assert!(p.apply(&mut a).is_err(), "no media");
        p.media = "film".into();
        p.telegram_min = "30".into();
        p.channels = vec!["second".into(), "third".into()];
        p.countdown_on.insert("second".into(), "count".into());
        p.countdown_on.insert("gone".into(), "x".into());
        p.apply(&mut a).unwrap();
        assert_eq!(a.premieres[0].channels, vec!["second", "third"]);
        assert_eq!(a.premieres[0].countdown_on.len(), 1, "only the channels chosen");
        assert_eq!(a.premieres[0].telegram_min, 30);
    }
}
