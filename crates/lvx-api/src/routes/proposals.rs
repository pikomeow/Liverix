//! Approvals: with `approvals` on in a channel, a change by an operator
//! (editor) is kept as a proposal instead of being applied (202 Accepted);
//! an admin (producer) approves it, which makes the same request in their
//! name, or rejects it with a reason.
//!
//! `GET /channels/{id}/proposals`, `POST /channels/{id}/proposals/{p}/approve`
//! `{"note"}`, `…/reject` `{"note"}`, `…/withdraw`.

use std::path::Path as FsPath;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tower::ServiceExt;

use lvx_core::config::Role;
use lvx_core::project::journal::{self, Entry, EntryKind};
use lvx_core::project::proposals::{self, Proposal, Status};

use super::channel;
use crate::AppState;
use crate::auth::Caller;
use crate::error::{ApiError, ApiResult};

/// Header of a request made on approval: the proposal's id.
pub const HEADER: &str = "x-liverix-proposal";
/// Largest body kept in a proposal.
const MAX_BODY: usize = 32 << 20;

fn now() -> lvx_core::WallTime {
    chrono::Local::now().naive_local()
}

fn note_entry(dir: &FsPath, who: &str, kind: EntryKind, action: String, detail: String) {
    let e = Entry { id: 0, at: now(), who: who.to_string(), kind, action, detail, files: vec![] };
    if let Err(e) = journal::record(dir, e, &Default::default()) {
        tracing::warn!("journal: {e}");
    }
}

/// Keep the request as a proposal (from the journal middleware).
pub(crate) async fn propose(_s: &AppState, id: &str, dir: &FsPath, parts: &Parts, body: Body, label: &str, who: &str) -> Response {
    let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return ApiError::bad_request("слишком большое изменение для предложения").into_response(),
    };
    let full = parts.uri.path();
    let rest = full.split_once(&format!("/channels/{id}")).map_or("", |(_, r)| r);
    // the query without a token: the approver's own is used
    let query: Vec<&str> =
        parts.uri.query().unwrap_or_default().split('&').filter(|kv| !kv.is_empty() && !kv.starts_with("token=")).collect();
    let path = if query.is_empty() { rest.to_string() } else { format!("{rest}?{}", query.join("&")) };
    let p = Proposal {
        id: 0,
        at: now(),
        who: who.to_string(),
        action: label.to_string(),
        method: parts.method.to_string(),
        path,
        body: String::from_utf8_lossy(&bytes).into_owned(),
        status: Status::Pending,
        decided_by: String::new(),
        decided_at: None,
        note: String::new(),
    };
    let dir = dir.to_path_buf();
    let r = tokio::task::spawn_blocking(move || {
        let p = proposals::add(&dir, p)?;
        note_entry(&dir, &p.who, EntryKind::Action, format!("Предложение: {}", p.action), "ждёт одобрения".into());
        Ok::<_, lvx_core::CoreError>(p)
    })
    .await;
    match r {
        Ok(Ok(p)) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({
                "proposal": p.id,
                "message": "Изменение отправлено на одобрение",
            })),
        )
            .into_response(),
        Ok(Err(e)) => ApiError::from(e).into_response(),
        Err(e) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// `GET /channels/{id}/proposals`: pending first, then the decided ones,
/// newest first. The bodies are left out.
pub async fn list(State(s): State<AppState>, c: Caller, Path(id): Path<String>) -> ApiResult<Json<Vec<Proposal>>> {
    c.require(Role::Viewer)?;
    let dir = channel(&s, &id)?.read(|d| d.dir.clone());
    let mut all = tokio::task::spawn_blocking(move || proposals::list(&dir)).await.unwrap_or_default();
    all.reverse();
    all.sort_by_key(|p| p.status != Status::Pending);
    for p in &mut all {
        p.body.clear();
    }
    Ok(Json(all))
}

#[derive(Deserialize, Default)]
pub struct DecideBody {
    #[serde(default)]
    pub note: String,
}

/// `POST …/proposals/{p}/approve`: the request is made now, by the approver.
pub async fn approve(
    State(s): State<AppState>,
    c: Caller,
    Path((id, pid)): Path<(String, i64)>,
    req: Request,
) -> ApiResult<Json<Proposal>> {
    c.require(Role::Admin)?;
    let (parts, body) = req.into_parts();
    let note =
        axum::body::to_bytes(body, 1 << 16).await.ok().and_then(|b| serde_json::from_slice::<DecideBody>(&b).ok()).unwrap_or_default().note;
    let dir = channel(&s, &id)?.read(|d| d.dir.clone());
    let p = proposals::pending(&dir, pid)?;
    let router = s.router.get().cloned().ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "router not ready"))?;
    let mut uri = format!("/api/v1/channels/{id}{}", p.path);
    if let Some(t) = parts.uri.query().and_then(|q| q.split('&').find(|kv| kv.starts_with("token="))) {
        uri.push(if uri.contains('?') { '&' } else { '?' });
        uri.push_str(t);
    }
    let mut r = axum::http::Request::builder().method(p.method.as_str()).uri(&uri).header("content-type", "application/json");
    for h in [axum::http::header::AUTHORIZATION, axum::http::header::COOKIE] {
        if let Some(v) = parts.headers.get(&h) {
            r = r.header(h, v.clone());
        }
    }
    r = r.header(HEADER, HeaderValue::from(pid));
    let mut req = r.body(Body::from(p.body.clone())).map_err(|e| ApiError::bad_request(e.to_string()))?;
    // the caller's address: the same checks as for the approver
    if let Some(ci) = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>() {
        req.extensions_mut().insert(*ci);
    }
    let resp = router.oneshot(req).await.unwrap_or_else(|e| match e {});
    if !resp.status().is_success() {
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap_or_default();
        let msg = serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
            .unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned());
        return Err(ApiError::new(
            if status.is_server_error() { status } else { StatusCode::BAD_REQUEST },
            format!("не применилось: {msg}"),
        ));
    }
    Ok(Json(proposals::decide(&dir, pid, Status::Approved, &c.name, note.trim(), now())?))
}

/// `POST …/proposals/{p}/reject` `{"note": "why"}`.
pub async fn reject(
    State(s): State<AppState>,
    c: Caller,
    Path((id, pid)): Path<(String, i64)>,
    Json(b): Json<DecideBody>,
) -> ApiResult<Json<Proposal>> {
    c.require(Role::Admin)?;
    let dir = channel(&s, &id)?.read(|d| d.dir.clone());
    let p = proposals::decide(&dir, pid, Status::Rejected, &c.name, b.note.trim(), now())?;
    let detail = if p.note.is_empty() { format!("от {}", p.who) } else { format!("от {}: {}", p.who, p.note) };
    note_entry(&dir, &c.name, EntryKind::Action, format!("Отклонено: {}", p.action), detail);
    Ok(Json(p))
}

/// `POST …/proposals/{p}/withdraw`: by its author (or an admin).
pub async fn withdraw(State(s): State<AppState>, c: Caller, Path((id, pid)): Path<(String, i64)>) -> ApiResult<Json<Proposal>> {
    c.require(Role::Operator)?;
    let dir = channel(&s, &id)?.read(|d| d.dir.clone());
    let p = proposals::pending(&dir, pid)?;
    if p.who != c.name && c.role < Role::Admin {
        return Err(ApiError::forbidden("отозвать может только автор"));
    }
    let p = proposals::decide(&dir, pid, Status::Withdrawn, &c.name, "", now())?;
    note_entry(&dir, &c.name, EntryKind::Action, format!("Отозвано: {}", p.action), String::new());
    Ok(Json(p))
}
