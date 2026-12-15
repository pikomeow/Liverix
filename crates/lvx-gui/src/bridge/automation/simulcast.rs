//! Premieres shown on several channels at once: the other channels, the
//! premieres they send here, where this channel's premieres go.

use std::cell::RefCell;

use chrono::NaiveDateTime;
use slint::SharedString;

use super::editor::{DRAFT, Draft, named, show_editor};
use super::refresh;
use crate::bridge::{Ctx, vec_model};
use crate::shell::SimRow;

/// `GET /channels/{id}/simulcast`: the other channels, premieres they send
/// here, where this channel's premieres go.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct Simulcast {
    pub(super) channels: Vec<Other>,
    pub(super) incoming: Vec<Incoming>,
    pub(super) outgoing: Vec<Outgoing>,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub(super) struct Other {
    pub(super) id: String,
    pub(super) name: String,
    #[serde(deserialize_with = "elements")]
    pub(super) elements: Vec<(String, String)>,
}

pub(super) fn elements<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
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
pub(super) struct Incoming {
    pub(super) origin: String,
    #[serde(default)]
    pub(super) origin_name: String,
    pub(super) title: String,
    pub(super) at: NaiveDateTime,
    pub(super) media: String,
    pub(super) enabled: bool,
    pub(super) interrupt: bool,
    pub(super) media_found: bool,
    pub(super) countdown_element: Option<String>,
    pub(super) countdown_min: u32,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub(super) struct Outgoing {
    pub(super) id: String,
    pub(super) targets: Vec<Target>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub(super) struct Target {
    pub(super) channel: String,
    pub(super) found: bool,
    pub(super) media_found: bool,
}

thread_local! {
    pub(super) static SIM: RefCell<Simulcast> = RefCell::new(Simulcast::default());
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

pub(super) fn channel_name(id: &str) -> String {
    SIM.with(|s| s.borrow().channels.iter().find(|o| o.id == id && !o.name.is_empty()).map(|o| o.name.clone()))
        .unwrap_or_else(|| id.to_string())
}

/// The channels a premiere may go to: the other channels of the project,
/// then those it names that the project no longer has.
pub(super) fn sim_channels(chosen: &[String]) -> Vec<Other> {
    let mut v = SIM.with(|s| s.borrow().channels.clone());
    for c in chosen {
        if !v.iter().any(|o| o.id == *c) {
            v.push(Other { id: c.clone(), name: format!("{c} — нет такого канала"), elements: Vec::new() });
        }
    }
    v
}

pub(super) fn sim_rows(d: &Draft) -> Vec<SimRow> {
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
pub(super) fn target_problems(id: &str) -> Vec<String> {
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
