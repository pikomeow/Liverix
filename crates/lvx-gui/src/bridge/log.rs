//! Event log screen: live channel events (newest first), the tail of the
//! server log file, filtered by level and text; pause, clear, export. The
//! third tab is the channel journal: who changed what, with rollback, and
//! notes for the next shift; then changes waiting for approval and the
//! morning report of the nightly check.

use chrono::{DateTime, Local, Utc};
use slint::{ComponentHandle, Model, SharedString, VecModel};

use super::{Ctx, vec_model, with};
use crate::model::LogLine;
use crate::net::Msg;
use crate::shell::{AppWindow, JournalRow, Log, LogRow, NightRow, ProposalRow};
use lvx_core::project::journal::{Entry, EntryKind};
use lvx_core::project::proposals::{Proposal, Status};

const SERVER_LINES: usize = 1000;

#[derive(Default)]
pub struct LogState {
    /// Server log file lines, newest first.
    server: Vec<LogLine>,
    /// Lines currently shown (for export).
    shown: Vec<LogLine>,
    /// Events that arrived while paused.
    unseen: usize,
    /// Channel journal, newest first.
    journal: Vec<Entry>,
    /// Proposals, pending first.
    proposals: Vec<Proposal>,
    /// The newest morning report (`null`: none yet).
    night: serde_json::Value,
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Log>();
    g.on_refresh_list(|| with(refresh));
    g.on_pause(|on| {
        with(move |c| {
            c.log.unseen = 0;
            if let Some(ui) = c.window() {
                ui.global::<Log>().set_paused(on);
            }
            refresh(c);
        })
    });
    g.on_clear(|| {
        with(|c| {
            c.model.log.clear();
            c.log.unseen = 0;
            refresh(c);
        })
    });
    g.on_reload(|| with(reload));
    g.on_export(|| with(export));
    g.on_add_note(|| with(|c| add_note(c, false)));
    g.on_hand_over(|| with(|c| add_note(c, true)));
    g.on_undo(|r| with(move |c| undo(c, r)));
    g.on_approve(|r| with(move |c| decide(c, r, "approve")));
    g.on_reject(|r| with(move |c| decide(c, r, "reject")));
    g.on_withdraw(|r| with(move |c| decide(c, r, "withdraw")));
    g.on_set_approvals(|on| with(move |c| set_approvals(c, on)));
    g.on_night_check(|| with(night_check));
    g.on_set_night(|| with(set_night));
}

pub fn opened(c: &mut Ctx) {
    reload(c);
}

/// Server log on its tab; the live list just redraws.
fn reload(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let tab = ui.global::<Log>().get_tab();
    if tab == 2 {
        load_journal(c);
        return;
    }
    if tab == 3 {
        load_proposals(c);
        return;
    }
    if tab == 4 {
        load_night(c);
        return;
    }
    if tab != 1 {
        refresh(c);
        return;
    }
    ui.global::<Log>().set_loading(true);
    c.worker.spawn(|api| {
        let text = api.get_bytes(&format!("/logs?lines={SERVER_LINES}")).map(|b| String::from_utf8_lossy(&b).into_owned());
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            match text {
                Ok(t) => c.log.server = t.lines().rev().filter(|l| !l.trim().is_empty()).map(parse_server_line).collect(),
                Err(e) => {
                    c.log.server.clear();
                    c.toast(format!("Журнал сервера недоступен: {e}"), true);
                }
            }
            if let Some(ui) = c.window() {
                ui.global::<Log>().set_loading(false);
            }
            refresh(c);
        })))
    });
}

/// A live event arrived.
/// `n` new lines arrived.
pub fn changed(c: &mut Ctx, n: usize) {
    if c.section() != "log" {
        return;
    }
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Log>();
    if g.get_tab() != 0 {
        return;
    }
    if g.get_paused() {
        c.log.unseen += n;
        g.set_unseen(c.log.unseen as i32);
        g.set_total(c.model.log.len() as i32);
        return;
    }
    if !prepend(c, &g, n) {
        refresh(c);
    }
}

