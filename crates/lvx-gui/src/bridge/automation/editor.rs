//! The editor of a macro button, a scenario, a timed action or a premiere:
//! the item as typed (`Draft`), the action kinds, the select choices.

use std::cell::RefCell;
use std::collections::BTreeMap;

use chrono::{Datelike, Local, NaiveDate, NaiveTime, Timelike, Weekday};
use slint::{ComponentHandle, SharedString};

use lvx_core::automation::{Action, Automation, ItemFilter, Macro, Premiere, Scenario, SignalKind, TimedAction, Trigger, kind_label};
use lvx_core::media::MediaKind;

use super::simulcast::{sim_channels, sim_rows};
use super::{PALETTE, color, save};
use crate::bridge::{Ctx, same_rows, vec_model};
use crate::shell::{ActionRow, Auto, DateValue};

pub(super) const TRIGGERS: [&str; 9] = [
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
pub(super) const SIGNALS: [&str; 5] = ["Любая", "Тишина", "Чёрный кадр", "Застывший кадр", "Перегрузка звука"];
pub(super) const KINDS: [MediaKind; 7] =
    [MediaKind::Program, MediaKind::Jingle, MediaKind::Ad, MediaKind::Promo, MediaKind::Filler, MediaKind::Image, MediaKind::Stream];

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Arg {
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
pub(super) const ACTIONS: [(&str, Arg, &str); 22] = [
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
pub(super) struct Step {
    pub(super) kind: usize,
    pub(super) arg: String,
    pub(super) text2: String,
}

impl Step {
    pub(super) fn of(a: &Action) -> Step {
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
            Action::PlaySound { path, volume_db } => {
                Step { kind: 21, arg: path.clone(), text2: if *volume_db == 0.0 { String::new() } else { fmt_secs(*volume_db as f64) } }
            }
        }
    }

    pub(super) fn action(&self) -> Result<Action, String> {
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
            11 => Action::SetVar { key: need("переменную")?, value: (!self.text2.is_empty()).then(|| self.text2.clone()) },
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
                let volume_db =
                    if v.is_empty() { 0.0 } else { parse_db(v).ok_or("Громкость: число дБ, например -6")? };
                Action::PlaySound { path: need("файл звука")?, volume_db }
            }
            _ => Action::Log { text: need("текст")? },
        })
    }
}

pub(super) fn parse_db(s: &str) -> Option<f32> {
    s.replace(',', ".").replace('−', "-").trim().parse::<f32>().ok().filter(|v| v.is_finite() && (-60.0..=12.0).contains(v))
}

pub(super) fn fmt_secs(s: f64) -> String {
    if s.fract() == 0.0 { format!("{}", s as i64) } else { format!("{s}").replace('.', ",") }
}

pub(super) fn parse_secs(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0 && *v <= 86_400.0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Macro,
    Scenario,
    Timer,
    Premiere,
}

