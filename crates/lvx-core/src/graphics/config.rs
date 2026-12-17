//! Layers, display rules and the graphics configuration file.

use chrono::NaiveTime;
use serde::{Deserialize, Serialize};

use super::model::{Element, ElementKind, Placement};
use crate::Dur;
use crate::rules::Conditions;

/// A logical layer: a named group of elements drawn at one height
/// (`id`, higher on top) — "Логотип и часы", "Плашки", "Сцены"…
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: i32,
    #[serde(default)]
    pub name: String,
    /// Only the highest priority element is shown on an exclusive layer.
    #[serde(default)]
    pub exclusive: bool,
    /// Switched off: its elements do not go on air by rules (a manual
    /// "show" still does).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Layer { id: 0, name: String::new(), exclusive: false, enabled: true }
    }
}

impl Layer {
    pub fn new(id: i32, name: impl Into<String>) -> Self {
        Layer { id, name: name.into(), ..Default::default() }
    }
}

fn is_true(v: &bool) -> bool {
    *v
}

/// Layers offered for new elements, by kind: (id, name).
pub const LAYER_PRESETS: [(i32, &str); 5] =
    [(10, "Фон и подложки"), (20, "Плашки и титры"), (30, "Бегущие строки"), (40, "Логотип, часы и таймеры"), (50, "Сцены")];

/// Preset layer for a new element of this kind.
pub fn preset_layer(kind: &ElementKind) -> (i32, &'static str) {
    let i = match kind {
        ElementKind::Rect { .. } | ElementKind::Group { .. } => 0,
        ElementKind::Plate { .. } | ElementKind::Text { .. } => 1,
        ElementKind::Ticker { .. } => 2,
        ElementKind::Image { .. }
        | ElementKind::Clock { .. }
        | ElementKind::Countdown { .. }
        | ElementKind::Progress { .. }
        | ElementKind::Stats { .. } => 3,
    };
    LAYER_PRESETS[i]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GfxTiming {
    /// Daily absolute times; visible for `duration` from each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<NaiveTime>,
    /// Show this long after the item starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_start: Option<Dur>,
    /// Hide this long before the item ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_end: Option<Dur>,
    /// Visible duration (open-ended when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Dur>,
    /// Show only during the last part of the item (e.g. "next up" plates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Dur>,
    /// Repeat the (after_start, duration) window with this period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<Dur>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphicRule {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub element: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<i32>,
    #[serde(default)]
    pub timing: GfxTiming,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    /// Text of the element while this rule shows it, `{variables}` allowed:
    /// the lines of a plate by position, the text of a text element or a
    /// ticker as the first entry. An empty entry keeps the element's own
    /// text. One plate design then serves many rules (news, weather, the
    /// presenter of the current show…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<String>,
    /// Do not show the element when all its text comes out empty (say, a
    /// `{presenter}` plate on an item without a presenter).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_if_empty: bool,
}

fn yes() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}

impl GraphicRule {
    /// `el` with this rule's texts applied (`None`: nothing to change).
    pub fn apply_texts(&self, el: &Element) -> Option<Element> {
        let pick = |i: usize| self.texts.get(i).filter(|t| !t.trim().is_empty());
        if (0..self.texts.len()).all(|i| pick(i).is_none()) {
            return None;
        }
        let mut el = el.clone();
        match &mut el.kind {
            ElementKind::Plate { fields, .. } => {
                for (i, f) in fields.iter_mut().enumerate() {
                    if let Some(t) = pick(i) {
                        f.text = t.clone();
                    }
                }
            }
            ElementKind::Text { text, .. } | ElementKind::Ticker { text, .. } => {
                if let Some(t) = pick(0) {
                    *text = t.clone();
                }
            }
            _ => return None,
        }
        Some(el)
    }
}

/// Point the element's `{variables}` at the values of the rule `scope`
/// shows it by (see [`super::scope_template`]).
pub fn scope_texts(el: &mut Element, vars: &std::collections::HashMap<String, String>, scope: &str) {
    let fix = |t: &mut String| *t = super::scope_template(t, vars, scope);
    match &mut el.kind {
        ElementKind::Plate { fields, .. } => fields.iter_mut().for_each(|f| fix(&mut f.text)),
        ElementKind::Text { text, .. } | ElementKind::Ticker { text, .. } => fix(text),
        _ => {}
    }
}

/// Text templates of an element (plate lines, text, ticker); `None` for
/// kinds without text of their own.
pub fn element_texts(el: &Element) -> Option<Vec<&str>> {
    match &el.kind {
        ElementKind::Plate { fields, .. } => Some(fields.iter().map(|f| f.text.as_str()).collect()),
        ElementKind::Text { text, .. } | ElementKind::Ticker { text, .. } => Some(vec![text.as_str()]),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GraphicsConfig {
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default)]
    pub rules: Vec<GraphicRule>,
    /// Default template variables (e.g. `ticker`); operator values set via
    /// CLI/API override them.
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub vars: std::collections::HashMap<String, String>,
    /// Layouts for other frame shapes (9:16 for vertical video, 1:1 …):
    /// the output whose frame has the format's proportions uses them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<FrameFormat>,
}

/// A layout of the same graphics for another frame shape: own placements
/// of some elements, others hidden; the rest as in the main layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FrameFormat {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The frame the layout is drawn for (its proportions pick it).
    pub width: u32,
    pub height: u32,
    /// Element id → its placement in this format.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub placements: std::collections::BTreeMap<String, Placement>,
    /// Elements not shown in this format.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
}