/// Live events: put the `n` newest lines on top of the shown list and drop
/// the ones the log no longer keeps, without rebuilding the whole list (a
/// burst of events used to clone and redraw up to 1000 rows each time).
/// `false`: the list must be built anew.
fn prepend(c: &mut Ctx, g: &Log, n: usize) -> bool {
    let rows = g.get_rows();
    let Some(list) = rows.as_any().downcast_ref::<VecModel<LogRow>>() else { return false };
    if list.row_count() != c.log.shown.len() || n >= c.model.log.len() {
        return false;
    }
    let show = [g.get_show_info(), g.get_show_warning(), g.get_show_critical()];
    let q = g.get_query().trim().to_lowercase();
    let fits = |l: &LogLine| show[level_class(&l.level) as usize] && (q.is_empty() || l.text.to_lowercase().contains(&q));
    let new: Vec<LogLine> = c.model.log.iter().take(n).filter(|l| fits(l)).cloned().collect();
    for (i, l) in new.iter().enumerate() {
        list.insert(i, log_row(l));
    }
    c.log.shown.splice(0..0, new);
    // the oldest kept line that passes the filter must close the list; at
    // most `n` lines fell off the end of the log
    let oldest = c.model.log.iter().rev().find(|l| fits(l));
    for _ in 0..n {
        if c.log.shown.is_empty() || c.log.shown.last() == oldest {
            break;
        }
        c.log.shown.pop();
        list.remove(list.row_count() - 1);
    }
    g.set_total(c.model.log.len() as i32);
    true
}

fn log_row(l: &LogLine) -> LogRow {
    LogRow { at: SharedString::from(l.at.as_str()), level: SharedString::from(l.level.as_str()), text: SharedString::from(l.text.as_str()) }
}

fn level_class(level: &str) -> u8 {
    match level {
        "critical" | "error" => 2,
        "warning" => 1,
        _ => 0,
    }
}

pub fn refresh(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Log>();
    if g.get_tab() == 4 {
        show_night(c, &g);
        return;
    }
    if g.get_tab() == 3 {
        g.set_can_set_approvals(c.channel_config.is_some());
        g.set_approvals(c.channel_config.as_ref().and_then(|v| v["approvals"].as_bool()).unwrap_or(false));
        let q = g.get_query().trim().to_lowercase();
        let rows: Vec<ProposalRow> = c
            .log
            .proposals
            .iter()
            .filter(|p| q.is_empty() || format!("{} {}", p.who, p.action).to_lowercase().contains(&q))
            .map(proposal_row)
            .collect();
        g.set_proposals(vec_model(rows));
        g.set_total(c.log.proposals.len() as i32);
        return;
    }
    if g.get_tab() == 2 {
        let q = g.get_query().trim().to_lowercase();
        let rows: Vec<JournalRow> = c.log.journal.iter().filter(|e| journal_matches(e, &q)).map(journal_row).collect();
        g.set_journal(vec_model(rows));
        g.set_total(c.log.journal.len() as i32);
        return;
    }
    let show = [g.get_show_info(), g.get_show_warning(), g.get_show_critical()];
    let q = g.get_query().trim().to_lowercase();
    let source: Vec<LogLine> = if g.get_tab() == 1 { c.log.server.clone() } else { c.model.log.iter().cloned().collect() };
    let total = source.len();
    c.log.shown = source
        .into_iter()
        .filter(|l| show[level_class(&l.level) as usize])
        .filter(|l| q.is_empty() || l.text.to_lowercase().contains(&q))
        .collect();
    let rows: Vec<LogRow> = c.log.shown.iter().map(log_row).collect();
    g.set_rows(vec_model(rows));
    g.set_total(total as i32);
    g.set_unseen(c.log.unseen as i32);
}

/// `2026-10-21T18:18:41.384324Z  INFO target: message fields` → local time,
/// level, `target: message`.
fn parse_server_line(line: &str) -> LogLine {
    let mut parts = line.splitn(2, ' ');
    let stamp = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim_start();
    let Ok(t) = stamp.parse::<DateTime<Utc>>() else {
        return LogLine { at: String::new(), level: "info".into(), text: line.to_string() };
    };
    let (lvl, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let level = match lvl {
        "ERROR" => "critical",
        "WARN" => "warning",
        _ => "info",
    };
    LogLine { at: t.with_timezone(&Local).format("%H:%M:%S").to_string(), level: level.into(), text: text.trim_start().to_string() }
}

fn journal_matches(e: &Entry, q: &str) -> bool {
    q.is_empty() || [&e.who, &e.action, &e.detail].iter().any(|t| t.to_lowercase().contains(q))
}

fn kind_name(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Action => "action",
        EntryKind::Undo => "undo",
        EntryKind::Note => "note",
    }
}

