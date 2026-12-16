//! Channel automation (`automation.json`): macro buttons (Air › Кнопки,
//! keyboard shortcuts, the API), "if — then" scenarios (Выход и запись ›
//! Сценарии), the action schedule and premieres (Сетка вещания). One
//! editor serves all of them.

mod editor;
mod simulcast;

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{Local, NaiveDateTime, NaiveTime, Weekday};
use slint::{Color, ComponentHandle, Model, SharedString};

use lvx_core::automation::{Action, Automation, ItemFilter, Macro, Premiere, Scenario, SignalKind, TimedAction, Trigger};

pub use self::editor::media_picked;
use self::editor::{
    ACTIONS, Choices, Kind, Step, action_edited, draft, editor_save, editor_test, field_edited, labels, open, pick_media, show_editor,
};
pub use self::simulcast::load_simulcast;
use self::simulcast::{SIM, channel_name, target_problems};
use super::{Ctx, same_rows, with};
use crate::keymap::Chord;
use crate::shell::{AppWindow, Auto, AutoRow, MacroTile};

const PALETTE: [&str; 8] = ["#d32f2f", "#f57c00", "#fbc02d", "#388e3c", "#0097a7", "#1976d2", "#7b1fa2", "#5d4037"];

fn color(hex: &str) -> Color {
    let h = hex.trim_start_matches('#');
    match u32::from_str_radix(h, 16) {
        Ok(v) if h.len() == 6 => Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => Color::from_rgb_u8(0x19, 0x76, 0xd2),
    }
}

// ---------------------------------------------------------------- wiring

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Auto>();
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
    g.on_pick_media(|list, i| with(move |c| pick_media(c, list, i.max(0) as usize)));
    g.on_editor_save(|| with(editor_save));
    g.on_editor_test(|| with(editor_test));
}

/// Open the editor of a timed action, a premiere… (`kind` as `Auto.edit`).
pub fn edit(c: &mut Ctx, kind: &str, i: usize) {
    open(c, Kind::parse(kind), Some(i));
}

fn save(c: &mut Ctx, a: Automation) {
    c.model.automation = a.clone();
    refresh(c);
    load_simulcast(c);
    hotkeys_changed(c);
    c.save_doc("/automation", a, "Автоматизация");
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

/// Highlight the button that was pressed (also from a key).
fn flash(c: &Ctx, id: &str) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Auto>();
    let tiles = g.get_macros();
    let Some(i) = (0..tiles.row_count()).find(|i| tiles.row_data(*i).is_some_and(|t| t.id == id)) else { return };
    if let Some(mut t) = tiles.row_data(i) {
        t.fired = true;
        tiles.set_row_data(i, t);
    }
    let weak = c.ui.clone();
    slint::Timer::single_shot(Duration::from_millis(700), move || {
        if let Some(ui) = weak.upgrade() {
            let tiles = ui.global::<Auto>().get_macros();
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
            ui.global::<Auto>().set_editor_open(false);
        }
        save(c, a);
    });
}

// ---------------------------------------------------------------- marks

/// A timed action or a premiere at its moment: the engine runs them by
/// the clock, apart from the plan, so the queue of «Эфир» and the
/// timeline of «Сетка вещания» put them in as marks.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: NaiveDateTime,
    /// "timer" or "premiere" (as `Auto.edit` takes it).
    pub kind: &'static str,
    pub index: usize,
    pub name: String,
    pub detail: String,
}

