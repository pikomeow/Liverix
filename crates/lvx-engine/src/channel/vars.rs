//! Template variables available to graphics: `{title}`, `{next_title}`,
//! `{next_start}`, `{presenter}`, user variables, …

use std::collections::HashMap;

use lvx_core::project::ChannelData;
use lvx_core::rundown::RundownItem;

/// Build the variable map for the current moment.
pub fn build(
    data: &ChannelData,
    on_air: Option<&RundownItem>,
    next: Option<&RundownItem>,
    next_program: Option<&RundownItem>,
    user: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut v = data.graphics.vars.clone();
    v.insert("channel".into(), data.config.name.clone());
    if let Some(it) = on_air {
        v.insert("title".into(), it.title.clone());
        v.insert("category".into(), it.category.clone().unwrap_or_default());
        v.insert("block".into(), it.block_title.clone().unwrap_or_default());
        if let Some(m) = data.library.get(&it.media) {
            // music tags: {artist}, {track} (the tag's title), {album} …
            for (k, val) in &m.probe.tags {
                v.insert(if k == "title" { "track".into() } else { k.clone() }, val.clone());
            }
            for (k, val) in &m.meta {
                v.insert(k.clone(), val.clone());
            }
        }
        if let Some(b) = it.block.as_deref().and_then(|b| find_block_meta(data, b)) {
            for (k, val) in b {
                v.entry(k.clone()).or_insert_with(|| val.clone());
            }
        }
    }
    if let Some(n) = next {
        v.insert("next_title".into(), n.title.clone());
        v.insert("next_start".into(), n.start.format("%H:%M").to_string());
        item_vars(&mut v, data, "next", n);
    }
    if let Some(p) = next_program {
        v.insert("next_program".into(), p.block_title.clone().unwrap_or_else(|| p.title.clone()));
        v.insert("next_program_title".into(), p.title.clone());
        v.insert("next_program_start".into(), p.start.format("%H:%M").to_string());
        item_vars(&mut v, data, "next_program", p);
    }
    for (k, val) in user {
        v.insert(k.clone(), val.clone());
    }
    v
}

/// For each enabled rule that limits what it airs over (categories, kinds,
/// playlists, blocks), the `{next_*}` variables of the next item that meets
/// those limits, as `<rule>/next_title` and so on: a "next up" plate shown
/// only over, say, films names the next film, not the jingle between. The
/// compositor reads them for elements that rule shows.
pub fn rule_next(
    data: &ChannelData,
    rules: &[lvx_core::graphics::GraphicRule],
    on_air: Option<&RundownItem>,
    upcoming: &[&RundownItem],
    v: &mut HashMap<String, String>,
) {
    for r in rules.iter().filter(|r| r.enabled) {
        let c = &r.conditions;
        if c.categories.is_empty() && c.kinds.is_empty() && c.playlists.is_empty() && c.blocks.is_empty() {
            continue;
        }
        // no clock (`at: None`): the window and weekdays decide when the
        // plate shows, not which item it names; the rest of the item on air
        // (its next part after a break) is not "next"
        let found = upcoming.iter().find(|it| {
            on_air.is_none_or(|o| o.media != it.media)
                && c.matches(&lvx_core::rules::MatchCtx {
                    at: None,
                    category: it.category.as_deref(),
                    playlist: it.playlist.as_deref(),
                    block: it.block.as_deref(),
                    media: Some(it.media.as_str()),
                    kind: Some(it.kind),
                })
        });
        let mut own = HashMap::new();
        if let Some(n) = found {
            own.insert("next_title".to_string(), n.title.clone());
            own.insert("next_start".to_string(), n.start.format("%H:%M").to_string());
            item_vars(&mut own, data, "next", n);
        } else {
            // nothing of the kind ahead: say nothing rather than name another item
            own.insert("next_title".into(), String::new());
            own.insert("next_start".into(), String::new());
        }
        for (k, val) in own {
            v.insert(format!("{}/{k}", r.id), val);
        }
    }
}