fn journal_row(e: &Entry) -> JournalRow {
    let today = Local::now().date_naive();
    let at = if e.at.date() == today { e.at.format("%H:%M:%S").to_string() } else { e.at.format("%d.%m %H:%M").to_string() };
    JournalRow {
        id: e.id.to_string().into(),
        at: at.into(),
        who: e.who.as_str().into(),
        kind: kind_name(e.kind).into(),
        action: e.action.as_str().into(),
        detail: e.detail.as_str().into(),
        can_undo: !e.files.is_empty(),
    }
}

fn load_journal(c: &mut Ctx) {
    let ch = c.model.ch();
    let Some(ui) = c.window() else { return };
    if ch.is_empty() {
        c.log.journal.clear();
        refresh(c);
        return;
    }
    ui.global::<Log>().set_loading(true);
    c.worker.spawn(move |api| {
        let r: Result<Vec<Entry>, String> = api.get(&format!("/channels/{ch}/journal?limit=1000"));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            match r {
                Ok(list) => c.log.journal = list,
                Err(e) => {
                    c.log.journal.clear();
                    c.toast(format!("Журнал канала недоступен: {}", crate::ru::server(&e)), true);
                }
            }
            if let Some(ui) = c.window() {
                ui.global::<Log>().set_loading(false);
            }
            refresh(c);
        })))
    });
}

/// Another channel was picked: the journal tabs follow (and the count of
/// proposals on the tab's title).
pub fn channel_changed(c: &mut Ctx) {
    let tab = c.window().map(|ui| ui.global::<Log>().get_tab()).unwrap_or_default();
    if c.section() == "log" && tab == 2 {
        load_journal(c);
    }
    if c.section() == "log" && tab == 4 {
        load_night(c);
    }
    load_proposals(c);
}

fn short_time(t: lvx_core::WallTime) -> String {
    if t.date() == Local::now().date_naive() { t.format("%H:%M:%S").to_string() } else { t.format("%d.%m %H:%M").to_string() }
}

fn proposal_row(p: &Proposal) -> ProposalRow {
    let verb = match p.status {
        Status::Pending => "",
        Status::Approved => "одобрил(а)",
        Status::Rejected => "отклонил(а)",
        Status::Withdrawn => "отозвал(а)",
    };
    let mut decided = format!("{} {verb}", p.decided_by);
    if let Some(at) = p.decided_at {
        decided += &format!(" · {}", short_time(at));
    }
    if !p.note.is_empty() {
        decided += &format!(" · «{}»", p.note);
    }
    ProposalRow {
        id: p.id.to_string().into(),
        at: short_time(p.at).into(),
        who: p.who.as_str().into(),
        action: p.action.as_str().into(),
        status: match p.status {
            Status::Pending => "pending",
            Status::Approved => "approved",
            Status::Rejected => "rejected",
            Status::Withdrawn => "withdrawn",
        }
        .into(),
        decided: decided.trim().into(),
    }
}

fn load_proposals(c: &mut Ctx) {
    let ch = c.model.ch();
    if ch.is_empty() {
        return;
    }
    c.worker.spawn(move |api| {
        let r: Result<Vec<Proposal>, String> = api.get(&format!("/channels/{ch}/proposals"));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            // an older server has no proposals: nothing to show
            c.log.proposals = r.unwrap_or_default();
            if let Some(ui) = c.window() {
                let pending = c.log.proposals.iter().filter(|p| p.status == Status::Pending).count();
                ui.global::<Log>().set_pending(pending as i32);
                ui.global::<Log>().set_loading(false);
            }
            refresh(c);
        })))
    });
}

fn set_approvals(c: &mut Ctx, on: bool) {
    let Some(mut cfg) = c.channel_config.clone() else { return };
    let Some(obj) = cfg.as_object_mut() else { return };
    obj.insert("approvals".into(), serde_json::Value::Bool(on));
    c.channel_config = Some(cfg.clone());
    c.save_doc("/config", cfg, if on { "Одобрение правок включено" } else { "Одобрение правок выключено" });
}

