//! Material Symbols (Rounded) packed into one file, `assets/material-symbols.db`,
//! with English and Russian keywords for the icon picker of folders and
//! categories.
//!
//! The file is gzip over UTF-8 lines; the first line is the header
//! `LVXSYM 2`, then one line per symbol: `name \t popularity \t english
//! words \t russian for the name \t other russian words \t path`.
//! Words are separated by spaces, `path` is the `d` of the single SVG path
//! in the 960-unit Material Symbols box (`viewBox="0 -960 960 960"`). The
//! file is built by `assets/symbols/build.py` from the Google Fonts metadata
//! and `assets/symbols/ru.txt` (English word → Russian words).
//!
//! Search tolerates what people type: the wrong keyboard layout
//! (`ghbdtn` / `руддщ`), `ё`, word forms (`папки`, `музыкой`, `folders`), the
//! start of a word and one typo in a longer word.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

static PACKED: &[u8] = include_bytes!("../assets/material-symbols.db");

/// One symbol of the base.
pub struct Symbol {
    /// Material name in kebab-case (`folder-open`), as saved in the project.
    pub name: String,
    popularity: u32,
    /// Stems of the name words (they rank first).
    name_keys: Vec<String>,
    /// Stems of every keyword, name words included.
    keys: Vec<String>,
    path: String,
}

impl Symbol {
    /// The symbol as a standalone SVG document.
    pub fn svg(&self) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"48\" height=\"48\" viewBox=\"0 -960 960 960\"><path d=\"{}\"/></svg>",
            self.path
        )
    }
}

/// All symbols, most popular first, and an index by name.
pub struct Symbols {
    pub list: Vec<Symbol>,
    by_name: HashMap<String, usize>,
}

/// Icons offered before anything is typed: the ones that suit folders and
/// categories of a TV library; the rest follow by popularity.
pub const SUGGESTED: &[&str] = &[
    "folder",
    "folder-open",
    "folder-special",
    "video-library",
    "topic",
    "category",
    "interests",
    "label",
    "sell",
    "bookmark",
    "star",
    "favorite",
    "flag",
    "keep",
    "release-alert",
    "whatshot",
    "trending-up",
    "verified",
    "star-shine",
    "trophy",
    "military-tech",
    "movie",
    "theaters",
    "live-tv",
    "tv",
    "videocam",
    "movie-edit",
    "video-camera-back",
    "animation",
    "slideshow",
    "photo-camera",
    "photo-library",
    "image",
    "palette",
    "brush",
    "music-note",
    "library-music",
    "queue-music",
    "album",
    "mic",
    "headphones",
    "podcasts",
    "radio",
    "piano",
    "graphic-eq",
    "newspaper",
    "article",
    "campaign",
    "public",
    "language",
    "translate",
    "record-voice-over",
    "forum",
    "chat",
    "subtitles",
    "sports-soccer",
    "sports-basketball",
    "sports-esports",
    "sports-tennis",
    "sports-hockey",
    "sports-volleyball",
    "sports-motorsports",
    "fitness-center",
    "directions-run",
    "pool",
    "hiking",
    "child-care",
    "toys",
    "smart-toy",
    "pets",
    "school",
    "menu-book",
    "science",
    "psychology",
    "history-edu",
    "lightbulb",
    "rocket-launch",
    "travel-explore",
    "flight",
    "directions-car",
    "train",
    "sailing",
    "landscape",
    "forest",
    "park",
    "beach-access",
    "eco",
    "wb-sunny",
    "cloud",
    "ac-unit",
    "thunderstorm",
    "water-drop",
    "local-fire-department",
    "bolt",
    "nightlight",
    "bedtime",
    "restaurant",
    "local-cafe",
    "cake",
    "local-bar",
    "celebration",
    "nightlife",
    "festival",
    "theater-comedy",
    "local-activity",
    "attractions",
    "casino",
    "shopping-cart",
    "storefront",
    "payments",
    "work",
    "business-center",
    "apartment",
    "home",
    "account-balance",
    "gavel",
    "church",
    "health-and-safety",
    "medical-services",
    "spa",
    "self-improvement",
    "family-restroom",
    "groups",
    "person",
    "face",
    "diversity-3",
    "build",
    "computer",
    "mobile",
    "memory",
    "code",
    "schedule",
    "today",
    "event",
    "alarm",
    "timer",
    "hourglass-empty",
    "archive",
    "inventory-2",
    "extension",
];

/// The base, unpacked on first use (a few milliseconds).
pub fn symbols() -> &'static Symbols {
    static BASE: OnceLock<Symbols> = OnceLock::new();
    BASE.get_or_init(|| Symbols::parse(&unpack(PACKED)))
}

fn unpack(bytes: &[u8]) -> String {
    let mut text = String::new();
    if flate2::read::GzDecoder::new(bytes).read_to_string(&mut text).is_err() {
        text.clear();
    }
    text
}

