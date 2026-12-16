//! Guests of a channel (`guests.json` in its folder) and putting one into
//! a plate on air.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};

use lvx_core::config::Role;
use lvx_core::graphics::{GUESTS_FILE, Guest};

use super::channel;
use crate::AppState;
use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};

fn file(s: &AppState, id: &str) -> ApiResult<std::path::PathBuf> {
    Ok(channel(s, id)?.read(|d| d.dir.join(GUESTS_FILE)))
}

/// The guests of a channel kept in `path` (none when there is no file).
pub fn load(path: &std::path::Path) -> Result<Vec<Guest>, String> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// `GET /channels/{id}/guests`.
pub async fn list(State(s): State<AppState>, c: Caller, Path(id): Path<String>) -> ApiResult<Json<Vec<Guest>>> {
    c.require(Role::Viewer)?;
    let path = file(&s, &id)?;
    let v = tokio::task::spawn_blocking(move || load(&path)).await.map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(v.map_err(ApiError::bad_request)?))
}

/// `PUT /channels/{id}/guests` with the whole list.
pub async fn put(State(s): State<AppState>, c: Caller, Path(id): Path<String>, Json(v): Json<Vec<Guest>>) -> ApiResult<Json<Value>> {
    c.require(Role::Operator)?;
    let mut ids: Vec<&str> = v.iter().map(|g| g.id.as_str()).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|w| w[0] == w[1]) || ids.iter().any(|i| i.trim().is_empty()) {
        return Err(ApiError::bad_request("every guest needs an id of its own"));
    }
    let path = file(&s, &id)?;
    let text = serde_json::to_vec_pretty(&v).map_err(|e| ApiError::bad_request(e.to_string()))?;
    tokio::task::spawn_blocking(move || lvx_core::project::files::write_atomic(&path, &text))
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    Ok(Json(json!({ "ok": true, "count": v.len() })))
}

#[derive(Deserialize)]
pub struct ApplyBody {
    /// Plate element id.
    pub element: String,
}

/// `POST /channels/{id}/guests/{guest}/apply`: the guest's texts and
/// photo into a plate of the saved graphics (the plate on air changes).
pub async fn apply(
    State(s): State<AppState>,
    c: Caller,
    Path((id, guest)): Path<(String, String)>,
    headers: HeaderMap,
    Json(b): Json<ApplyBody>,
) -> ApiResult<Response> {
    c.require(Role::Operator)?;
    let path = file(&s, &id)?;
    let guests = tokio::task::spawn_blocking(move || load(&path))
        .await
        .map_err(|e| ApiError::bad_request(e.to_string()))?
        .map_err(ApiError::bad_request)?;
    let g = guests.into_iter().find(|g| g.id == guest).ok_or_else(|| ApiError::not_found(format!("guest '{guest}'")))?;
    let h = channel(&s, &id)?;
    let fits = h.read(|d| d.graphics.element(&b.element).map(|e| g.clone().apply(&mut e.clone())));
    match fits {
        None => return Err(ApiError::not_found(format!("element '{}'", b.element))),
        Some(false) => return Err(ApiError::bad_request("the plate has no lines named like the guest's fields")),
        Some(true) => {}
    }
    let (root, dir) = (s.engine.project_root.clone(), h.read(|d| d.dir.clone()));
    super::config::update_graphics(&s, &id, &headers, move |cfg| {
        if let Some(e) = cfg.elements.iter_mut().find(|e| e.id == b.element) {
            g.apply(e);
        }
        // a photo from elsewhere is copied into the project, as on saving
        lvx_engine::channel::assets::adopt_graphics(&root, &dir, cfg);
    })
    .await
}