fn decide(c: &mut Ctx, r: ProposalRow, what: &'static str) {
    let ch = c.model.ch();
    let Some(ui) = c.window() else { return };
    let note = ui.global::<Log>().get_note().trim().to_string();
    if ch.is_empty() {
        return;
    }
    let id = r.id.to_string();
    let run = move |c: &mut Ctx| {
        c.worker.spawn(move |api| {
            let r = api.post(&format!("/channels/{ch}/proposals/{id}/{what}"), &serde_json::json!({ "note": note }));
            Ok(Msg::Apply(Box::new(move |c: &mut Ctx| match r {
                Ok(_) => {
                    c.toast(
                        match what {
                            "approve" => "Одобрено: изменение применено",
                            "reject" => "Отклонено",
                            _ => "Предложение отозвано",
                        },
                        false,
                    );
                    if let Some(ui) = c.window() {
                        ui.global::<Log>().set_note("".into());
                    }
                    if what == "approve" {
                        c.load_all();
                    }
                    load_proposals(c);
                }
                Err(e) => c.toast(crate::ru::server(&e), true),
            })))
        });
    };
    if what == "approve" {
        let text = format!(
            "«{}» от {} ({}) будет применено сейчас от вашего имени. Если с тех пор этот документ меняли, предложение заменит те правки.",
            r.action, r.who, r.at
        );
        c.confirm("Одобрить изменение?", &text, "Одобрить", run);
    } else {
        run(c);
    }
}

fn add_note(c: &mut Ctx, handover: bool) {
    let Some(ui) = c.window() else { return };
    let text = ui.global::<Log>().get_note().trim().to_string();
    let ch = c.model.ch();
    if (text.is_empty() && !handover) || ch.is_empty() {
        return;
    }
    c.worker.spawn(move |api| {
        let r = api.post(&format!("/channels/{ch}/journal/note"), &serde_json::json!({ "text": text, "handover": handover }));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| match r {
            Ok(_) => {
                if handover {
                    c.toast("Смена сдана: итог записан в журнал", false);
                }
                if let Some(ui) = c.window() {
                    ui.global::<Log>().set_note("".into());
                }
                load_journal(c);
            }
            Err(e) => c.toast(crate::ru::server(&e), true),
        })))
    });
}

fn undo(c: &mut Ctx, r: JournalRow) {
    let ch = c.model.ch();
    if ch.is_empty() {
        return;
    }
    let id = r.id.to_string();
    let text = format!(
        "Файлы канала вернутся к состоянию до «{}» ({}, {}). Все более поздние изменения тех же настроек тоже отменятся; несохранённые правки на экранах пропадут. Откат попадёт в журнал, его можно будет отменить.",
        r.action, r.at, r.who
    );
    c.ask("Откатить изменение?", &text, "Откатить", move |c| {
        c.worker.spawn(move |api| {
            let r = api.post(&format!("/channels/{ch}/journal/{id}/undo"), &serde_json::json!({}));
            Ok(Msg::Apply(Box::new(move |c: &mut Ctx| match r {
                Ok(_) => {
                    c.toast("Канал возвращён к прежнему состоянию", false);
                    c.load_all();
                    // the name may be the one rolled back: the channel
                    // switcher and its avatar come from the channel list
                    super::channels::reload_list(c);
                    load_journal(c);
                }
                Err(e) => c.toast(crate::ru::server(&e), true),
            })))
        });
    });
}

fn export(c: &mut Ctx) {
    let tab = c.window().map_or(0, |ui| ui.global::<Log>().get_tab());
    if tab == 2 {
        export_journal(c);
        return;
    }
    if c.log.shown.is_empty() {
        return;
    }
    let server = tab == 1;
    let name = format!("{}-{}.txt", if server { "server-log" } else { "events" }, Local::now().format("%Y%m%d-%H%M"));
    let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter("Текст", &["txt", "log"]).save_file() else { return };
    // oldest first in the file, like a regular log
    let text: String = c.log.shown.iter().rev().map(|l| format!("{}\t{}\t{}\n", l.at, l.level, l.text)).collect();
    match std::fs::write(&path, text) {
        Ok(()) => c.toast(format!("Сохранено: {}", path.display()), false),
        Err(e) => c.toast(format!("{}: {e}", path.display()), true),
    }
}

