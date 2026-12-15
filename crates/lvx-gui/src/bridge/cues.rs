//! "Метки по таймкоду" part of the media edit sheet: events at moments of
//! the file ([`Cue`]): a mid-roll ad break, a macro, graphics, a variable,
//! a sound, a log line. A cue the sheet cannot show as one simple action
//! (several actions, an ad break with actions) is kept as it is and only
//! listed.

use std::rc::Rc;

use slint::{ComponentHandle, Model, SharedString, VecModel};

use lvx_core::Dur;
use lvx_core::automation::{Action, Cue};
use lvx_core::media::MediaItem;

use super::{Ctx, with};
use crate::shell::{AppWindow, CueRow, Lib};

/// One row being edited; `kept` holds a cue the sheet does not edit.
#[derive(Clone, Default)]
struct Edit {
    at: String,
    kind: usize,
    value: String,
    note: String,
    kept: Option<Cue>,
}

#[derive(Default)]
pub struct CueState {
    rows: Vec<Edit>,
    model: Option<Rc<VecModel<CueRow>>>,
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<Lib>();
    g.on_cue_add(|| {
        with(|c| {
            // after the last one, or at a minute
            let at = c.lib.cues.rows.iter().filter_map(|r| r.at.parse::<Dur>().ok()).map(Dur::ms).max().map_or(60_000, |m| m + 60_000);
            c.lib.cues.rows.push(Edit { at: Dur(at).to_string(), ..Default::default() });
            show(c);
        })
    });
    g.on_cue_remove(|i| {
        with(move |c| {
            if let Ok(i) = usize::try_from(i)
                && i < c.lib.cues.rows.len()
            {
                c.lib.cues.rows.remove(i);
                show(c);
            }
        })
    });
    g.on_cue_set(|i, field, value| {
        with(move |c| {
            let Some(r) = usize::try_from(i).ok().and_then(|i| c.lib.cues.rows.get_mut(i)) else { return };
            match field.as_str() {
                "at" => r.at = value.to_string(),
                "value" => r.value = value.to_string(),
                "note" => r.note = value.to_string(),
                "kind" => r.kind = value.parse().unwrap_or(0),
                _ => return,
            }
            // the row in place: a new model would take the focus away
            let row = row(r);
            if let Some(m) = &c.lib.cues.model
                && let Ok(i) = usize::try_from(i)
            {
                m.set_row_data(i, row);
            }
            errors(c);
        })
    });
}

fn from_cue(q: &Cue) -> Edit {
    let mut e = Edit { at: q.at.to_string(), note: q.note.clone(), ..Default::default() };
    let simple = match (&q.ad_break, q.actions.as_slice()) {
        (Some(b), []) => Some((0, b.clone())),
        (None, [a]) => match a {
            Action::RunMacro { id } => Some((1, id.clone())),
            Action::ShowGraphic { element } => Some((2, element.clone())),
            Action::HideGraphic { element } => Some((3, element.clone())),
            Action::SetVar { key, value } => Some((4, format!("{key}={}", value.clone().unwrap_or_default()))),
            Action::PlaySound { path, volume_db } if *volume_db == 0.0 => Some((5, path.clone())),
            Action::Log { text } => Some((6, text.clone())),
            _ => None,
        },
        _ => None,
    };
    match simple {
        Some((kind, value)) => {
            e.kind = kind;
            e.value = value;
        }
        None => e.kept = Some(q.clone()),
    }
    e
}

/// The cue of a row, or what is wrong with it.
fn to_cue(e: &Edit) -> Result<Cue, String> {
    let at: Dur = e.at.parse().map_err(|_| "Время — 12:30 или 1:02:03".to_string())?;
    if at.ms() < 0 {
        return Err("Время — от начала файла".into());
    }
    if let Some(q) = &e.kept {
        return Ok(Cue { at, note: e.note.trim().to_string(), ..q.clone() });
    }
    let v = e.value.trim().to_string();
    if v.is_empty() {
        return Err(match e.kind {
            0 => "Какой рекламный разрыв",
            1 => "Какой макрос",
            2 | 3 => "Какой элемент графики",
            4 => "Переменная: имя=значение",
            5 => "Путь к звуковому файлу",
            _ => "Текст строки",
        }
        .into());
    }
    let mut q = Cue { at, ad_break: None, actions: vec![], note: e.note.trim().to_string() };
    match e.kind {
        0 => q.ad_break = Some(v),
        1 => q.actions.push(Action::RunMacro { id: v }),
        2 => q.actions.push(Action::ShowGraphic { element: v }),
        3 => q.actions.push(Action::HideGraphic { element: v }),
        4 => {
            let (key, value) = v.split_once('=').map(|(k, x)| (k.trim(), x.trim())).unwrap_or((v.as_str(), ""));
            if key.is_empty() {
                return Err("Переменная: имя=значение".into());
            }
            q.actions.push(Action::SetVar {
                key: key.trim_matches(['{', '}']).to_string(),
                value: (!value.is_empty()).then(|| value.to_string()),
            });
        }
        5 => q.actions.push(Action::PlaySound { path: v, volume_db: 0.0 }),
        _ => q.actions.push(Action::Log { text: v }),
    }
    Ok(q)
}

