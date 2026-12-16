//! The library's own categories: made by the user (they exist while
//! empty), each with an icon. Categories typed on items exist anyway; an
//! item keeps its category as plain text (`MediaItem::category`).
//!
//! Renaming or deleting a category changes the channel's own items only:
//! clips of the shared library keep theirs.

use serde::{Deserialize, Serialize};

use super::Library;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    /// Material Symbols name (`"movie"`, `"sports-soccer"`); `""` = the
    /// generic category icon.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

fn clean(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Library {
    /// Every category (made by the user and used by items), sorted by name
    /// regardless of case.
    pub fn all_categories(&self) -> Vec<Category> {
        let mut v = self.categories.clone();
        for c in self.items.iter().filter_map(|m| m.category.as_deref()).map(clean) {
            if !c.is_empty() && !v.iter().any(|x| x.name == c) {
                v.push(Category { name: c, icon: String::new() });
            }
        }
        v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        v
    }

    /// Make a category (or change the icon of an existing one).
    pub fn create_category(&mut self, name: &str, icon: &str) -> Result<String, String> {
        let name = clean(name);
        if name.is_empty() {
            return Err("category name is empty".into());
        }
        let icon = icon.trim().to_string();
        match self.categories.iter_mut().find(|c| c.name == name) {
            Some(c) => c.icon = icon,
            None => self.categories.push(Category { name: name.clone(), icon }),
        }
        Ok(name)
    }

    /// Set the icon of a category (a category used by items becomes one
    /// of the user's own).
    pub fn set_category_icon(&mut self, name: &str, icon: &str) -> Result<(), String> {
        self.create_category(name, icon).map(drop)
    }

    /// Rename a category on the channel's own items; renaming onto an
    /// existing category merges the two (the target keeps its icon).
    pub fn rename_category(&mut self, from: &str, to: &str) -> Result<String, String> {
        let (from, to) = (clean(from), clean(to));
        if from.is_empty() || to.is_empty() {
            return Err("category name is empty".into());
        }
        if from == to {
            return Ok(to);
        }
        let icon = self.categories.iter().find(|c| c.name == from).map(|c| c.icon.clone()).unwrap_or_default();
        self.categories.retain(|c| c.name != from);
        if !self.categories.iter().any(|c| c.name == to) {
            self.categories.push(Category { name: to.clone(), icon });
        }
        for m in self.items.iter_mut().filter(|m| !m.shared && m.category.as_deref().map(clean).as_deref() == Some(&from)) {
            m.category = Some(to.clone());
        }
        Ok(to)
    }

    /// Remove a category: the channel's own items in it are left without a
    /// category. Returns how many items changed.
    pub fn delete_category(&mut self, name: &str) -> usize {
        let name = clean(name);
        self.categories.retain(|c| c.name != name);
        let mut n = 0;
        for m in self.items.iter_mut().filter(|m| !m.shared && m.category.as_deref().map(clean).as_deref() == Some(&name)) {
            m.category = None;
            n += 1;
        }
        n
    }

    /// Icon of a category (`""` = none chosen).
    pub fn category_icon(&self, name: &str) -> &str {
        let name = clean(name);
        self.categories.iter().find(|c| c.name == name).map_or("", |c| c.icon.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dur;
    use crate::media::{MediaItem, MediaKind};

    fn lib() -> Library {
        let a = MediaItem::new("a", "a.mp4", MediaKind::Program, Dur::secs(1)).with_category("Новости");
        let b = MediaItem::new("b", "b.mp4", MediaKind::Program, Dur::secs(1)).with_category("кино");
        let mut c = MediaItem::new("c", "c.mp4", MediaKind::Program, Dur::secs(1)).with_category("Новости");
        c.shared = true;
        Library::new(vec![a, b, c])
    }

    #[test]
    fn own_and_used_categories_are_listed() {
        let mut l = lib();
        l.create_category("  Спорт  ", "sports-soccer").unwrap();
        assert!(l.create_category(" ", "").is_err());
        let names: Vec<String> = l.all_categories().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["кино", "Новости", "Спорт"]);
        assert_eq!(l.category_icon("Спорт"), "sports-soccer");
        l.set_category_icon("Новости", "newspaper").unwrap();
        assert_eq!(l.category_icon("Новости"), "newspaper");
        assert_eq!(l.all_categories().len(), 3, "no duplicate for a used category with an icon");
    }

    #[test]
    fn rename_and_delete_touch_own_items_only() {
        let mut l = lib();
        l.set_category_icon("Новости", "newspaper").unwrap();
        l.rename_category("Новости", "Известия").unwrap();
        assert_eq!(l.get("a").unwrap().category.as_deref(), Some("Известия"));
        assert_eq!(l.get("c").unwrap().category.as_deref(), Some("Новости"), "shared clip kept");
        assert_eq!(l.category_icon("Известия"), "newspaper");
        assert_eq!(l.delete_category("Известия"), 1);
        assert_eq!(l.get("a").unwrap().category, None);
        assert_eq!(l.category_icon("Известия"), "");
    }

    #[test]
    fn library_without_categories_reads_and_writes_as_before() {
        let l: Library = serde_json::from_str(r#"{"items":[]}"#).unwrap();
        assert!(l.categories.is_empty() && l.folder_icons.is_empty());
        assert_eq!(serde_json::to_string(&l).unwrap(), r#"{"items":[]}"#);
    }
}