fn export_journal(c: &mut Ctx) {
    if c.log.journal.is_empty() {
        return;
    }
    let name = format!("journal-{}.txt", Local::now().format("%Y%m%d-%H%M"));
    let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter("Текст", &["txt", "log"]).save_file() else { return };
    let text: String = c
        .log
        .journal
        .iter()
        .rev()
        .map(|e| format!("{}\t{}\t{}\t{}\n", e.at.format("%Y-%m-%d %H:%M:%S"), e.who, e.action, e.detail))
        .collect();
    match std::fs::write(&path, text) {
        Ok(()) => c.toast(format!("Сохранено: {}", path.display()), false),
        Err(e) => c.toast(format!("{}: {e}", path.display()), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_lines_are_split_into_time_level_text() {
        let l = parse_server_line("2026-10-21T18:17:12.061856Z  WARN ffmpeg: packet corrupt process=encoder");
        assert_eq!(l.level, "warning");
        assert_eq!(l.text, "ffmpeg: packet corrupt process=encoder");
        assert_eq!(l.at.len(), 8);
        let l = parse_server_line("2026-10-21T18:18:41.384324Z  INFO lvx_engine: on air");
        assert_eq!((l.level.as_str(), l.text.as_str()), ("info", "lvx_engine: on air"));
        let l = parse_server_line("garbage line");
        assert_eq!((l.at.as_str(), l.text.as_str()), ("", "garbage line"));
    }
}

fn load_night(c: &mut Ctx) {
    let ch = c.model.ch();
    if ch.is_empty() {
        return;
    }
    if let Some(ui) = c.window() {
        ui.global::<Log>().set_loading(true);
    }
    c.worker.spawn(move |api| {
        let r: Result<serde_json::Value, String> = api.get(&format!("/channels/{ch}/night"));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            // an older server has no nightly check: nothing to show
            c.log.night = r.unwrap_or_default();
            if let Some(ui) = c.window() {
                ui.global::<Log>().set_loading(false);
            }
            refresh(c);
        })))
    });
}

fn night_check(c: &mut Ctx) {
    let ch = c.model.ch();
    let Some(ui) = c.window() else { return };
    if ch.is_empty() {
        return;
    }
    ui.global::<Log>().set_loading(true);
    c.worker.spawn(move |api| {
        let r: Result<serde_json::Value, String> = api.post(&format!("/channels/{ch}/night"), &serde_json::json!({}));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            if let Some(ui) = c.window() {
                ui.global::<Log>().set_loading(false);
            }
            match r {
                Ok(v) => {
                    c.toast(v["summary"].as_str().map(str::to_string).unwrap_or_else(|| night_summary(&v)), false);
                    c.log.night = v;
                    c.load_all();
                }
                Err(e) => c.toast(format!("Проверка не удалась: {e}"), true),
            }
            refresh(c);
        })))
    });
}

fn set_night(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Log>();
    let on = g.get_night_enabled();
    let at = g.get_night_time().trim().to_string();
    if chrono::NaiveTime::parse_from_str(&at, "%H:%M").is_err() {
        c.toast("Время проверки — в виде ЧЧ:ММ, например 04:30", true);
        return;
    }
    let Some(mut cfg) = c.channel_config.clone() else { return };
    let Some(obj) = cfg.as_object_mut() else { return };
    obj.insert("night".into(), serde_json::json!({ "enabled": on, "at": at }));
    c.channel_config = Some(cfg.clone());
    c.save_doc("/config", cfg, if on { "Ночная проверка включена" } else { "Ночная проверка выключена" });
}

