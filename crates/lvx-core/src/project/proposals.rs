//! Proposed changes waiting for approval: with `approvals` on in a channel,
//! a change made by an operator (editor) is not applied but kept here as
//! the request it was; a producer (admin) approves it (the request is then
//! made in their name) or rejects it with a reason.
//!
//! Kept in `.journal/proposals.json` of the channel directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files;
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Pending,
    Approved,
    Rejected,
    /// Withdrawn by its author.
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: i64,
    pub at: crate::WallTime,
    pub who: String,
    /// What it changes, for people ("Расписание").
    pub action: String,
    /// The request to make on approval: method and path inside the channel
    /// (`PUT`, `/schedules`), JSON body.
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub status: Status,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub decided_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<crate::WallTime>,
    /// Reason of a rejection, or the producer's remark.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Decided proposals older than this are forgotten.
pub const KEEP_DAYS: i64 = 30;

fn path(dir: &Path) -> PathBuf {
    dir.join(super::journal::DIR).join("proposals.json")
}

/// All proposals, oldest first.
pub fn list(dir: &Path) -> Vec<Proposal> {
    files::read_json_or_default(&path(dir)).unwrap_or_default()
}

fn save(dir: &Path, all: &[Proposal]) -> Result<()> {
    let p = path(dir);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
    }
    files::write_json(&p, &all)
}

/// Keep a new proposal (its `id` is assigned here).
pub fn add(dir: &Path, mut p: Proposal) -> Result<Proposal> {
    let mut all = list(dir);
    let cut = p.at - chrono::Duration::days(KEEP_DAYS);
    all.retain(|x| x.status == Status::Pending || x.decided_at.is_none_or(|d| d >= cut));
    p.id = chrono::Utc::now().timestamp_millis().max(all.iter().map(|x| x.id + 1).max().unwrap_or(0));
    p.status = Status::Pending;
    all.push(p.clone());
    save(dir, &all)?;
    Ok(p)
}

/// A pending proposal.
pub fn pending(dir: &Path, id: i64) -> Result<Proposal> {
    list(dir)
        .into_iter()
        .find(|p| p.id == id)
        .filter(|p| p.status == Status::Pending)
        .ok_or_else(|| CoreError::NotFound(format!("pending proposal {id}")))
}

/// Close a pending proposal.
pub fn decide(dir: &Path, id: i64, status: Status, by: &str, note: &str, at: crate::WallTime) -> Result<Proposal> {
    let mut all = list(dir);
    let p = all
        .iter_mut()
        .find(|p| p.id == id && p.status == Status::Pending)
        .ok_or_else(|| CoreError::NotFound(format!("pending proposal {id}")))?;
    p.status = status;
    p.decided_by = by.to_string();
    p.decided_at = Some(at);
    p.note = note.to_string();
    let out = p.clone();
    save(dir, &all)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(who: &str) -> Proposal {
        Proposal {
            id: 0,
            at: chrono::Local::now().naive_local(),
            who: who.into(),
            action: "Расписание".into(),
            method: "PUT".into(),
            path: "/schedules".into(),
            body: "{}".into(),
            status: Status::Approved,
            decided_by: String::new(),
            decided_at: None,
            note: String::new(),
        }
    }

    #[test]
    fn proposals_are_kept_and_decided_once() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let a = add(d, proposal("editor")).unwrap();
        let b = add(d, proposal("editor")).unwrap();
        assert!(b.id > a.id);
        assert_eq!(a.status, Status::Pending);
        let now = chrono::Local::now().naive_local();
        let r = decide(d, a.id, Status::Rejected, "producer", "не в эту неделю", now).unwrap();
        assert_eq!((r.status, r.note.as_str()), (Status::Rejected, "не в эту неделю"));
        assert!(decide(d, a.id, Status::Approved, "producer", "", now).is_err());
        assert!(pending(d, a.id).is_err());
        assert_eq!(pending(d, b.id).unwrap().who, "editor");
        assert_eq!(list(d).len(), 2);
    }
}