impl Symbols {
    fn parse(text: &str) -> Symbols {
        let mut list = Vec::new();
        let mut lines = text.lines();
        if lines.next() != Some("LVXSYM 2") {
            return Symbols { list, by_name: HashMap::new() };
        }
        for line in lines {
            let mut f = line.split('\t');
            let (Some(name), Some(pop), Some(en), Some(ru_name), Some(ru), Some(path)) =
                (f.next(), f.next(), f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            // the name in both languages ranks above the other keywords
            let name_keys = dedup(words(&name.replace('-', " ")).chain(words(ru_name)).map(|w| stem(&w)).collect());
            let mut keys = name_keys.clone();
            keys.extend(words(en).chain(words(ru)).map(|w| stem(&w)));
            list.push(Symbol {
                name: name.to_string(),
                popularity: pop.parse().unwrap_or(0),
                name_keys,
                keys: dedup(keys),
                path: path.to_string(),
            });
        }
        list.sort_by(|a, b| b.popularity.cmp(&a.popularity).then_with(|| a.name.cmp(&b.name)));
        let by_name = list.iter().enumerate().map(|(i, s)| (s.name.clone(), i)).collect();
        Symbols { list, by_name }
    }

    pub fn get(&self, name: &str) -> Option<&Symbol> {
        self.by_name.get(name).map(|&i| &self.list[i])
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Symbols for `query`, best first: every typed word has to match a
    /// keyword (its start, its stem or with one typo). An empty query gives
    /// [`SUGGESTED`] and then everything by popularity.
    pub fn search(&self, query: &str) -> Vec<&Symbol> {
        let terms: Vec<Vec<String>> = words(query).map(|w| variants(&w)).collect();
        if terms.is_empty() {
            let mut out: Vec<&Symbol> = SUGGESTED.iter().filter_map(|n| self.get(n)).collect();
            out.extend(self.list.iter().filter(|s| !SUGGESTED.contains(&s.name.as_str())));
            return out;
        }
        let mut hits: Vec<(u32, &Symbol)> = Vec::new();
        for s in &self.list {
            let mut total = 0;
            for term in &terms {
                let best = term.iter().map(|v| score(s, v)).max().unwrap_or(0);
                if best == 0 {
                    total = 0;
                    break;
                }
                total += best;
            }
            if total > 0 {
                hits.push((total, s));
            }
        }
        // the list is already by popularity: a stable sort keeps it for ties
        hits.sort_by_key(|a| std::cmp::Reverse(a.0));
        hits.into_iter().map(|(_, s)| s).collect()
    }
}

/// How well one typed word (already stemmed) fits a symbol; 0 = not at all.
fn score(s: &Symbol, term: &str) -> u32 {
    let mut best = 0;
    for k in &s.keys {
        let in_name = s.name_keys.contains(k);
        let m = if k == term {
            6
        } else if k.starts_with(term) {
            4
        } else if term.chars().count() >= 4 && near(term, k) {
            2
        } else {
            0
        };
        if m > 0 {
            best = best.max(m + if in_name { 3 } else { 0 });
        }
    }
    best
}

/// One typo away (a letter missing, extra, wrong or two swapped), comparing
/// the typed word with the keyword or its start of the same length.
fn near(term: &str, key: &str) -> bool {
    let t: Vec<char> = term.chars().collect();
    let k: Vec<char> = key.chars().collect();
    (t.len().saturating_sub(1)..=t.len() + 1).any(|n| n <= k.len() && n > 0 && typo(&t, &k[..n]))
}

fn typo(a: &[char], b: &[char]) -> bool {
    if a == b {
        return true;
    }
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let p = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if la == lb {
        // one wrong letter or two neighbours swapped
        a[p + 1..] == b[p + 1..] || (p + 1 < la && a[p] == b[p + 1] && a[p + 1] == b[p] && a[p + 2..] == b[p + 2..])
    } else if la > lb {
        a[p + 1..] == b[p..]
    } else {
        a[p..] == b[p + 1..]
    }
}

/// Lower-case words of letters and digits, `ё` as `е`.
fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().flat_map(char::to_lowercase).map(|c| if c == 'ё' { 'е' } else { c }).collect())
}

