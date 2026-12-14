//! The project's shared library: clips every channel can see, with each
//! channel's access (none, air only, edit) and per-clip rights (the channels
//! it is for, the period it may air).
//!
//! ```text
//! <root>/shared/library.json
//! ```
//!
//! A channel loads the clips it may see into its own library, in the folder
//! [`FOLDER`]; moving a clip into that folder shares it, out of it gives the
//! channel its own copy. A channel with edit access writes changes back
//! ([`crate::project::ChannelData::save_library`]); other channels reload when
//! the file changes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::MediaItem;
use crate::error::Result;
use crate::project::files;

/// Folder of the shared clips in a channel's library.
pub const FOLDER: &str = "Общая медиатека";
pub const DIR: &str = "shared";

pub fn path(root: &Path) -> PathBuf {
    root.join(DIR).join("library.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// The channel does not see the shared library.
    None,
    /// Its clips can go on air; changes are refused.
    #[default]
    Use,
    /// Also add, change, remove shared clips.
    Edit,
}

impl Access {
    pub fn label(self) -> &'static str {
        match self {
            Access::None => "нет доступа",
            Access::Use => "только эфир",
            Access::Edit => "эфир и правка",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SharedLibrary {
    #[serde(default)]
    pub items: Vec<MediaItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// Access of channels not named in `access`.
    #[serde(default)]
    pub default: Access,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, Access>,
}

impl SharedLibrary {
    pub fn load(path: &Path) -> Result<Self> {
        files::read_json_or_default(path)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        files::write_json(path, self)
    }

    pub fn access(&self, channel: &str) -> Access {
        self.access.get(channel).copied().unwrap_or(self.default)
    }

    /// The clips `channel` sees, as they appear in its library.
    pub fn view(&self, channel: &str) -> Vec<MediaItem> {
        if self.access(channel) == Access::None {
            return vec![];
        }
        self.items.iter().filter(|m| m.rights.as_ref().is_none_or(|r| r.allows_channel(channel))).map(into_channel).collect()
    }

    /// Folders as a channel shows them: the shared folder itself first, so
    /// clips can be put there before it has subfolders.
    pub fn view_folders(&self) -> Vec<String> {
        std::iter::once(FOLDER.to_string())
            .chain(self.folders.iter().filter(|f| !f.trim_matches('/').is_empty()).map(|f| in_folder(f)))
            .collect()
    }
}

/// Broadcast rights of a clip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rights {
    /// Channels it may air on (shared clips); empty: every channel with access.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<NaiveDate>,
    /// Last day it may air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<NaiveDate>,
    /// Contract, owner, territory…
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Rights {
    pub fn allows_channel(&self, channel: &str) -> bool {
        self.channels.is_empty() || self.channels.iter().any(|c| c == channel)
    }

    pub fn allows_date(&self, d: NaiveDate) -> bool {
        self.from.is_none_or(|f| f <= d) && self.until.is_none_or(|u| d <= u)
    }

    pub fn is_empty(&self) -> bool {
        *self == Rights::default()
    }

    /// "с 01.01.2027 по 31.12.2027 · main, kids"
    pub fn label(&self) -> String {
        let mut p = vec![];
        match (self.from, self.until) {
            (Some(f), Some(u)) => p.push(format!("с {} по {}", f.format("%d.%m.%Y"), u.format("%d.%m.%Y"))),
            (Some(f), None) => p.push(format!("с {}", f.format("%d.%m.%Y"))),
            (None, Some(u)) => p.push(format!("до {}", u.format("%d.%m.%Y"))),
            (None, None) => {}
        }
        if !self.channels.is_empty() {
            p.push(self.channels.join(", "));
        }
        if !self.note.is_empty() {
            p.push(self.note.clone());
        }
        p.join(" · ")
    }
}

fn in_folder(f: &str) -> String {
    let f = f.trim_matches('/');
    if f.is_empty() { FOLDER.to_string() } else { format!("{FOLDER}/{f}") }
}

/// The shared folder of a channel folder, if it is inside [`FOLDER`].
pub fn shared_folder(folder: &str) -> Option<String> {
    let f = folder.trim_matches('/');
    if f == FOLDER {
        return Some(String::new());
    }
    f.strip_prefix(FOLDER).and_then(|r| r.strip_prefix('/')).map(str::to_string)
}

fn into_channel(m: &MediaItem) -> MediaItem {
    let mut m = m.clone();
    m.folder = in_folder(&m.folder);
    m.shared = true;
    m
}

fn from_channel(m: &MediaItem) -> MediaItem {
    let mut m = m.clone();
    m.folder = shared_folder(&m.folder).unwrap_or_default();
    m.shared = false;
    m
}

/// What a channel changed in the shared clips it saw.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    pub upsert: Vec<MediaItem>,
    pub remove: Vec<String>,
    pub folders: Option<Vec<String>>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.upsert.is_empty() && self.remove.is_empty() && self.folders.is_none()
    }

    /// Ids touched, for messages.
    pub fn ids(&self) -> Vec<&str> {
        self.upsert.iter().map(|m| m.id.as_str()).chain(self.remove.iter().map(String::as_str)).collect()
    }
}

/// Compare the shared clips a channel holds now (`now`, channel form) with
/// what it loaded (`seen`); folders likewise.
pub fn changes(seen: &[MediaItem], now: &[&MediaItem], seen_folders: &[String], now_folders: &[String]) -> Changes {
    let mut c = Changes::default();
    for m in now {
        if seen.iter().find(|s| s.id == m.id).is_none_or(|s| s != *m) {
            c.upsert.push(from_channel(m));
        }
    }
    for s in seen {
        if !now.iter().any(|m| m.id == s.id) {
            c.remove.push(s.id.clone());
        }
    }
    if seen_folders != now_folders {
        c.folders = Some(now_folders.iter().filter_map(|f| shared_folder(f)).filter(|f| !f.is_empty()).collect());
    }
    c
}

impl SharedLibrary {
    /// Apply a channel's changes (the file as it is now: other channels may
    /// have changed other clips meanwhile).
    pub fn apply(&mut self, c: &Changes) {
        self.items.retain(|m| !c.remove.contains(&m.id));
        for m in &c.upsert {
            match self.items.iter_mut().find(|x| x.id == m.id) {
                Some(x) => *x = m.clone(),
                None => self.items.push(m.clone()),
            }
        }
        if let Some(f) = &c.folders {
            self.folders = f.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dur;
    use crate::media::MediaKind;

    fn item(id: &str) -> MediaItem {
        MediaItem::new(id, format!("shared/{id}.mp4"), MediaKind::Program, Dur(60_000))
    }

    #[test]
    fn channels_see_what_their_access_and_rights_allow() {
        let mut lib = SharedLibrary { items: vec![item("a"), item("b")], ..Default::default() };
        lib.items[1].rights = Some(Rights { channels: vec!["kids".into()], ..Default::default() });
        lib.items[0].folder = "Кино".into();
        lib.access.insert("news".into(), Access::None);
        let main = lib.view("main");
        assert_eq!(main.len(), 1);
        assert_eq!(main[0].folder, "Общая медиатека/Кино");
        assert!(main[0].shared);
        assert_eq!(lib.view("kids").len(), 2);
        assert!(lib.view("news").is_empty());
    }

    #[test]
    fn a_channel_edit_goes_back_in_shared_form() {
        let mut lib = SharedLibrary { items: vec![item("a"), item("b")], ..Default::default() };
        let seen = lib.view("main");
        let mut a = seen[0].clone();
        a.title = "Новое".into();
        let mut c = item("c");
        c.folder = FOLDER.into();
        let ch = changes(&seen, &[&a, &c], &[], &[]);
        assert_eq!(ch.remove, vec!["b".to_string()]);
        assert_eq!(ch.upsert.len(), 2);
        assert!(ch.upsert.iter().all(|m| !m.shared && m.folder.is_empty()));
        lib.apply(&ch);
        assert_eq!(lib.items.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(lib.items[0].title, "Новое");
        // nothing changed: nothing to write
        let seen = lib.view("main");
        let now: Vec<&MediaItem> = seen.iter().collect();
        assert!(changes(&seen, &now, &[], &[]).is_empty());
    }

    #[test]
    fn rights_dates_bound_airing() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let r = Rights { from: Some(d("2027-01-01")), until: Some(d("2027-12-31")), ..Default::default() };
        assert!(!r.allows_date(d("2026-12-31")));
        assert!(r.allows_date(d("2027-12-31")));
        assert!(!r.allows_date(d("2028-01-01")));
        assert_eq!(r.label(), "с 01.01.2027 по 31.12.2027");
        let mut m = item("a");
        m.rights = Some(r);
        assert!(!m.airable(d("2028-01-01").and_hms_opt(10, 0, 0).unwrap()));
    }
}
