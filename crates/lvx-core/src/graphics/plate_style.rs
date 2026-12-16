//! A plate design saved under a name ("my styles"): everything about the
//! look of a plate — background, shape, padding, layout and the text style
//! of each line — but not the lines' text, the size or the picture. Applied
//! to another plate it redesigns it and keeps what that plate says.

use serde::{Deserialize, Serialize};

use super::model::{ElementKind, TextStyle};
use super::shape::{Overflow, PlateLayout, PlateVideo, ShapeStyle, TextAlign, VAlign, marquee_speed};

/// Look of one line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineStyle {
    #[serde(default)]
    pub style: TextStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<TextAlign>,
    #[serde(default)]
    pub gap_before: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<Overflow>,
    #[serde(default = "marquee_speed")]
    pub marquee_speed: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlateStyle {
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub shape: ShapeStyle,
    #[serde(default)]
    pub min_width: f32,
    pub padding_x: f32,
    pub padding_y: f32,
    pub spacing: f32,
    #[serde(default)]
    pub align: TextAlign,
    #[serde(default)]
    pub layout: PlateLayout,
    #[serde(default)]
    pub valign: VAlign,
    /// By line; a plate with more lines repeats the last.
    #[serde(default)]
    pub lines: Vec<LineStyle>,
    /// A video background (file, marks, text area and its effect).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<PlateVideo>,
}

impl PlateStyle {
    /// The files the style uses (video, shape picture, font files), to
    /// be packed with it or pointed at their copies.
    pub fn files_mut(&mut self) -> Vec<&mut String> {
        let mut out: Vec<&mut String> = Vec::new();
        if let Some(v) = self.video.as_mut() {
            out.push(&mut v.path);
            out.push(&mut v.intro);
            out.push(&mut v.outro);
        }
        if let Some(i) = self.shape.image.as_mut() {
            out.push(i);
        }
        for l in &mut self.lines {
            if let Some(f) = l.style.font.as_mut() {
                let lower = f.to_ascii_lowercase();
                if [".ttf", ".otf", ".ttc"].iter().any(|e| lower.ends_with(e)) {
                    out.push(f);
                }
            }
        }
        out.retain(|p| !p.trim().is_empty());
        out
    }

    /// The design of plate `k` (`None`: not a plate).
    pub fn capture(name: &str, k: &ElementKind) -> Option<PlateStyle> {
        let ElementKind::Plate {
            fields, color, radius, shape, min_width, padding_x, padding_y, spacing, align, layout, valign, video, ..
        } = k
        else {
            return None;
        };
        Some(PlateStyle {
            name: name.into(),
            color: color.clone(),
            radius: *radius,
            shape: shape.clone(),
            min_width: *min_width,
            padding_x: *padding_x,
            padding_y: *padding_y,
            spacing: *spacing,
            align: *align,
            layout: *layout,
            valign: *valign,
            lines: fields
                .iter()
                .map(|f| LineStyle {
                    style: f.style.clone(),
                    align: f.align,
                    gap_before: f.gap_before,
                    overflow: f.overflow,
                    marquee_speed: f.marquee_speed,
                })
                .collect(),
            video: video.clone(),
        })
    }

    /// Redesign plate `k`; its lines keep their text. False: not a plate.
    pub fn apply(&self, k: &mut ElementKind) -> bool {
        let ElementKind::Plate {
            fields, color, radius, shape, min_width, padding_x, padding_y, spacing, align, layout, valign, video, ..
        } = k
        else {
            return false;
        };
        *color = self.color.clone();
        *radius = self.radius;
        *shape = self.shape.clone();
        *min_width = self.min_width;
        *padding_x = self.padding_x;
        *padding_y = self.padding_y;
        *spacing = self.spacing;
        *align = self.align;
        *layout = self.layout;
        *valign = self.valign;
        *video = self.video.clone();
        for (i, f) in fields.iter_mut().enumerate() {
            if let Some(l) = self.lines.get(i).or(self.lines.last()) {
                f.style = l.style.clone();
                f.align = l.align;
                f.gap_before = l.gap_before;
                f.overflow = l.overflow;
                f.marquee_speed = l.marquee_speed;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::PlateField;

    fn plate(texts: &[&str], color: &str) -> ElementKind {
        ElementKind::Plate {
            fields: texts.iter().enumerate().map(|(i, t)| PlateField::new("", t, 40.0 - i as f32 * 10.0, "#FFFFFF")).collect(),
            color: color.into(),
            radius: 0.0,
            shape: ShapeStyle::default(),
            width: Some(800.0),
            min_width: 0.0,
            padding_x: 24.0,
            padding_y: 14.0,
            spacing: 4.0,
            align: TextAlign::Left,
            layout: PlateLayout::Column,
            valign: VAlign::Center,
            fit: false,
            icon: None,
            video: None,
            auto_hide_s: None,
            cascade: None,
        }
    }

    #[test]
    fn a_saved_style_redesigns_another_plate_keeping_its_text() {
        let mut a = plate(&["Имя", "Должность"], "#C8102E");
        if let ElementKind::Plate { radius, shape, fields, .. } = &mut a {
            *radius = 12.0;
            shape.skew = -10.0;
            fields[1].style.italic = true;
        }
        let st = PlateStyle::capture("Мой", &a).unwrap();
        let mut b = plate(&["Иван", "Гость", "Москва"], "#000000");
        assert!(st.apply(&mut b));
        let ElementKind::Plate { fields, color, radius, shape, width, .. } = &b else { unreachable!() };
        assert_eq!((color.as_str(), *radius, shape.skew, *width), ("#C8102E", 12.0, -10.0, Some(800.0)));
        assert_eq!(fields.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Иван", "Гость", "Москва"]);
        // the third line repeats the last saved one
        assert!(fields[1].style.italic && fields[2].style.italic && !fields[0].style.italic);
        assert!(!st.apply(&mut ElementKind::Group { children: vec![] }));
    }

    #[test]
    fn a_style_carries_the_video_and_a_shape_style_removes_it() {
        let mut a = plate(&["Имя"], "#C8102E");
        let mut v = PlateVideo::new("plates/lower.webm");
        v.mark_a_ms = 1000;
        v.text_area = [100.0, 20.0, 600.0, 80.0];
        if let ElementKind::Plate { video, .. } = &mut a {
            *video = Some(v.clone());
        }
        let st = PlateStyle::capture("Видео", &a).unwrap();
        let json = serde_json::to_string(&st).unwrap();
        assert_eq!(serde_json::from_str::<PlateStyle>(&json).unwrap(), st);
        let mut b = plate(&["Иван"], "#000000");
        st.apply(&mut b);
        let ElementKind::Plate { video, .. } = &b else { unreachable!() };
        assert_eq!(video.as_ref(), Some(&v));
        PlateStyle::capture("Фигура", &plate(&["x"], "#000000")).unwrap().apply(&mut b);
        let ElementKind::Plate { video, .. } = &b else { unreachable!() };
        assert!(video.is_none());
    }
}