fn dedup(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

/// The typed word as typed and as if typed in the other keyboard layout,
/// each stemmed.
fn variants(w: &str) -> Vec<String> {
    let mut v = vec![stem(w)];
    for other in [switch_layout(w, EN, RU), switch_layout(w, RU, EN)].into_iter().flatten() {
        let s = stem(&other);
        if !v.contains(&s) {
            v.push(s);
        }
    }
    v
}

const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюе";

/// `w` retyped in the other layout, when all of it is in `from`.
fn switch_layout(w: &str, from: &str, to: &str) -> Option<String> {
    let to: Vec<char> = to.chars().collect();
    let mut out = String::new();
    let mut changed = false;
    for c in w.chars() {
        match from.chars().position(|f| f == c) {
            Some(i) => {
                out.push(to[i]);
                changed = true;
            }
            None if c.is_ascii_digit() => out.push(c),
            None => return None,
        }
    }
    changed.then_some(out)
}

/// A light stemmer: drops the usual Russian case endings and the
/// English plural / `-ing` / `-ed`, so that word forms meet. The stem keeps
/// at least three letters.
pub fn stem(w: &str) -> String {
    let chars: Vec<char> = w.chars().collect();
    let cyrillic = chars.iter().any(|c| ('а'..='я').contains(c));
    let endings: &[&str] = if cyrillic { RU_ENDINGS } else { EN_ENDINGS };
    for e in endings {
        let n = e.chars().count();
        if chars.len() >= n + 3 && w.ends_with(e) {
            let mut s: String = chars[..chars.len() - n].iter().collect();
            if !cyrillic && *e == "ies" {
                s.push('y');
            }
            return s;
        }
    }
    w.to_string()
}

const RU_ENDINGS: &[&str] = &[
    "иями", "ями", "ами", "ией", "иях", "ого", "его", "ому", "ему", "ыми", "ими", "ия", "ие", "ий", "ии", "ию", "ая", "яя", "ое", "ее",
    "ые", "ой", "ей", "ый", "ую", "юю", "ом", "ем", "ам", "ям", "ах", "ях", "ов", "ев", "ья", "ье", "ью", "а", "я", "о", "е", "ы", "и",
    "у", "ю", "ь", "й",
];

const EN_ENDINGS: &[&str] = &["ies", "ing", "es", "ed", "s"];

#[cfg(test)]
mod tests {
    use super::*;

    fn names(base: &Symbols, q: &str) -> Vec<String> {
        base.search(q).iter().take(10).map(|s| s.name.clone()).collect()
    }

    fn base() -> Symbols {
        Symbols::parse(
            "LVXSYM 2\n\
             description\t1000\tfile folder\tописание\tфайл папка\tM0 0\n\
             folder\t900\tdirectory file\tпапка\tкаталог файл\tM0 0\n\
             music-note\t800\taudio song\tмузыка нота\tпесня звук\tM0 0\n\
             sports-soccer\t700\tfootball ball\tспорт футбол\tмяч\tM0 0\n\
             movie\t600\tfilm cinema\tфильм\tкино\tM0 0\n",
        )
    }

    #[test]
    fn the_real_base_unpacks() {
        let b = symbols();
        assert!(b.len() > 3000, "{} symbols", b.len());
        for n in SUGGESTED {
            assert!(b.get(n).is_some(), "{n}");
        }
        assert!(b.get("folder").unwrap().svg().contains("viewBox=\"0 -960 960 960\""));
        let first = |q: &str| b.search(q).first().map(|s| s.name.clone());
        // "description" is more popular and has "папка" among its keywords
        assert_eq!(first("папку").as_deref(), Some("folder"));
        assert_eq!(first("gfgre").as_deref(), Some("folder"));
        assert_eq!(first("музыка").as_deref(), Some("music-note"));
        assert_eq!(first("фильмы").as_deref(), Some("movie"));
        assert_eq!(first("телевизор").as_deref(), Some("tv"));
    }

    #[test]
    fn word_forms_and_layout() {
        let b = base();
        assert_eq!(names(&b, "папки")[0], "folder");
        assert_eq!(names(&b, "музыкой")[0], "music-note");
        assert_eq!(names(&b, "folders")[0], "folder");
        assert_eq!(names(&b, "gfgrf")[0], "folder"); // папка in the English layout
        assert_eq!(names(&b, "ащщеифдд")[0], "sports-soccer"); // football in the Russian layout
        assert_eq!(names(&b, "ФИЛЬМЫ")[0], "movie");
        assert_eq!(names(&b, "кин")[0], "movie");
    }

    #[test]
    fn typos_and_all_words() {
        let b = base();
        assert_eq!(names(&b, "футбло")[0], "sports-soccer");
        assert_eq!(names(&b, "мзыка")[0], "music-note");
        assert!(names(&b, "футбол кино").is_empty());
        assert_eq!(names(&b, "спорт мяч")[0], "sports-soccer");
        assert_eq!(b.search("").len(), 5);
    }

    #[test]
    fn stems() {
        assert_eq!(stem("папки"), "папк");
        assert_eq!(stem("папка"), "папк");
        assert_eq!(stem("categories"), "category");
        assert_eq!(stem("кот"), "кот");
        assert_eq!(switch_layout("ghbdtn", EN, RU).as_deref(), Some("привет"));
        assert_eq!(switch_layout("руддщ", RU, EN).as_deref(), Some("hello"));
    }
}
