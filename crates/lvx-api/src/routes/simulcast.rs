//! Simulcast: one premiere on several channels at once, each with its own
//! graphics. The premiere lives in the automation of one channel and lists
//! the others; this route shows a channel what reaches it from the others and
//! where its own premieres go.

use axum::Json;
use axum::extract::{Path, State};
use chrono::NaiveDateTime;
use serde::Serialize;

use lvx_core::automation::Automation;
use lvx_core::config::Role;

use super::channel;
use crate::AppState;
use crate::auth::Caller;
use crate::error::ApiResult;

#[derive(Serialize)]
pub struct Element {
    pub id: String,
    pub name: String,
}

/// Another channel of the project: a possible target.
#[derive(Serialize)]
pub struct Other {
    pub id: String,
    pub name: String,
    /// Graphic elements of that channel, for its countdown.
    pub elements: Vec<Element>,
}

/// A premiere of another channel shown here too.
#[derive(Serialize)]
pub struct Incoming {
    pub origin: String,
    pub origin_name: String,
    pub id: String,
    pub title: String,
    pub at: NaiveDateTime,
    pub media: String,
    pub enabled: bool,
    pub interrupt: bool,
    /// The clip is in this channel's library.
    pub media_found: bool,
    /// The countdown element here (`None`: no countdown on this channel).
    pub countdown_element: Option<String>,
    pub countdown_min: u32,
}

/// One target of a premiere of this channel.
#[derive(Serialize)]
pub struct Target {
    pub channel: String,
    /// The channel exists in the project.
    pub found: bool,
    pub media_found: bool,
    pub countdown_element: Option<String>,
}

#[derive(Serialize)]
pub struct Outgoing {
    pub id: String,
    pub targets: Vec<Target>,
}

#[derive(Serialize)]
pub struct Simulcast {
    pub channels: Vec<Other>,
    pub incoming: Vec<Incoming>,
    pub outgoing: Vec<Outgoing>,
}

pub async fn get(State(s): State<AppState>, c: Caller, Path(id): Path<String>) -> ApiResult<Json<Simulcast>> {
    c.require(Role::Viewer)?;
    let me = channel(&s, &id)?;
    struct Ch {
        id: String,
        name: String,
        elements: Vec<Element>,
        automation: Automation,
        media: std::collections::HashSet<String>,
    }
    let all: Vec<Ch> = s
        .engine
        .channels()
        .iter()
        .map(|h| {
            h.read(|d| Ch {
                id: h.id().to_string(),
                name: d.config.name.clone(),
                elements: d.graphics.elements.iter().map(|e| Element { id: e.id.clone(), name: e.name.clone() }).collect(),
                automation: d.automation.clone(),
                media: d.library.items.iter().map(|m| m.id.clone()).collect(),
            })
        })
        .collect();
    let others: Vec<(String, Automation)> = all.iter().filter(|o| o.id != id).map(|o| (o.id.clone(), o.automation.clone())).collect();
    let here = all.iter().find(|o| o.id == id);
    let has_media = |ch: Option<&Ch>, m: &str| ch.is_some_and(|c| c.media.contains(m));
    let has_element = |ch: Option<&Ch>, e: &str| ch.is_some_and(|c| c.elements.iter().any(|x| x.id == e));

    let incoming = Automation::incoming(&id, &others)
        .filter(|s| c.sees(s.origin.unwrap_or_default()))
        .map(|s| {
            let origin = s.origin.unwrap_or_default();
            let p = s.premiere;
            Incoming {
                origin: origin.to_string(),
                origin_name: all.iter().find(|o| o.id == origin).map(|o| o.name.clone()).unwrap_or_default(),
                id: p.id.clone(),
                title: p.title.clone(),
                at: p.at,
                media: p.media.clone(),
                enabled: p.enabled,
                interrupt: p.interrupt,
                media_found: has_media(here, &p.media),
                countdown_element: s.countdown_element(&id, |e| has_element(here, e)),
                countdown_min: p.countdown_min,
            }
        })
        .collect();

    let own = me.read(|d| d.automation.clone());
    let outgoing = own
        .premieres_for(&id, &[])
        .filter(|s| !s.premiere.channels.is_empty())
        .map(|s| Outgoing {
            id: s.premiere.id.clone(),
            targets: s
                .premiere
                .channels
                .iter()
                .map(|t| {
                    let ch = all.iter().find(|o| o.id == *t);
                    let as_there = lvx_core::automation::Showing { origin: Some(&id), premiere: s.premiere };
                    Target {
                        channel: t.clone(),
                        found: ch.is_some(),
                        media_found: has_media(ch, &s.premiere.media),
                        countdown_element: as_there.countdown_element(t, |e| has_element(ch, e)),
                    }
                })
                .collect(),
        })
        .collect();

    let channels = all
        .into_iter()
        .filter(|o| o.id != id && c.sees(&o.id))
        .map(|o| Other { id: o.id, name: o.name, elements: o.elements })
        .collect();
    Ok(Json(Simulcast { channels, incoming, outgoing }))
}