impl FrameFormat {
    /// Ready-made formats offered in the editor: (id, name, width, height).
    pub const PRESETS: [(&'static str, &'static str, u32, u32); 4] = [
        ("vertical", "Вертикальный 9:16", 1080, 1920),
        ("square", "Квадрат 1:1", 1080, 1080),
        ("portrait", "Портрет 4:5", 1080, 1350),
        ("classic", "Классический 4:3", 1440, 1080),
    ];

    /// The frame has this format's proportions (within 1 %).
    pub fn fits(&self, w: u32, h: u32) -> bool {
        if self.width == 0 || self.height == 0 || w == 0 || h == 0 {
            return false;
        }
        let a = self.width as f64 / self.height as f64;
        let b = w as f64 / h as f64;
        (a / b - 1.0).abs() < 0.01
    }

    pub fn label(&self) -> String {
        let name = if self.name.trim().is_empty() { self.id.as_str() } else { self.name.trim() };
        format!("{name} · {}×{}", self.width, self.height)
    }
}

impl GraphicsConfig {
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn format(&self, id: &str) -> Option<&FrameFormat> {
        self.formats.iter().find(|f| f.id == id)
    }

    /// The format a `w`×`h` frame uses: `None` when its proportions are
    /// those of no format (the main layout).
    pub fn format_for(&self, w: u32, h: u32) -> Option<&FrameFormat> {
        self.formats.iter().find(|f| f.fits(w, h))
    }

    /// The elements placed as in format `id` (hidden ones stay: the editor
    /// shows them dimmed). The copy's format keeps no placements of its own
    /// (they are in the elements now; [`Self::fold_format`] puts them
    /// back), so drawing it in that format does not move them again.
    /// Unknown id: unchanged.
    pub fn with_format_placements(&self, id: &str) -> GraphicsConfig {
        let mut cfg = self.clone();
        if let Some(f) = cfg.formats.iter_mut().find(|f| f.id == id) {
            let own = std::mem::take(&mut f.placements);
            for e in &mut cfg.elements {
                if let Some(p) = own.get(&e.id) {
                    e.placement = p.clone();
                }
            }
        }
        cfg
    }

    /// What a `w`×`h` output draws: the matching format's placements, its
    /// hidden elements left out (also from groups and rules).
    pub fn for_frame(&self, w: u32, h: u32) -> std::borrow::Cow<'_, GraphicsConfig> {
        let Some(f) = self.format_for(w, h) else { return std::borrow::Cow::Borrowed(self) };
        let mut cfg = self.with_format_placements(&f.id);
        if !f.hidden.is_empty() {
            cfg.elements.retain(|e| !f.hidden.contains(&e.id));
            for e in &mut cfg.elements {
                if let ElementKind::Group { children } = &mut e.kind {
                    children.retain(|c| !f.hidden.contains(c));
                }
            }
        }
        std::borrow::Cow::Owned(cfg)
    }

    /// Fold an edited copy laid out as format `id` back: placements that
    /// differ from the main ones become the format's own, everything else
    /// (texts, styles, new elements) is taken as edited.
    pub fn fold_format(&self, edited: &GraphicsConfig, id: &str) -> GraphicsConfig {
        let mut out = edited.clone();
        let mut own = std::collections::BTreeMap::new();
        for e in &mut out.elements {
            let main = self.element(&e.id).map(|m| m.placement.clone());
            // added while editing the format (no main one): the same place in both
            if let Some(m) = main
                && e.placement != m
            {
                own.insert(e.id.clone(), std::mem::replace(&mut e.placement, m));
            }
        }
        if let Some(f) = out.formats.iter_mut().find(|f| f.id == id) {
            f.placements = own;
            f.placements.retain(|k, _| edited.elements.iter().any(|e| &e.id == k));
            f.hidden.retain(|h| edited.elements.iter().any(|e| &e.id == h));
        }
        out
    }
    pub(crate) fn layer_exclusive(&self, id: i32) -> bool {
        self.layers.iter().any(|l| l.id == id && l.exclusive)
    }

    /// Layer `id` is not switched off (layers without an entry are on).
    pub fn layer_enabled(&self, id: i32) -> bool {
        self.layers.iter().find(|l| l.id == id).is_none_or(|l| l.enabled)
    }

    pub fn layer(&self, id: i32) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    /// Name of layer `id` ("Слой N" without an entry or a name).
    pub fn layer_name(&self, id: i32) -> String {
        self.layer(id).map(|l| l.name.trim()).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Слой {id}"))
    }

    /// Add a layer for plates and give its id: above the plate preset
    /// (21…29, over the last one made there), else the highest free id
    /// below 30.
    pub fn new_plate_layer(&mut self, name: &str, exclusive: bool) -> i32 {
        let used = self.layer_ids();
        let top = used.iter().copied().filter(|id| (21..=29).contains(id)).max().unwrap_or(20);
        let id = (top + 1..=29)
            .chain((1..=29).rev())
            .find(|id| !used.contains(id) && *id != LAYER_PRESETS[1].0)
            .unwrap_or_else(|| used.iter().copied().max().unwrap_or(0) + 1);
        self.layers.push(Layer { exclusive, ..Layer::new(id, name.trim()) });
        id
    }

    /// Ids of every layer: listed ones and those only elements use, top
    /// (highest) first.
    pub fn layer_ids(&self) -> Vec<i32> {
        let mut ids: Vec<i32> = self.layers.iter().map(|l| l.id).chain(self.elements.iter().map(|e| e.layer)).collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        ids
    }
}
