//! Font picker of the text style: server fonts and the channel's font
//! files, search, adding a font file (copied into the channel) and
//! downloading a Google Fonts family (by the server, into the channel).

use serde_json::{Value, json};
use slint::ComponentHandle;

use super::{props_changed, s, with};
use crate::bridge::{Ctx, vec_model};
use crate::net::Msg;
use crate::shell::{AppWindow, FontRow, GFontRow, Gfx};

/// Fonts known for the current channel (fetched when the picker opens).
#[derive(Default)]
pub struct FontList {
    system: Vec<String>,
    files: Vec<String>,
    /// Families downloaded from Google Fonts (any channel of the project).
    families: Vec<String>,
    /// Their Google names (a download is not needed again).
    google: Vec<String>,
    /// Latest Google Fonts search (older answers are dropped).
    gf_seq: u64,
}

impl FontList {
    /// `family` (a Google name) was downloaded before, in any channel.
    fn is_downloaded(&self, family: &str) -> bool {
        let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        let f = squash(family);
        self.google.iter().chain(&self.families).any(|d| squash(d) == f)
    }
}

thread_local! {
    /// Font files of the project already given to the interface.
    static SHOWN: std::cell::RefCell<std::collections::HashSet<std::path::PathBuf>> = Default::default();
}

/// Let the interface draw the project's downloaded and added fonts, so the
/// picker shows them in their own typeface (the server runs here).
fn preview_local_fonts(c: &mut Ctx) {
    let Some(root) = c.project.clone() else { return };
    let known: std::collections::HashSet<std::path::PathBuf> = SHOWN.with(|s| s.borrow().clone());
    std::thread::spawn(move || {
        let mut dirs = vec![root.join("fonts")];
        if let Ok(rd) = std::fs::read_dir(root.join("channels")) {
            dirs.extend(rd.flatten().map(|e| e.path().join("fonts")));
        }
        let mut found = Vec::new();
        for d in dirs {
            collect(&d, &mut found, 0);
        }
        let fresh: Vec<(std::path::PathBuf, Vec<u8>)> =
            found.into_iter().filter(|p| !known.contains(p)).filter_map(|p| std::fs::read(&p).ok().map(|b| (p, b))).collect();
        if fresh.is_empty() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            use slint::fontique_011::fontique;
            let mut coll = slint::fontique_011::shared_collection();
            for (p, data) in fresh {
                coll.register_fonts(fontique::Blob::new(std::sync::Arc::new(data)), None);
                SHOWN.with(|s| s.borrow_mut().insert(p));
            }
        });
    });
}

fn collect(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 4 {
                collect(&p, out, depth + 1);
            }
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(), "ttf" | "otf")) {
            out.push(p);
        }
    }
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Gfx>();
    g.on_open_fonts(|| with(open));
    g.on_font_search(|_| with(show));
    g.on_font_pick(|v| {
        with(move |c| {
            if let Some(ui) = c.window() {
                let g = ui.global::<Gfx>();
                g.set_s_font(v);
                g.set_font_open(false);
            }
            props_changed(c);
        })
    });
    g.on_font_upload(|| with(upload));
    g.on_gf_search(|| with(gf_search));
    g.on_gf_download(|f| with(move |c| gf_download(c, f.to_string())));
}

fn open(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    g.set_font_query(s(""));
    g.set_font_open(true);
    g.set_font_loading(c.gfx.fonts.system.is_empty());
    show(c);
    load(c);
}

fn load(c: &mut Ctx) {
    let ch = c.model.ch();
    c.worker.spawn(move |api| {
        let v: Value = api.get(&format!("/channels/{ch}/fonts"))?;
        let list = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let (system, files, families, google): (Vec<String>, Vec<String>, Vec<String>, Vec<String>) =
            (list("system"), list("files"), list("families"), list("google"));
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            let gf_seq = c.gfx.fonts.gf_seq;
            c.gfx.fonts = FontList { system, files, families, google, gf_seq };
            preview_local_fonts(c);
            if let Some(ui) = c.window() {
                ui.global::<Gfx>().set_font_loading(false);
            }
            show(c);
        })))
    });
}