fn row(e: &Edit) -> CueRow {
    CueRow {
        at: e.at.as_str().into(),
        kind: e.kind as i32,
        value: e.value.as_str().into(),
        note: e.note.as_str().into(),
        // the time is in its own field: the label without its leading time
        fixed: e
            .kept
            .as_ref()
            .map(|q| {
                let l = q.label();
                SharedString::from(l.split_once(' ').map_or(l.as_str(), |(_, r)| r))
            })
            .unwrap_or_default(),
        error: to_cue(e).err().unwrap_or_default().into(),
    }
}

fn show(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let model = Rc::new(VecModel::from(c.lib.cues.rows.iter().map(row).collect::<Vec<_>>()));
    ui.global::<Lib>().set_e_cues(model.clone().into());
    c.lib.cues.model = Some(model);
}

/// Error texts of the rows, updated in place.
fn errors(c: &Ctx) {
    let Some(m) = &c.lib.cues.model else { return };
    for (i, e) in c.lib.cues.rows.iter().enumerate() {
        if let Some(mut r) = m.row_data(i) {
            let err: SharedString = to_cue(e).err().unwrap_or_default().into();
            if r.error != err {
                r.error = err;
                m.set_row_data(i, r);
            }
        }
    }
}

/// The sheet opens for `m`.
pub fn load(c: &mut Ctx, m: &MediaItem) {
    let mut rows: Vec<&Cue> = m.cues.iter().collect();
    rows.sort_by_key(|q| q.at.ms());
    c.lib.cues.rows = rows.into_iter().map(from_cue).collect();
    show(c);
}

/// Cues of the sheet, sorted by time; `Err` names the first bad row.
pub fn read(c: &Ctx) -> Result<Vec<Cue>, String> {
    let mut out = Vec::new();
    for (i, e) in c.lib.cues.rows.iter().enumerate() {
        out.push(to_cue(e).map_err(|err| format!("Метка {}: {err}", i + 1))?);
    }
    out.sort_by_key(|q| q.at.ms());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_cues_edit_and_others_are_kept() {
        let ad = Cue { at: Dur::secs(750), ad_break: Some("mid".into()), actions: vec![], note: "середина".into() };
        let e = from_cue(&ad);
        assert_eq!((e.kind, e.value.as_str(), e.at.as_str()), (0, "mid", "00:12:30"));
        assert_eq!(to_cue(&e).unwrap(), ad);

        let var = Cue {
            at: Dur::secs(5),
            ad_break: None,
            actions: vec![Action::SetVar { key: "live".into(), value: Some("1".into()) }],
            note: String::new(),
        };
        let e = from_cue(&var);
        assert_eq!((e.kind, e.value.as_str()), (4, "live=1"));
        assert_eq!(to_cue(&e).unwrap(), var);

        let many = Cue { at: Dur::secs(9), ad_break: Some("x".into()), actions: vec![Action::Skip], note: String::new() };
        let e = from_cue(&many);
        assert!(e.kept.is_some());
        assert_eq!(to_cue(&Edit { at: "0:10".into(), ..e }).unwrap().at, Dur::secs(10));
    }

    #[test]
    fn bad_rows_say_what_is_missing() {
        assert!(to_cue(&Edit { at: "abc".into(), value: "x".into(), ..Default::default() }).unwrap_err().contains("12:30"));
        assert_eq!(to_cue(&Edit { at: "1:00".into(), kind: 1, ..Default::default() }).unwrap_err(), "Какой макрос");
        let q = to_cue(&Edit { at: "90".into(), kind: 4, value: "{ticker} = Срочно".into(), ..Default::default() }).unwrap();
        assert_eq!(q.actions, vec![Action::SetVar { key: "ticker".into(), value: Some("Срочно".into()) }]);
    }
}
