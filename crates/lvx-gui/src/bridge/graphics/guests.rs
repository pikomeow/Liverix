//! Guests of the channel: the "Гости" dialog (list, fields, photo, CSV
//! import), putting a guest into the selected plate of the design, and
//! into a plate on air from «Эфир» → «Графика». The list is saved on the
//! server as it is edited.

use std::cell::RefCell;
use std::time::Duration;

use serde_json::json;
use slint::{ComponentHandle, Model, SharedString};

use lvx_core::graphics::{Element, ElementKind, Guest, new_guest_id, parse_csv};

use super::{mutate, refresh, s, vec_model, with};
use crate::bridge::Ctx;
use crate::net::Msg;
use crate::shell::{AppWindow, Gfx, GuestField};

#[derive(Default)]
struct Ui {
    /// Guest open in the dialog.
    sel: Option<usize>,
    /// Pending save (the latest edit wins).
    save_ticket: u64,
}

thread_local! {
    static UI: RefCell<Ui> = RefCell::default();
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Gfx>();
    g.on_guests_show(|| {
        with(|c| {
            if let Some(ui) = c.window() {
                ui.global::<Gfx>().set_guest_error("".into());
                ui.global::<Gfx>().set_guests_open(true);
            }
            let sel = UI.with(|u| u.borrow().sel).filter(|i| *i < c.model.guests.len());
            select(c, sel.or((!c.model.guests.is_empty()).then_some(0)));
        })
    });
    g.on_guest_pick(|i| with(move |c| pick(c, i)));
    g.on_guest_select(|i| with(move |c| select(c, usize::try_from(i).ok())));
    g.on_guest_add(|| {
        with(|c| {
            let id = new_guest_id(&c.model.guests);
            let fields = known_fields(c).into_iter().map(|f| (f, String::new())).collect();
            c.model.guests.push(Guest { id, fields, photo: None });
            let i = c.model.guests.len() - 1;
            show(c);
            select(c, Some(i));
            save(c);
        })
    });
    g.on_guest_remove(|| {
        with(|c| {
            let Some(i) = UI.with(|u| u.borrow().sel).filter(|i| *i < c.model.guests.len()) else { return };
            c.model.guests.remove(i);
            show(c);
            select(c, (!c.model.guests.is_empty()).then(|| i.min(c.model.guests.len() - 1)));
            save(c);
        })
    });
    g.on_guest_field_edited(|i, text| {
        with(move |c| {
            let Some(ui) = c.window() else { return };
            let g = ui.global::<Gfx>();
            let Some(name) = g.get_guest_fields().row_data(i.max(0) as usize).map(|f| f.name.to_string()) else { return };
            let Some(guest) = current(c) else { return };
            guest.fields.insert(name, text.to_string());
            // only the list's title: the fields keep their focus
            names(c);
            save(c);
        })
    });
    g.on_guest_field_add(|name| {
        with(move |c| {
            let name = name.trim().to_string();
            let Some(guest) = current(c) else { return };
            if name.is_empty() || guest.field(&name).is_some() {
                return;
            }
            guest.fields.insert(name, String::new());
            let sel = UI.with(|u| u.borrow().sel);
            select(c, sel);
            save(c);
        })
    });
    g.on_guest_photo_pick(|| with(pick_photo));
    g.on_guest_photo_clear(|| {
        with(|c| {
            if let Some(guest) = current(c) {
                guest.photo = None;
            }
            let sel = UI.with(|u| u.borrow().sel);
            select(c, sel);
            save(c);
        })
    });
    g.on_guest_import(|| with(import));
}

/// The guest list arrived from the server.
pub fn loaded(c: &mut Ctx, guests: Vec<Guest>) {
    c.model.guests = guests;
    show(c);
    let sel = UI.with(|u| u.borrow().sel).filter(|i| *i < c.model.guests.len());
    select(c, sel);
    crate::bridge::air::status_changed(c);
}

/// Index of the guest `el` shows (-1: none).
pub fn shown_in(c: &Ctx, el: &Element) -> i32 {
    c.model.guests.iter().position(|g| g.shown_in(el)).map_or(-1, |i| i as i32)
}

/// Lists and the selected plate's guest (also after the selection or the
/// draft changed).
pub fn show(c: &mut Ctx) {
    names(c);
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    let plate = c.gfx.selected.and_then(|i| c.gfx.draft.as_ref()?.elements.get(i)).filter(|e| matches!(e.kind, ElementKind::Plate { .. }));
    g.set_plate_guest(plate.map_or(-1, |e| shown_in(c, e)));
    g.set_guest_plate(s(plate.map(|e| if e.name.trim().is_empty() { e.id.clone() } else { e.name.clone() }).unwrap_or_default()));
}

fn names(c: &Ctx) {
    let Some(ui) = c.window() else { return };
    let list: Vec<SharedString> = c.model.guests.iter().map(|g| s(g.title())).collect();
    let g = ui.global::<Gfx>();
    let model = g.get_guest_names();
    if model.row_count() == list.len() {
        for (i, n) in list.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&n) {
                model.set_row_data(i, n);
            }
        }
    } else {
        g.set_guest_names(vec_model(list.clone()));
        ui.global::<crate::shell::Air>().set_guest_names(vec_model(list));
    }
}

fn current(c: &mut Ctx) -> Option<&mut Guest> {
    let i = UI.with(|u| u.borrow().sel)?;
    c.model.guests.get_mut(i)
}

