//! The project's shared media library: which channels see it and may change
//! it. Its clips themselves go through each channel's `/media` (they sit in
//! the «Общая медиатека» folder there).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use lvx_core::config::Role;
use lvx_core::media::shared::{self, Access, SharedLibrary};
use lvx_engine::channel::Command;

use crate::AppState;
use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};

#[derive(Serialize)]
pub struct ChannelAccess {
    pub id: String,
    pub name: String,
    pub access: Access,
}

#[derive(Serialize)]
pub struct SharedInfo {
    /// The library file is there.
    pub exists: bool,
    pub folder: &'static str,
    pub items: usize,
    pub default: Access,
    pub access: BTreeMap<String, Access>,
    /// Every channel the caller sees, with its effective access.
    pub channels: Vec<ChannelAccess>,
}

fn info(s: &AppState, c: &Caller) -> ApiResult<SharedInfo> {
    let p = shared::path(&s.engine.project_root);
    let exists = p.is_file();
    let lib = if exists { SharedLibrary::load(&p)? } else { SharedLibrary::default() };
    let channels = s
        .engine
        .channels()
        .iter()
        .filter(|h| c.sees(h.id()))
        .map(|h| ChannelAccess {
            id: h.id().to_string(),
            name: h.read(|d| d.config.name.clone()),
            access: if exists { lib.access(h.id()) } else { Access::None },
        })
        .collect();
    Ok(SharedInfo { exists, folder: shared::FOLDER, items: lib.items.len(), default: lib.default, access: lib.access, channels })
}

pub async fn get(State(s): State<AppState>, c: Caller) -> ApiResult<Json<SharedInfo>> {
    c.require(Role::Viewer)?;
    Ok(Json(info(&s, &c)?))
}

#[derive(Deserialize)]
pub struct Put {
    pub default: Access,
    #[serde(default)]
    pub access: BTreeMap<String, Access>,
}

/// Create the shared library or change who has access (admin).
pub async fn put(State(s): State<AppState>, c: Caller, Json(v): Json<Put>) -> ApiResult<Json<SharedInfo>> {
    c.require(Role::Admin)?;
    let known: Vec<String> = s.engine.channels().iter().map(|h| h.id().to_string()).collect();
    if let Some(bad) = v.access.keys().find(|k| !known.contains(k)) {
        return Err(ApiError::bad_request(format!("нет канала «{bad}»")));
    }
    let p = shared::path(&s.engine.project_root);
    let mut lib = SharedLibrary::load(&p)?;
    lib.default = v.default;
    // a channel set like the default needs no line of its own
    lib.access = v.access.into_iter().filter(|(_, a)| *a != v.default).collect();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| ApiError::new(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    lib.save(&p)?;
    // reload now rather than at the next look at the file
    for h in s.engine.channels() {
        let _ = h.send(Command::Reload).await;
    }
    Ok(Json(info(&s, &c)?))
}
