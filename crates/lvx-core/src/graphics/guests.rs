//! Guests of a channel: names, roles and photos put into plates in one
//! click. A guest's fields go into the plate lines of the same name
//! («Имя», «Должность»…), the photo into the plate's picture. The list is
//! kept in the channel folder (`guests.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::model::{Element, ElementKind};
use super::shape::PlateIcon;

/// File of a channel's guests, in its folder.
pub const GUESTS_FILE: &str = "guests.json";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Guest {
    pub id: String,
    /// Field name → text («Имя» → «Анна Петрова»).
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// Photo for the plate's picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
}

/// Field names a guest's photo column may have in a CSV file.
const PHOTO_COLUMNS: [&str; 3] = ["фото", "photo", "фотография"];

/// Field names compared as people type them.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl Guest {
    /// How the guest is listed: the «Имя» / «Name» field, else the first
    /// filled one.
    pub fn title(&self) -> String {
        let named = self.fields.iter().find(|(k, v)| (same(k, "Имя") || same(k, "Name")) && !v.trim().is_empty());
        named
            .or_else(|| self.fields.iter().find(|(_, v)| !v.trim().is_empty()))
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_else(|| "Без имени".into())
    }

    /// The guest's text for a plate line of this name.
    pub fn field(&self, line: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| same(k, line)).map(|(_, v)| v.as_str())
    }

    /// Put the guest into a plate: lines named like the guest's fields get
    /// their text, the photo becomes the plate's picture. `false`: not a
    /// plate or nothing matched.
    pub fn apply(&self, el: &mut Element) -> bool {
        let ElementKind::Plate { fields, icon, .. } = &mut el.kind else { return false };
        let mut any = false;
        for f in fields.iter_mut() {
            if let Some(v) = self.field(&f.label) {
                f.text = v.to_string();
                any = true;
            }
        }
        if let Some(p) = self.photo.as_ref().filter(|p| !p.trim().is_empty()) {
            match icon {
                Some(i) => i.path = p.clone(),
                None => *icon = Some(PlateIcon { path: p.clone(), size: 96.0, side: Default::default(), gap: 16.0, radius: 48.0 }),
            }
            any = true;
        }
        any
    }

    /// The guest is what the plate shows now (every line it fills matches).
    pub fn shown_in(&self, el: &Element) -> bool {
        let ElementKind::Plate { fields, .. } = &el.kind else { return false };
        let mut matched = false;
        for f in fields {
            if let Some(v) = self.field(&f.label) {
                if v.trim() != f.text.trim() {
                    return false;
                }
                matched = true;
            }
        }
        matched
    }
}

/// A free id for a new guest.
pub fn new_guest_id(guests: &[Guest]) -> String {
    (1..).map(|n| format!("g{n}")).find(|id| !guests.iter().any(|g| &g.id == id)).unwrap_or_default()
}

/// Guests from CSV text: the first row names the fields, a «фото» /
/// «photo» column holds the photo. Fields are split by `;`, `,` or tabs
/// (whichever the first row uses most), `"…"` quotes as in Excel.
pub fn parse_csv(text: &str, existing: &[Guest]) -> Result<Vec<Guest>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let sep = [';', ',', '\t'].into_iter().max_by_key(|c| first.matches(*c).count()).unwrap_or(';');
    let mut rows = csv_rows(text, sep).into_iter();
    let head: Vec<String> = rows.next().ok_or("файл пустой")?.into_iter().map(|h| h.trim().to_string()).collect();
    if head.iter().all(|h| h.is_empty()) {
        return Err("в первой строке нет названий полей".into());
    }
    let mut out: Vec<Guest> = Vec::new();
    for row in rows {
        if row.iter().all(|v| v.trim().is_empty()) {
            continue;
        }
        let taken: Vec<Guest> = existing.iter().chain(&out).cloned().collect();
        let mut g = Guest { id: new_guest_id(&taken), ..Default::default() };
        for (h, v) in head.iter().zip(row) {
            let v = v.trim().to_string();
            if h.is_empty() || v.is_empty() {
                continue;
            }
            if PHOTO_COLUMNS.iter().any(|p| same(p, h)) {
                g.photo = Some(v);
            } else {
                g.fields.insert(h.clone(), v);
            }
        }
        out.push(g);
    }
    if out.is_empty() {
        return Err("в файле нет строк с гостями".into());
    }
    Ok(out)
}

fn csv_rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> Element {
        serde_json::from_value(serde_json::json!({
            "id": "p", "type": "plate",
            "fields": [{ "label": "Имя", "text": "Иван" }, { "label": "Должность", "text": "ведущий" }, { "label": "Город", "text": "Москва" }]
        }))
        .unwrap()
    }

    fn texts(el: &Element) -> Vec<String> {
        super::super::element_texts(el).unwrap().into_iter().map(String::from).collect()
    }

    #[test]
    fn fields_go_to_lines_of_the_same_name() {
        let g = Guest {
            id: "g1".into(),
            fields: BTreeMap::from([
                ("имя ".into(), "Анна Петрова".into()),
                ("Должность".into(), "директор".into()),
                ("Телефон".into(), "1".into()),
            ]),
            photo: Some("photos/anna.png".into()),
        };
        let mut el = plate();
        assert!(!g.shown_in(&el));
        assert!(g.apply(&mut el));
        assert_eq!(texts(&el), ["Анна Петрова", "директор", "Москва"], "a line the guest has no field for keeps its text");
        assert!(g.shown_in(&el));
        let ElementKind::Plate { icon: Some(icon), .. } = &el.kind else { panic!("no picture") };
        assert_eq!(icon.path, "photos/anna.png");
        assert_eq!(g.title(), "Анна Петрова");
    }

    #[test]
    fn csv_with_quotes_and_a_photo_column() {
        let text = "\u{feff}Имя;Должность;Фото\r\n\"Петров; Пётр\";\"главный \"\"редактор\"\"\";p.png\r\n;;\r\nАнна;гость;\n";
        let g = parse_csv(text, &[Guest { id: "g1".into(), ..Default::default() }]).unwrap();
        assert_eq!(g.len(), 2, "an empty row is skipped");
        assert_eq!(g[0].field("Имя"), Some("Петров; Пётр"));
        assert_eq!(g[0].field("должность"), Some("главный \"редактор\""));
        assert_eq!(g[0].photo.as_deref(), Some("p.png"));
        assert_eq!((g[0].id.as_str(), g[1].id.as_str()), ("g2", "g3"), "ids after the guests already there");
        assert_eq!(g[1].photo, None);
        let g = parse_csv("Name,Role\nAnn,host", &[]).unwrap();
        assert_eq!(g[0].field("role"), Some("host"));
        assert!(parse_csv("Имя;Должность\n", &[]).is_err());
    }
}