impl Kind {
    pub(super) fn parse(s: &str) -> Option<Kind> {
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
pub(super) struct Draft {
    pub(super) kind: Kind,
    pub(super) index: Option<usize>,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) color: usize,
    pub(super) hotkey: String,
    pub(super) trigger: usize,
    pub(super) signal: usize,
    pub(super) filter_title: String,
    pub(super) filter_category: String,
    pub(super) filter_kind: i32,
    pub(super) cooldown: String,
    pub(super) at: String,
    pub(super) days: [bool; 7],
    pub(super) date: String,
    pub(super) enabled: bool,
    pub(super) premiere_date: String,
    pub(super) media: String,
    pub(super) countdown_element: String,
    pub(super) countdown_min: String,
    pub(super) telegram_min: String,
    pub(super) telegram_text: String,
    pub(super) interrupt: bool,
    /// Simulcast channels and their own countdown elements.
    pub(super) channels: Vec<String>,
    pub(super) countdown_on: BTreeMap<String, String>,
    pub(super) actions: Vec<Step>,
    pub(super) after: Vec<Step>,
}

impl Draft {
    pub(super) fn blank(kind: Kind) -> Draft {
        Draft {
            kind,
            index: None,
            id: String::new(),
            name: String::new(),
            color: 5,
            hotkey: String::new(),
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

    pub(super) fn of_macro(i: usize, m: &Macro) -> Draft {
        Draft {
            index: Some(i),
            id: m.id.clone(),
            name: m.name.clone(),
            color: PALETTE.iter().position(|p| p.eq_ignore_ascii_case(&m.color)).unwrap_or(5),
            hotkey: m.hotkey.clone(),
            actions: m.actions.iter().map(Step::of).collect(),
            ..Draft::blank(Kind::Macro)
        }
    }

    pub(super) fn of_scenario(i: usize, s: &Scenario) -> Draft {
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

    pub(super) fn of_timer(i: usize, t: &TimedAction) -> Draft {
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

    pub(super) fn of_premiere(i: usize, p: &Premiere) -> Draft {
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

    pub(super) fn trigger(&self) -> Trigger {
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

    pub(super) fn chain(steps: &[Step]) -> Result<Vec<Action>, String> {
        steps.iter().enumerate().map(|(i, s)| s.action().map_err(|e| format!("Действие {}: {e}", i + 1))).collect()
    }

    /// The edited item put back into `auto`.
    pub(super) fn apply(&self, auto: &mut Automation) -> Result<(), String> {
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
                if actions.is_empty() {
                    return Err("Добавьте кнопке хотя бы одно действие".into());
                }
                let m = Macro {
                    id: if self.id.is_empty() { taken(auto, "button") } else { self.id.clone() },
                    name: self.name.trim().to_string(),
                    color: PALETTE[self.color.min(PALETTE.len() - 1)].to_string(),
                    hotkey: self.hotkey.clone(),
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
                let date =
                    if self.date.trim().is_empty() { None } else { Some(parse_date(&self.date).ok_or("Дата: ДД.ММ.ГГГГ")?) };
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
                    if s.trim().is_empty() {
                        Ok(0)
                    } else {
                        s.trim().parse::<u32>().map_err(|_| format!("{what}: целое число минут"))
                    }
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
                    countdown_on: self
                        .countdown_on
                        .iter()
                        .filter(|(k, _)| self.channels.contains(k))
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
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

pub(super) fn weekday(i: usize) -> Weekday {
    [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun][i]
}

pub(super) fn parse_time(s: &str) -> Option<NaiveTime> {
    let s = s.trim();
    NaiveTime::parse_from_str(s, "%H:%M").or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S")).ok()
}

pub(super) fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    NaiveDate::parse_from_str(s, "%d.%m.%Y").or_else(|_| NaiveDate::parse_from_str(s, "%Y-%m-%d")).ok()
}

/// A date for the calendar of the editor (year 0: none).
fn date_value(d: Option<NaiveDate>) -> DateValue {
    d.map_or(DateValue { year: 0, month: 0, day: 0 }, |d| DateValue { year: d.year(), month: d.month() as i32, day: d.day() as i32 })
}

/// A clip chosen in the library picker: `list` 0 / 1 and `i` a media
/// action of that chain, `list` -1 the clip of the premiere.
pub fn media_picked(c: &mut Ctx, list: i32, i: usize, id: String) {
    let done = draft(|d| {
        if list < 0 {
            d.media = id;
            return true;
        }
        let l = if list == 0 { &mut d.actions } else { &mut d.after };
        match l.get_mut(i) {
            Some(s) if ACTIONS[s.kind].1 == Arg::Media => {
                s.arg = id;
                true
            }
            _ => false,
        }
    });
    if done == Some(true) {
        show_editor(c);
    }
}

/// The library picker for a clip of the editor (see [`media_picked`]).
pub(super) fn pick_media(c: &mut Ctx, list: i32, i: usize) {
    let title = if list < 0 { "Ролик премьеры" } else { "Ролик для действия" };
    crate::bridge::picker::open(c, crate::bridge::picker::Target::AutoMedia(list, i), title);
}

thread_local! {
    pub(super) static DRAFT: RefCell<Option<Draft>> = const { RefCell::new(None) };
}

pub(super) fn draft<R>(f: impl FnOnce(&mut Draft) -> R) -> Option<R> {
    DRAFT.with(|d| d.borrow_mut().as_mut().map(f))
}

// ------------------------------------------------------------- choices

/// (id, label) lists the selects of the editor offer.
pub(super) struct Choices {
    pub(super) media: Vec<(String, String)>,
    pub(super) ad_breaks: Vec<(String, String)>,
    pub(super) elements: Vec<(String, String)>,
    pub(super) schedules: Vec<(String, String)>,
    pub(super) macros: Vec<(String, String)>,
}

pub(super) fn named(id: &str, name: &str) -> String {
    if name.is_empty() || name == id { id.to_string() } else { format!("{name} ({id})") }
}

impl Choices {
    pub(super) fn of(c: &Ctx) -> Choices {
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

    pub(super) fn list(&self, a: Arg) -> &[(String, String)] {
        match a {
            Arg::Media => &self.media,
            Arg::AdBreak => &self.ad_breaks,
            Arg::Element => &self.elements,
            Arg::Schedule => &self.schedules,
            Arg::Macro => &self.macros,
            _ => &[],
        }
    }

    pub(super) fn label(&self, a: &Action) -> String {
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

pub(super) fn labels(list: &[(String, String)]) -> slint::ModelRc<SharedString> {
    vec_model(list.iter().map(|(_, l)| SharedString::from(l.as_str())).collect())
}

pub(super) fn row(ch: &Choices, s: &Step) -> ActionRow {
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
            Arg::Media => "media",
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

// ---------------------------------------------------------------- editor

pub(super) fn open(c: &mut Ctx, kind: Option<Kind>, index: Option<usize>) {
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
    show_editor(c);
    if let Some(ui) = c.window() {
        ui.global::<Auto>().set_editor_open(true);
    }
}

pub(super) fn field_edited(c: &mut Ctx, f: &str, v: &str) {
    let ch = Choices::of(c);
    let pick = |list: &[(String, String)]| v.parse::<usize>().ok().and_then(|i| list.get(i)).map(|(id, _)| id.clone()).unwrap_or_default();
    let redraw = draft(|d| {
        match f {
            "name" => d.name = v.to_string(),
            "color" => d.color = v.parse().unwrap_or(d.color),
            "hotkey" => d.hotkey = v.to_string(),
            "trigger" => {
                d.trigger = v.parse().unwrap_or(0);
                return true;
            }
            "signal" => d.signal = v.parse().unwrap_or(0),
            "filter-title" => d.filter_title = v.to_string(),
            "filter-category" => d.filter_category = v.to_string(),
            "filter-kind" => d.filter_kind = v.parse().unwrap_or(-1),
            "cooldown" => d.cooldown = v.to_string(),
            // chosen in a picker: the field shows the draft again
            "at" => {
                d.at = v.to_string();
                return true;
            }
            "date" => {
                d.date = v.to_string();
                return true;
            }
            "premiere-date" => {
                d.premiere_date = v.to_string();
                return true;
            }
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

pub(super) fn action_edited(c: &mut Ctx, list: i32, i: usize, f: &str, v: &str) {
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
pub(super) fn show_editor(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let ch = Choices::of(c);
    let g = ui.global::<Auto>();
    DRAFT.with(|d| {
        let d = d.borrow();
        let Some(d) = d.as_ref() else { return };
        let (kind, title) = match d.kind {
            Kind::Macro => ("macro", if d.index.is_some() { "Кнопка" } else { "Новая кнопка" }),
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
        let at = parse_time(&d.at);
        g.set_at_hour(at.map_or(-1, |t| t.hour() as i32));
        g.set_at_minute(at.map_or(-1, |t| t.minute() as i32));
        g.set_days(vec_model(d.days.to_vec()));
        g.set_date(d.date.as_str().into());
        g.set_date_value(date_value(parse_date(&d.date)));
        g.set_premiere_date(d.premiere_date.as_str().into());
        g.set_premiere_date_value(date_value(parse_date(&d.premiere_date)));
        g.set_today(date_value(Some(Local::now().date_naive())));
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
            Kind::Macro => String::new(),
            Kind::Premiere => "В назначенное время ролик выходит в эфир. Отсчёт — текст или плашка с {premiere_countdown} (ММ:СС) и {premiere_title}; на других каналах берётся элемент из их графики.".into(),
            Kind::Timer => "Без отмеченных дней — каждый день. Дата — один раз.".into(),
            Kind::Scenario => "«Не чаще» не даёт сценарию срабатывать подряд (секунды). «Когда условие закончится» — например, убрать плашку LIVE после прямого эфира.".into(),
        };
        g.set_editor_hint(hint.into());
    });
}

pub(super) fn editor_save(c: &mut Ctx) {
    let mut a = c.model.automation.clone();
    let r = draft(|d| d.apply(&mut a));
    match r {
        Some(Ok(())) => {
            if let Some(ui) = c.window() {
                ui.global::<Auto>().set_editor_open(false);
            }
            save(c, a);
        }
        Some(Err(e)) => c.toast(e, true),
        None => {}
    }
}

/// Run the chain being edited without saving it.
pub(super) fn editor_test(c: &mut Ctx) {
    let r = draft(|d| Draft::chain(&d.actions));
    match r {
        Some(Ok(actions)) if !actions.is_empty() => {
            let ch = c.model.ch();
            let body = serde_json::json!({ "cmd": "run_actions", "actions": actions, "source": "проверка из редактора автоматизации" });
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
                filter: ItemFilter {
                    category: Some("Новости".into()), kind: Some(MediaKind::Stream), media: None, title: "утро".into()
                },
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
