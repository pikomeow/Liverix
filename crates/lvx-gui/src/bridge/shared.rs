//! The project's shared media library: the access dialog (admin) and the
//! broadcast rights fields of the edit sheet.

use chrono::NaiveDate;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};

use lvx_core::media::MediaItem;
use lvx_core::media::shared::Rights;

use super::{Ctx, vec_model, with};
use crate::net::Msg;
use crate::shell::{AppWindow, Lib, SharedRow};

const ACCESS: [&str; 3] = ["none", "use", "edit"];

fn access_index(s: &str) -> i32 {
    ACCESS.iter().position(|a| *a == s).unwrap_or(0) as i32
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Lib>();
    g.on_shared_opened(|| {
        with(|c| {
            let Some(ui) = c.window() else { return };
            ui.global::<Lib>().set_shared_open(true);
            load(c);
        })
    });
    g.on_shared_set(|row, access| {
        with(move |c| {
            let Some(ui) = c.window() else { return };
            let rows = ui.global::<Lib>().get_shared_rows();
            if let Ok(i) = usize::try_from(row)
                && let Some(mut r) = rows.row_data(i)
            {
                r.access = access;
                rows.set_row_data(i, r);
            }
        })
    });
    g.on_shared_save(|| with(save));
}

/// Ask the server who has which access (also for the edit sheet's label).
pub fn load(c: &Ctx) {
    c.worker.spawn(move |api| {
        let v: Option<Value> = api.get("/shared").ok();
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            c.lib.shared = v;
            show(c);
        })))
    });
}

fn show(c: &Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Lib>();
    let Some(v) = &c.lib.shared else {
        g.set_shared_summary("Сервер не отдал настройки общей медиатеки (старая версия сервера?)".into());
        return;
    };
    let exists = v["exists"].as_bool().unwrap_or(false);
    g.set_shared_exists(exists);
    g.set_shared_summary(
        if exists {
            format!("В общей медиатеке роликов: {}.", v["items"].as_u64().unwrap_or(0))
        } else {
            "Общей медиатеки ещё нет. Выберите доступ каналов и создайте её — у каналов появится папка «Общая медиатека».".into()
        }
        .into(),
    );
    // a new library: by default every channel airs, the current one edits
    let default = if exists { access_index(v["default"].as_str().unwrap_or("none")) } else { 1 };
    g.set_shared_default(default);
    let ch = c.model.ch();
    let rows: Vec<SharedRow> = v["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let id = r["id"].as_str().unwrap_or_default();
            let access = if exists {
                access_index(r["access"].as_str().unwrap_or("none"))
            } else if id == ch {
                2
            } else {
                1
            };
            SharedRow { id: id.into(), name: r["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id).into(), access }
        })
        .collect();
    g.set_shared_rows(vec_model(rows));
    g.set_e_shared_access(access_label(c).into());
}

/// The current channel's access to the shared library, as words.
fn access_label(c: &Ctx) -> &'static str {
    let ch = c.model.ch();
    let a = c.lib.shared.as_ref().and_then(|v| {
        v["channels"].as_array()?.iter().find(|r| r["id"] == ch.as_str()).and_then(|r| r["access"].as_str().map(str::to_string))
    });
    match a.as_deref() {
        Some("edit") => "эфир и правка",
        Some("use") => "только эфир",
        _ => "",
    }
}

fn save(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Lib>();
    let default = ACCESS[g.get_shared_default().clamp(0, 2) as usize];
    let access: serde_json::Map<String, Value> =
        g.get_shared_rows().iter().map(|r| (r.id.to_string(), json!(ACCESS[r.access.clamp(0, 2) as usize]))).collect();
    let body = json!({ "default": default, "access": access });
    let created = !g.get_shared_exists();
    g.set_shared_busy(true);
    c.worker.spawn(move |api| {
        let r = api.put("/shared", &body);
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            if let Some(ui) = c.window() {
                ui.global::<Lib>().set_shared_busy(false);
            }
            match r {
                Ok(v) => {
                    c.lib.shared = Some(v);
                    show(c);
                    if let Some(ui) = c.window() {
                        ui.global::<Lib>().set_shared_open(false);
                    }
                    c.toast(
                        if created {
                            "Общая медиатека создана"
                        } else {
                            "Доступ к общей медиатеке сохранён"
                        },
                        false,
                    );
                    // the channel reloads its library with the shared part
                    c.load_all();
                }
                Err(e) => c.apply(Msg::Error(e)),
            }
        })))
    });
}