/// `{prefix_category}`, `{prefix_block}`, `{prefix_end}`, `{prefix_duration}`,
/// `{prefix_date}` and every meta field of the item and its block as
/// `{prefix_<field>}` (say `{next_program_presenter}`), so a plate can
/// describe what comes next, not only what is on air.
fn item_vars(v: &mut HashMap<String, String>, data: &ChannelData, prefix: &str, it: &RundownItem) {
    let mut put = |k: &str, val: String| {
        v.insert(format!("{prefix}_{k}"), val);
    };
    put("category", it.category.clone().unwrap_or_default());
    put("block", it.block_title.clone().unwrap_or_default());
    put("end", it.end().format("%H:%M").to_string());
    put("duration", duration_text(it.duration_ms));
    put("date", it.start.format("%d.%m").to_string());
    put("kind", kind_text(it.kind).into());
    let mut meta: Vec<(&String, &String)> = Vec::new();
    if let Some(m) = data.library.get(&it.media) {
        meta.extend(m.meta.iter());
    }
    if let Some(b) = it.block.as_deref().and_then(|b| find_block_meta(data, b)) {
        // item fields win over the block's
        meta.extend(b.iter().filter(|(k, _)| data.library.get(&it.media).is_none_or(|m| !m.meta.contains_key(*k))));
    }
    for (k, val) in meta {
        v.entry(format!("{prefix}_{k}")).or_insert_with(|| val.clone());
    }
}

/// "1:30:00", "25:00" (mm:ss under an hour).
fn duration_text(ms: lvx_core::Ms) -> String {
    let s = (ms.max(0) + 500) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn kind_text(k: lvx_core::media::MediaKind) -> &'static str {
    use lvx_core::media::MediaKind as K;
    match k {
        K::Program => "Передача",
        K::Jingle => "Заставка",
        K::Ad => "Реклама",
        K::Promo => "Анонс",
        K::Filler => "Заполнение",
        K::Image => "Изображение",
        K::Stream => "Поток",
    }
}

fn find_block_meta<'a>(data: &'a ChannelData, block: &str) -> Option<&'a HashMap<String, String>> {
    data.schedules.schedules.iter().flat_map(|s| s.templates.iter()).flat_map(|t| t.blocks.iter()).find(|b| b.id == block).map(|b| &b.meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lvx_core::graphics::GraphicRule;
    use lvx_core::media::MediaKind;

    fn it(media: &str, title: &str, cat: &str, kind: MediaKind) -> RundownItem {
        let mut i: RundownItem = serde_json::from_value(serde_json::json!({
            "uid": media, "media": media, "title": title, "kind": "program", "origin": "main",
            "start": "2026-10-21T12:00:00", "duration_ms": 60000
        }))
        .expect("item");
        i.category = Some(cat.into());
        i.kind = kind;
        i
    }

    #[test]
    fn a_category_rule_names_the_next_item_of_its_category() {
        let data = ChannelData::new(".".into(), lvx_core::config::ChannelConfig::new("t"));
        let rule: GraphicRule = serde_json::from_value(serde_json::json!({
            "id": "films", "element": "next", "conditions": { "categories": ["Фильмы"] }
        }))
        .expect("rule");
        let open: GraphicRule = serde_json::from_value(serde_json::json!({ "id": "any", "element": "next" })).expect("rule");
        let on_air = it("a", "Фильм 1", "Фильмы", MediaKind::Program);
        let rest = it("a", "Фильм 1", "Фильмы", MediaKind::Program);
        let jingle = it("j", "Заставка", "Оформление", MediaKind::Jingle);
        let news = it("n", "Новости", "Новости", MediaKind::Program);
        let film = it("b", "Фильм 2", "Фильмы", MediaKind::Program);
        let upcoming = [&rest, &jingle, &news, &film];
        let mut v = HashMap::new();
        rule_next(&data, &[rule, open], Some(&on_air), &upcoming, &mut v);
        assert_eq!(v.get("films/next_title").map(String::as_str), Some("Фильм 2"));
        assert_eq!(v.get("films/next_category").map(String::as_str), Some("Фильмы"));
        assert!(!v.keys().any(|k| k.starts_with("any/")), "a rule without limits keeps the plain next item");
    }
}