/// The report's one line, as the server words it in its event.
fn night_summary(v: &serde_json::Value) -> String {
    let n = |k: &str| v[k].as_array().map(Vec::len).unwrap_or(0);
    let slate = v["slate_ms"].as_i64().unwrap_or(0);
    let mut parts = Vec::new();
    for (k, word) in [
        ("missing", "нет файлов"),
        ("broken", "не читаются"),
        ("short", "короче плана"),
        ("sync", "звук не в такт"),
        ("picture", "картинка не по кадру"),
        ("rights", "права истекают"),
    ] {
        if n(k) > 0 {
            parts.push(format!("{word}: {}", n(k)));
        }
    }
    if slate > 0 {
        parts.push(format!("заставка {} мин", (slate + 59_999) / 60_000));
    }
    if n("warnings") > 0 {
        parts.push(format!("предупреждений планировщика: {}", n("warnings")));
    }
    if n("config") > 0 {
        parts.push(format!("ошибок настроек: {}", n("config")));
    }
    if parts.is_empty() {
        format!(
            "Всё в порядке · {} в плане на сутки, {} файлов, перепроверено {}",
            v["items"].as_u64().unwrap_or(0),
            v["files"].as_u64().unwrap_or(0),
            v["probed"].as_u64().unwrap_or(0)
        )
    } else {
        parts.join(" · ")
    }
}

fn night_rows(v: &serde_json::Value) -> Vec<NightRow> {
    let mut out = Vec::new();
    for kind in ["missing", "broken", "short", "rights", "sync", "picture"] {
        for p in v[kind].as_array().into_iter().flatten() {
            let airs = p["airs"]
                .as_str()
                .and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok())
                .map(|t| t.format("%d.%m %H:%M").to_string())
                .unwrap_or_default();
            out.push(NightRow {
                kind: kind.into(),
                title: p["title"].as_str().filter(|t| !t.is_empty()).or(p["media"].as_str()).unwrap_or_default().into(),
                message: p["message"].as_str().unwrap_or_default().into(),
                airs: airs.into(),
            });
        }
    }
    for (kind, key) in [("config", "config"), ("warning", "warnings")] {
        for m in v[key].as_array().into_iter().flatten() {
            out.push(NightRow { kind: kind.into(), title: "".into(), message: m.as_str().unwrap_or_default().into(), airs: "".into() });
        }
    }
    out
}

fn show_night(c: &Ctx, g: &Log<'_>) {
    let v = &c.log.night;
    let night = c.channel_config.as_ref().map(|cfg| &cfg["night"]);
    g.set_can_set_night(c.channel_config.is_some());
    g.set_night_enabled(night.and_then(|n| n["enabled"].as_bool()).unwrap_or(false));
    g.set_night_time(night.and_then(|n| n["at"].as_str()).unwrap_or("04:30").into());
    let at = v["at"]
        .as_str()
        .and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok())
        .map(|t| t.format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default();
    let q = g.get_query().trim().to_lowercase();
    let rows: Vec<NightRow> =
        night_rows(v).into_iter().filter(|r| q.is_empty() || format!("{} {}", r.title, r.message).to_lowercase().contains(&q)).collect();
    let problems = ["missing", "broken", "short", "config"].iter().map(|k| v[*k].as_array().map(Vec::len).unwrap_or(0)).sum::<usize>();
    g.set_night_ok(problems == 0);
    g.set_night_summary(night_summary(v).into());
    g.set_night_at(at.into());
    g.set_total(rows.len() as i32);
    g.set_night(vec_model(rows));
}

#[cfg(test)]
mod night_tests {
    use super::*;

    #[test]
    fn report_reads_as_rows_and_a_line() {
        let v = serde_json::json!({
            "at": "2026-12-14T04:30:00", "items": 40, "files": 120, "probed": 30, "slate_ms": 120000,
            "missing": [{"media": "a", "title": "Новости", "message": "нет файла a.mp4", "airs": "2026-12-14T18:30:00"}],
            "broken": [], "short": [], "warnings": ["Пустой источник «джинглы»"], "config": [],
            "sync": [{"media": "b", "title": "Концерт", "message": "звук отстаёт от картинки на 400 мс"}]
        });
        let rows = night_rows(&v);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].airs.as_str(), "14.12 18:30");
        assert_eq!(rows[1].kind.as_str(), "sync");
        assert_eq!(rows[2].kind.as_str(), "warning");
        assert!(night_summary(&v).contains("звук не в такт: 1"));
        let line = night_summary(&v);
        assert!(line.contains("нет файлов: 1") && line.contains("заставка 2 мин"), "{line}");
        assert!(night_summary(&serde_json::json!({"items": 3})).starts_with("Всё в порядке"));
    }
}