/// File name of a stored font path, for the list.
fn file_label(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

fn show(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    let q = g.get_font_query().trim().to_lowercase();
    let hit = |name: &str| q.is_empty() || name.to_lowercase().contains(&q);
    let row = |value: &str, name: String, file: bool, note: &str| FontRow { value: s(value), name: s(name), file, note: s(note) };
    // the default first ("По умолчанию": no font in the style)
    let mut rows: Vec<FontRow> = if q.is_empty() { vec![row("", "По умолчанию".into(), false, "")] } else { Vec::new() };
    rows.extend(c.gfx.fonts.families.iter().filter(|f| hit(f)).map(|f| row(f, f.clone(), false, "Google Fonts")));
    rows.extend(c.gfx.fonts.files.iter().filter(|p| hit(&file_label(p))).map(|p| row(p, file_label(p), true, "файл канала")));
    rows.extend(c.gfx.fonts.system.iter().filter(|f| hit(f) && !c.gfx.fonts.families.contains(f)).map(|f| row(f, f.clone(), false, "")));
    g.set_font_list(vec_model(rows));
}

fn upload(c: &mut Ctx) {
    if !c.server_is_local() && !c.remote {
        c.toast("Файл шрифта можно добавить только на компьютере с сервером вещания", true);
        return;
    }
    let Some(path) = rfd::FileDialog::new().set_title("Файл шрифта").add_filter("Шрифты", &["ttf", "otf", "ttc"]).pick_file()
    else {
        return;
    };
    let added = |c: &mut Ctx, stored: String| {
        if let Some(ui) = c.window() {
            let g = ui.global::<Gfx>();
            g.set_s_font(s(stored.clone()));
            g.set_font_open(false);
        }
        c.toast(format!("Шрифт добавлен в канал: {}", file_label(&stored)), false);
        props_changed(c);
        load(c);
    };
    if c.remote {
        // stored by the server among the channel's fonts
        super::use_file(c, path, crate::net::upload::Kind::Font, added);
        return;
    }
    let ch = c.model.ch();
    let body = json!({ "path": path.to_string_lossy() });
    c.worker.spawn(move |api| {
        let r = api.post(&format!("/channels/{ch}/fonts"), &body)?;
        let stored = r["path"].as_str().unwrap_or_default().to_string();
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| added(c, stored))))
    });
}

/// Russian name of a Google Fonts category.
fn category(c: &str) -> &str {
    match c {
        "Sans Serif" => "Без засечек",
        "Serif" => "С засечками",
        "Display" => "Декоративный",
        "Handwriting" => "Рукописный",
        "Monospace" => "Моноширинный",
        other => other,
    }
}

fn gf_search(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    g.set_gf_loading(true);
    g.set_gf_error(s(""));
    c.gfx.fonts.gf_seq += 1;
    let seq = c.gfx.fonts.gf_seq;
    let q: String = g.get_gf_query().trim().chars().filter(|ch| ch.is_alphanumeric() || *ch == ' ').collect();
    let path = format!("/fonts/google?q={}&cyrillic={}", q.replace(' ', "%20"), g.get_gf_cyrillic());
    c.worker.spawn(move |api| {
        let r = api.patient(90).get::<Value>(&path);
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            if seq != c.gfx.fonts.gf_seq {
                return;
            }
            let Some(ui) = c.window() else { return };
            let g = ui.global::<Gfx>();
            g.set_gf_loading(false);
            match r {
                Ok(v) => {
                    let rows: Vec<GFontRow> = v["families"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|f| {
                                    let family = f["family"].as_str()?.to_string();
                                    let mut info = vec![category(f["category"].as_str().unwrap_or_default()).to_string()];
                                    if f["cyrillic"].as_bool() == Some(true) {
                                        info.push("кириллица".into());
                                    }
                                    let styles: Vec<&str> =
                                        [(f["bold"].as_bool() == Some(true), "жирный"), (f["italic"].as_bool() == Some(true), "курсив")]
                                            .into_iter()
                                            .filter_map(|(on, n)| on.then_some(n))
                                            .collect();
                                    if !styles.is_empty() {
                                        info.push(styles.join(", "));
                                    }
                                    let downloaded = c.gfx.fonts.is_downloaded(&family);
                                    Some(GFontRow { family: s(family), info: s(info.join(" · ")), downloaded })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if rows.is_empty() {
                        g.set_gf_error(s("Ничего не найдено"));
                    }
                    g.set_gf_list(vec_model(rows));
                }
                Err(e) => {
                    g.set_gf_list(vec_model(Vec::new()));
                    g.set_gf_error(s(format!("Не удалось получить список Google Fonts: {e}. Серверу вещания нужен доступ в интернет.")));
                }
            }
        })))
    });
}

fn gf_download(c: &mut Ctx, family: String) {
    let Some(ui) = c.window() else { return };
    ui.global::<Gfx>().set_gf_busy(s(family.clone()));
    let ch = c.model.ch();
    let body = json!({ "family": family });
    c.worker.spawn(move |api| {
        let r = api.patient(180).post(&format!("/channels/{ch}/fonts/google"), &body);
        Ok(Msg::Apply(Box::new(move |c: &mut Ctx| {
            let Some(ui) = c.window() else { return };
            let g = ui.global::<Gfx>();
            g.set_gf_busy(s(""));
            match r {
                Ok(_) => {
                    if !c.gfx.fonts.families.contains(&family) {
                        c.gfx.fonts.families.push(family.clone());
                    }
                    if !c.gfx.fonts.google.contains(&family) {
                        c.gfx.fonts.google.push(family.clone());
                    }
                    g.set_s_font(s(family.clone()));
                    g.set_font_open(false);
                    c.toast(format!("Шрифт «{family}» скачан в канал и выбран"), false);
                    props_changed(c);
                    load(c);
                }
                Err(e) => c.toast(format!("Шрифт «{family}» не скачан: {}", crate::ru::server(&e)), true),
            }
        })))
    });
}