/// Line names of the design's plates (the selected plate's first).
fn known_fields(c: &Ctx) -> Vec<String> {
    let cfg = c.gfx.draft.as_ref().unwrap_or(&c.model.graphics);
    let first = c.gfx.selected.and_then(|i| cfg.elements.get(i));
    let mut out: Vec<String> = Vec::new();
    for e in first.into_iter().chain(cfg.elements.iter()) {
        if let ElementKind::Plate { fields, .. } = &e.kind {
            for f in fields {
                let l = f.label.trim();
                if !l.is_empty() && !out.iter().any(|x| x.to_lowercase() == l.to_lowercase()) {
                    out.push(l.to_string());
                }
            }
        }
    }
    out
}

/// Open guest `i` in the dialog: the design's line names, then its own.
fn select(c: &mut Ctx, i: Option<usize>) {
    let i = i.filter(|i| *i < c.model.guests.len());
    UI.with(|u| u.borrow_mut().sel = i);
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    g.set_guest_sel(i.map_or(-1, |i| i as i32));
    let Some(guest) = i.and_then(|i| c.model.guests.get(i)) else {
        g.set_guest_fields(vec_model(Vec::new()));
        g.set_guest_photo("".into());
        return;
    };
    let mut rows: Vec<GuestField> =
        known_fields(c).into_iter().map(|n| GuestField { value: s(guest.field(&n).unwrap_or_default()), name: s(n) }).collect();
    for (k, v) in &guest.fields {
        if !rows.iter().any(|r| r.name.to_lowercase() == k.to_lowercase()) {
            rows.push(GuestField { name: s(k.clone()), value: s(v.clone()) });
        }
    }
    g.set_guest_fields(vec_model(rows));
    g.set_guest_photo(s(guest.photo.clone().unwrap_or_default()));
}

/// Save the list a moment after the last edit.
fn save(c: &mut Ctx) {
    let ticket = UI.with(|u| {
        let mut u = u.borrow_mut();
        u.save_ticket += 1;
        u.save_ticket
    });
    let _ = c;
    slint::Timer::single_shot(Duration::from_millis(500), move || {
        with(move |c| {
            if UI.with(|u| u.borrow().save_ticket) != ticket {
                return;
            }
            let ch = c.model.ch();
            if ch.is_empty() {
                return;
            }
            let list = c.model.guests.clone();
            c.worker.spawn(move |api| {
                let r = api.put(&format!("/channels/{ch}/guests"), &list);
                Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
                    if let Some(ui) = c.window() {
                        let g = ui.global::<Gfx>();
                        g.set_guest_error(s(r.err().map(|e| format!("Гости не сохранились: {e}")).unwrap_or_default()));
                    }
                })))
            });
        })
    });
}

fn pick_photo(c: &mut Ctx) {
    let Some(path) = rfd::FileDialog::new().set_title("Фото гостя").add_filter("Изображения", &["png", "jpg", "jpeg", "webp"]).pick_file()
    else {
        return;
    };
    super::use_file(c, path, crate::net::upload::Kind::Asset, |c, path| {
        if let Some(guest) = current(c) {
            guest.photo = Some(path);
        }
        let sel = UI.with(|u| u.borrow().sel);
        select(c, sel);
        save(c);
    });
}

fn import(c: &mut Ctx) {
    let Some(path) = rfd::FileDialog::new().set_title("Гости из CSV").add_filter("CSV", &["csv", "txt"]).pick_file() else {
        return;
    };
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    let text = match std::fs::read(&path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => {
            g.set_guest_error(s(format!("Файл не читается: {e}")));
            return;
        }
    };
    match parse_csv(&text, &c.model.guests) {
        Ok(new) => {
            let first = c.model.guests.len();
            let n = new.len();
            c.model.guests.extend(new);
            g.set_guest_error("".into());
            show(c);
            select(c, Some(first));
            save(c);
            c.toast(format!("Добавлено гостей: {n}"), false);
        }
        Err(e) => g.set_guest_error(s(format!("CSV: {e}"))),
    }
}

/// Guest `i` into the selected plate of the design.
fn pick(c: &mut Ctx, i: i32) {
    let Some(guest) = usize::try_from(i).ok().and_then(|i| c.model.guests.get(i)).cloned() else { return };
    let Some(sel) = c.gfx.selected else { return };
    let fits = c.gfx.draft.as_ref().and_then(|d| d.elements.get(sel)).is_some_and(|e| guest.clone().apply(&mut e.clone()));
    if !fits {
        if let Some(ui) = c.window() {
            ui.global::<Gfx>().set_guest_error(s("У плашки нет строк с названиями полей гостя"));
        }
        c.toast("У плашки нет строк с названиями полей гостя («Имя», «Должность»…)", true);
        show(c);
        return;
    }
    mutate(c, None, |cfg| {
        if let Some(e) = cfg.elements.get_mut(sel) {
            guest.apply(e);
        }
    });
    refresh(c);
}

/// Guest `i` into plate `id` on air (the saved graphics change).
pub fn apply_on_air(c: &mut Ctx, id: String, i: i32) {
    let Some(guest) = usize::try_from(i).ok().and_then(|i| c.model.guests.get(i)).map(|g| g.id.clone()) else { return };
    let ch = c.model.ch();
    if ch.is_empty() {
        return;
    }
    c.worker.spawn(move |api| {
        let r = api.post(&format!("/channels/{ch}/guests/{guest}/apply"), &json!({ "element": id }));
        let g = r.as_ref().ok().and_then(|_| api.get::<lvx_core::graphics::GraphicsConfig>(&format!("/channels/{ch}/graphics")).ok());
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| match (r, g) {
            (Err(e), _) => c.toast(format!("Гость не подставлен: {e}"), true),
            (Ok(_), Some(g)) => c.apply(Msg::Graphics(g)),
            (Ok(_), None) => {}
        })))
    });
}
