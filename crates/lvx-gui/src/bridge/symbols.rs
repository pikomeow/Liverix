//! Icon picker of folders and categories: search over the packed Material
//! Symbols ([`crate::symbols`]) and their pictures, made once per name.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::{ComponentHandle, Image, Model, SharedString};

use super::vec_model;
use crate::shell::{AppWindow, IconChoice, IconSet};
use crate::symbols::symbols;

/// Icons added to the grid at a time ("Ещё" adds the next page).
const PAGE: usize = 240;

thread_local! {
    static PICTURES: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    /// Names found by the last search.
    static FOUND: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Picture of a symbol by name; an empty image for "" or an unknown name.
pub fn picture(name: &str) -> Image {
    if name.is_empty() {
        return Image::default();
    }
    PICTURES.with(|p| {
        if let Some(img) = p.borrow().get(name) {
            return img.clone();
        }
        let img = symbols().get(name).and_then(|s| Image::load_from_svg_data(s.svg().as_bytes()).ok()).unwrap_or_default();
        p.borrow_mut().insert(name.to_string(), img.clone());
        img
    })
}

fn choices(names: &[&str]) -> Vec<IconChoice> {
    names.iter().map(|n| IconChoice { name: SharedString::from(*n), icon: picture(n) }).collect()
}

pub fn connect(ui: &AppWindow) {
    let g = ui.global::<IconSet>();
    g.on_icon(|name| picture(&name));
    let w = ui.as_weak();
    g.on_search(move |query| {
        let Some(ui) = w.upgrade() else { return };
        let names: Vec<&'static str> = symbols().search(&query).into_iter().map(|s| s.name.as_str()).collect();
        let first = &names[..names.len().min(PAGE)];
        let g = ui.global::<IconSet>();
        g.set_total(names.len() as i32);
        g.set_shown(first.len() as i32);
        g.set_found(vec_model(choices(first)));
        FOUND.with(|f| *f.borrow_mut() = names);
    });
    let w = ui.as_weak();
    g.on_more(move || {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<IconSet>();
        let from = g.get_shown().max(0) as usize;
        let next = FOUND.with(|f| {
            let f = f.borrow();
            f[from.min(f.len())..(from + PAGE).min(f.len())].to_vec()
        });
        if next.is_empty() {
            return;
        }
        let model = g.get_found();
        let mut rows: Vec<IconChoice> = model.iter().collect();
        rows.extend(choices(&next));
        g.set_shown(rows.len() as i32);
        g.set_found(vec_model(rows));
    });
}
