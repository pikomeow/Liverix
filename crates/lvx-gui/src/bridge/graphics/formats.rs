//! Frame formats in the graphics editor: the same graphics laid out for a
//! vertical (9:16), square or 4:3 frame. Switching to a format puts its
//! placements into the draft; they fold back into the format on saving
//! and switching back ([`GraphicsConfig::fold_format`]).

use slint::ComponentHandle;

use lvx_core::graphics::{FrameFormat, GraphicsConfig, SafeZone};

use super::{Ctx, refresh, render, s};
use crate::bridge::vec_model;
use crate::shell::Gfx;

/// Size of the format being laid out.
pub fn size(c: &Ctx) -> Option<(u32, u32)> {
    let id = c.gfx.format.as_deref()?;
    let f = c.gfx.draft.as_ref()?.format(id)?;
    Some((f.width.max(1), f.height.max(1)))
}

/// Element `id` is left out of the format being laid out.
pub fn hides(c: &Ctx, id: &str) -> bool {
    current(c).is_some_and(|f| f.hidden.iter().any(|h| h == id))
}

fn current(c: &Ctx) -> Option<&FrameFormat> {
    c.gfx.draft.as_ref()?.format(c.gfx.format.as_deref()?)
}

/// Grid cell in frame px: 18 rows of a 1080 frame, 60 px.
pub fn grid_step(fw: f32, fh: f32) -> f32 {
    (fw.min(fh) / 18.0).round().max(4.0)
}

/// `main` as the draft shows it now (in the current format's layout).
pub fn project(c: &Ctx, main: GraphicsConfig) -> GraphicsConfig {
    match c.gfx.format.as_deref() {
        Some(id) if main.format(id).is_some() => main.with_format_placements(id),
        _ => main,
    }
}

/// Take `main` as the draft, laid out in the current format if it still
/// has it.
pub fn adopt(c: &mut Ctx, main: GraphicsConfig) {
    if c.gfx.format.as_deref().is_some_and(|id| main.format(id).is_none()) {
        c.gfx.format = None;
    }
    c.gfx.draft = Some(project(c, main.clone()));
    c.gfx.base = c.gfx.format.is_some().then_some(main);
}

/// Lay out format `id` (`None`: the main frame). The undo history belongs
/// to one layout and starts anew.
fn switch(c: &mut Ctx, id: Option<String>) {
    let Some(main) = c.gfx.main_draft() else { return };
    if c.gfx.format == id {
        return;
    }
    c.gfx.format = id;
    adopt(c, main);
    c.gfx.history = Default::default();
    c.gfx.last_edit = None;
    c.gfx.layered = None;
    c.gfx.force_render = true;
    refresh(c);
    render(c);
}

/// Presets the graphics has no format for yet.
fn missing(main: &GraphicsConfig) -> Vec<FrameFormat> {
    FrameFormat::PRESETS
        .iter()
        .filter(|p| !main.formats.iter().any(|f| f.id == p.0))
        .map(|&(id, name, width, height)| FrameFormat { id: id.into(), name: name.into(), width, height, ..Default::default() })
        .collect()
}

/// Format picker (formats, then presets to add), safe-zone choice and the
/// "left out here" switch of the selected element.
pub fn show(c: &mut Ctx) {
    let Some(ui) = c.window() else { return };
    let g = ui.global::<Gfx>();
    let main = c.gfx.main_draft().unwrap_or_default();
    let (cw, ch) = channel_size(c);
    // names only: the picker is narrow, the size is on the canvas
    let mut names = vec![s(format!("Основной {cw}×{ch}"))];
    names.extend(main.formats.iter().map(|f| s(if f.name.trim().is_empty() { f.label() } else { f.name.trim().to_string() })));
    let formats = main.formats.len();
    names.extend(missing(&main).iter().map(|p| s(format!("＋ {}", p.name))));
    g.set_formats(vec_model(names));
    g.set_format_count(formats as i32);
    let index = c.gfx.format.as_deref().and_then(|id| main.formats.iter().position(|f| f.id == id)).map_or(0, |i| i + 1);
    g.set_format(index as i32);
    g.set_format_active(c.gfx.format.is_some());
    let (fw, fh) = super::frame(c);
    g.set_grid_step(grid_step(fw, fh));
    let e = c.gfx.selected.and_then(|i| c.gfx.draft.as_ref()?.elements.get(i));
    g.set_p_safe(match e.and_then(|e| e.placement.safe) {
        None => 0,
        Some(SafeZone::Action) => 1,
        Some(SafeZone::Title) => 2,
    });
    g.set_p_format_hidden(e.is_some_and(|e| hides(c, &e.id)));
}