/// Every run of the enabled timed actions and premieres in `[from, to)`,
/// in time order.
pub fn marks(c: &Ctx, from: NaiveDateTime, to: NaiveDateTime) -> Vec<Mark> {
    let a = &c.model.automation;
    if to <= from {
        return Vec::new();
    }
    let ch = Choices::of(c);
    let summary = |actions: &[Action]| actions.iter().map(|x| ch.label(x)).collect::<Vec<_>>().join(" → ");
    let mut out = Vec::new();
    for (i, t) in a.timers.iter().enumerate() {
        let name = if t.name.is_empty() { summary(&t.actions) } else { t.name.clone() };
        let detail = summary(&t.actions);
        // `due` looks after its `from`: start a moment earlier to keep `from` itself
        let mut cur = from - chrono::Duration::seconds(1);
        // `to` is exclusive
        let last = to - chrono::Duration::seconds(1);
        while let Some(at) = t.due(cur, last) {
            out.push(Mark { at, kind: "timer", index: i, name: name.clone(), detail: detail.clone() });
            cur = at;
        }
    }
    for (i, p) in a.premieres.iter().enumerate() {
        if p.enabled && p.at >= from && p.at < to {
            let media = ch.media.iter().find(|(id, _)| *id == p.media).map_or(p.media.as_str(), |(_, l)| l.as_str());
            out.push(Mark {
                at: p.at, kind: "premiere", index: i, name: p.title.clone(), detail: format!("Премьера: ролик «{media}»")
            });
        }
    }
    out.sort_by_key(|m| m.at);
    out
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
    let g = ui.global::<Auto>();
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
                (!list.is_empty() && !s.arg.is_empty() && !list.iter().any(|(id, _)| *id == s.arg))
                    .then(|| format!("«{}» не найден", s.arg))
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
            let next = if t.enabled {
                next_timer(t, now).map(|n| in_words((n - now).num_milliseconds())).unwrap_or_default()
            } else {
                String::new()
            };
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
            let mut detail =
                vec![p.at.format("%d.%m.%Y %H:%M").to_string(), format!("ролик «{}»", media.clone().unwrap_or_else(|| p.media.clone()))];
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
                    Some(e) => format!(
                        "отсчёт «{}» за {} мин",
                        ch.elements.iter().find(|(id, _)| id == e).map_or(e.as_str(), |(_, l)| l.as_str()),
                        p.countdown_min
                    ),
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
                    next: if !p.enabled {
                        String::new()
                    } else if left > 0 {
                        in_words(left)
                    } else {
                        "прошла".into()
                    }
                    .into(),
                    enabled: p.enabled,
                    problem: if p.media_found {
                        String::new()
                    } else {
                        format!("ролика «{}» нет в медиатеке этого канала — премьера здесь не выйдет", p.media)
                    }
                    .into(),
                }
            })
            .collect()
    });
    g.set_incoming(same_rows(g.get_incoming(), incoming));
    g.set_paused(a.paused);
    g.set_can_edit(true);
    g.set_media_options(labels(&ch.media));
    // the marks of timed actions and premieres in «Эфир» and «Сетка вещания»
    super::air::queue_changed(c);
    super::schedule::marks_changed(c);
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
        actions,
    };
    let now = Local::now().naive_local();
    let a = Automation {
        macros: vec![
            mac(
                "intro",
                "Заставка + плашка",
                PALETTE[5],
                "F5",
                vec![Action::PlayNow { media: m(0) }, Action::ShowGraphic { element: e(0) }, Action::PauseSchedule],
            ),
            mac("break", "Реклама сейчас", PALETTE[0], "F6", vec![Action::AdBreak { ad_break: "main".into(), now: true }]),
            mac("back", "Вернуться в эфир", PALETTE[3], "F7", vec![Action::HideGraphic { element: e(0) }, Action::ResumeSchedule]),
            mac(
                "standby",
                "Технический перерыв",
                PALETTE[1],
                "Ctrl+F8",
                vec![Action::Standby, Action::Telegram { text: "Технический перерыв, скоро вернёмся".into() }],
            ),
            mac(
                "news",
                "Срочно: молния",
                PALETTE[6],
                "",
                vec![
                    Action::SetVar { key: "breaking".into(), value: Some("Срочная новость".into()) },
                    Action::ShowGraphic { element: e(1) },
                    Action::Wait { secs: 15.0 },
                    Action::HideGraphic { element: e(1) },
                ],
            ),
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