// ------------------------------------------------------------ rights

fn date_text(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%d.%m.%Y").to_string()).unwrap_or_default()
}

/// "31.12.2027", "31.12.27" or "2027-12-31"; empty: no bound.
fn parse_date(s: &str) -> Result<Option<NaiveDate>, ()> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    // "%Y" takes "27" as the year 27: two digits are this century
    ["%d.%m.%Y", "%d.%m.%y", "%Y-%m-%d"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(s, f).ok().filter(|d| chrono::Datelike::year(d) >= 1900))
        .map(Some)
        .ok_or(())
}

/// Fill the rights fields of the edit sheet.
pub fn load_edit(c: &Ctx, m: &MediaItem) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Lib>();
    let r = m.rights.clone().unwrap_or_default();
    g.set_e_rights_from(date_text(r.from).into());
    g.set_e_rights_until(date_text(r.until).into());
    g.set_e_rights_channels(r.channels.join(", ").into());
    g.set_e_rights_note(r.note.into());
    g.set_e_rights_error(Default::default());
    g.set_e_shared(m.shared);
    g.set_e_shared_access(access_label(c).into());
}

/// The rights as typed, or what is wrong with them.
pub fn read_edit(c: &Ctx) -> Result<Option<Rights>, String> {
    let Some(ui) = c.window() else { return Err(String::new()) };
    let g = ui.global::<Lib>();
    let bad = |what: &str| format!("{what}: дата в виде дд.мм.гггг");
    let from = parse_date(&g.get_e_rights_from()).map_err(|_| bad("«С»"))?;
    let until = parse_date(&g.get_e_rights_until()).map_err(|_| bad("«По»"))?;
    if let (Some(f), Some(u)) = (from, until)
        && u < f
    {
        return Err("Конец прав раньше начала".into());
    }
    let channels = if g.get_e_shared() {
        g.get_e_rights_channels().split([',', ' ', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
    } else {
        vec![]
    };
    let r = Rights { channels, from, until, note: g.get_e_rights_note().trim().to_string() };
    Ok((!r.is_empty()).then_some(r))
}

/// Chip text for a clip its rights keep off the air today ("" when allowed).
pub fn off_air(m: &MediaItem) -> String {
    let Some(r) = &m.rights else { return String::new() };
    let today = chrono::Local::now().date_naive();
    if r.allows_date(today) {
        return String::new();
    }
    match r.from {
        Some(f) if today < f => format!("Права с {}", f.format("%d.%m")),
        _ => "Права истекли".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_the_way_people_type_them() {
        let d = NaiveDate::from_ymd_opt(2027, 12, 31);
        assert_eq!(parse_date("31.12.2027"), Ok(d));
        assert_eq!(parse_date(" 31.12.27 "), Ok(d));
        assert_eq!(parse_date("2027-12-31"), Ok(d));
        assert_eq!(parse_date(""), Ok(None));
        assert!(parse_date("31/12").is_err());
    }

    #[test]
    fn clips_out_of_their_rights_are_marked() {
        let mut m = MediaItem::new("a", "a.mp4", lvx_core::media::MediaKind::Program, lvx_core::Dur(1000));
        assert_eq!(off_air(&m), "");
        m.rights = Some(Rights { until: NaiveDate::from_ymd_opt(2000, 1, 1), ..Default::default() });
        assert_eq!(off_air(&m), "Права истекли");
        m.rights = Some(Rights { from: NaiveDate::from_ymd_opt(2999, 3, 1), ..Default::default() });
        assert_eq!(off_air(&m), "Права с 01.03");
    }
}