fn channel_size(c: &Ctx) -> (u32, u32) {
    let v = c.channel_config.as_ref().map(|c| &c["video"]);
    v.and_then(|v| Some((v["width"].as_u64()? as u32, v["height"].as_u64()? as u32))).unwrap_or((1920, 1080))
}

pub fn connect(g: &Gfx) {
    g.on_format_changed(|i| super::with(move |c| picked(c, i.max(0) as usize)));
    g.on_format_remove(|| super::with(remove_current));
    g.on_format_hidden_toggled(|| super::with(toggle_hidden));
    g.on_safe_changed(|i| super::with(move |c| set_safe(c, i)));
}

pub fn picked(c: &mut Ctx, i: usize) {
    let Some(main) = c.gfx.main_draft() else { return };
    if i == 0 {
        return switch(c, None);
    }
    if let Some(f) = main.formats.get(i - 1) {
        return switch(c, Some(f.id.clone()));
    }
    // a preset to add: laid out as the main frame to start with
    let Some(p) = missing(&main).into_iter().nth(i - 1 - main.formats.len()) else { return };
    let id = p.id.clone();
    let name = p.label();
    super::mutate(c, None, move |cfg| cfg.formats.push(p));
    switch(c, Some(id));
    c.toast(&format!("Добавлен формат «{name}»: расставьте элементы для него"), false);
}

fn remove_current(c: &mut Ctx) {
    let Some(f) = current(c).cloned() else { return };
    let text =
        format!("Формат «{}» и расстановка элементов в нём будут удалены. Выход в таком формате покажет основную раскладку.", f.label());
    c.ask("Удалить формат?", &text, "Удалить", move |c: &mut Ctx| {
        switch(c, None);
        let id = f.id.clone();
        super::mutate(c, None, move |cfg| cfg.formats.retain(|x| x.id != id));
        refresh(c);
        render(c);
    });
}

fn toggle_hidden(c: &mut Ctx) {
    let (Some(fid), Some(i)) = (c.gfx.format.clone(), c.gfx.selected) else { return };
    let Some(eid) = c.gfx.draft.as_ref().and_then(|d| d.elements.get(i)).map(|e| e.id.clone()) else { return };
    super::mutate(c, None, move |cfg| {
        if let Some(f) = cfg.formats.iter_mut().find(|f| f.id == fid) {
            if let Some(at) = f.hidden.iter().position(|h| *h == eid) {
                f.hidden.remove(at);
            } else {
                f.hidden.push(eid);
            }
        }
    });
    refresh(c);
}

fn set_safe(c: &mut Ctx, i: i32) {
    let Some(at) = c.gfx.selected else { return };
    let (fw, fh) = super::frame(c);
    let zone = match i {
        1 => Some(SafeZone::Action),
        2 => Some(SafeZone::Title),
        _ => None,
    };
    let Some(cfg) = c.gfx.draft.clone() else { return };
    let Some(e) = cfg.elements.get(at) else { return };
    if e.placement.safe == zone {
        return;
    }
    // the element stays where it is: its margins are recounted
    let id = e.id.clone();
    let r = crate::logic::placement::rect_in(e, crate::logic::placement::region_of(&cfg, &id, fw, fh));
    let mut moved = cfg.clone();
    moved.elements[at].placement.safe = zone;
    let region = crate::logic::placement::region_of(&moved, &id, fw, fh);
    let p = crate::logic::placement::placement_in(moved.elements[at].placement.clone(), r, region);
    super::mutate(c, None, move |cfg| {
        if let Some(e) = cfg.elements.get_mut(at) {
            e.placement = p;
        }
    });
    refresh(c);
}
