//! Static checks of insertion rules: conflicts between rules, broken
//! references, dependencies, human-readable summaries.

use std::collections::HashSet;

use lvx_core::rules::{Conditions, InsertAction, InsertionRule, RuleSet, Trigger};

pub fn trigger_text(t: &Trigger) -> String {
    match t {
        Trigger::EveryNItems { n } => format!("каждые {n} ролика"),
        Trigger::EveryMinutes { minutes } => format!("каждые {minutes} мин"),
        Trigger::Hourly { minute, second } => format!("каждый час в :{minute:02}:{second:02}"),
        Trigger::BroadcastStart => "в начале эфира".into(),
        Trigger::BroadcastEnd => "в конце эфира".into(),
        Trigger::BlockStart => "в начале блока".into(),
        Trigger::BlockEnd => "в конце блока".into(),
        Trigger::BetweenBlocks => "между блоками".into(),
        Trigger::AfterCategory { category } => format!("после «{category}»"),
        Trigger::BeforeCategory { category } => format!("перед «{category}»"),
        Trigger::AfterMedia { items } if items.len() == 1 => format!("после «{}»", items[0]),
        Trigger::AfterMedia { items } => format!("после одного из {} роликов", items.len()),
        Trigger::AfterPlaylist { playlist } => format!("после плейлиста «{playlist}»"),
        Trigger::AtTimes { times } => {
            let t: Vec<String> = times.iter().map(|t| t.format("%H:%M:%S").to_string()).collect();
            format!("в {}", if t.is_empty() { "—".into() } else { t.join(", ") })
        }
    }
}

pub fn action_text(a: &InsertAction) -> String {
    match a {
        InsertAction::Jingle { category, items } => match (category, items.is_empty()) {
            (Some(c), _) => format!("заставка из «{c}»"),
            (None, false) => format!("заставка: {}", items.join(", ")),
            (None, true) => "заставка (не выбрана)".into(),
        },
        InsertAction::AdBreak { ad_break } => format!("рекламный блок «{ad_break}»"),
        InsertAction::Promos { count, .. } => format!("анонсы × {count}"),
        InsertAction::Media { items } => format!("ролик: {}", items.join(", ")),
        InsertAction::Scene { items, duration, until, .. } => {
            let what = match items.len() {
                0 => "любая сцена".to_string(),
                1 => format!("сцена «{}»", items[0]),
                n => format!("одна из {n} сцен"),
            };
            use lvx_core::rules::SceneEnd;
            match (until, duration) {
                (Some(SceneEnd::AtTimes { times }), _) => {
                    format!("{what} до {}", times.iter().map(|t| t.format("%H:%M:%S").to_string()).collect::<Vec<_>>().join(" / "))
                }
                (Some(SceneEnd::Round { minutes: 60 }), _) => format!("{what} до целого часа"),
                (Some(SceneEnd::Round { minutes: 1 }), _) => format!("{what} до целой минуты"),
                (Some(SceneEnd::Round { minutes }), _) => format!("{what} до кратного {minutes} мин"),
                (Some(SceneEnd::NextFixed), _) => format!("{what} до передачи с точным временем"),
                (None, Some(d)) => format!("{what} на {d}"),
                (None, None) => what,
            }
        }
    }
}

/// Kind id for icons / colors (jingle, ad, promo, program).
pub fn action_kind(a: &InsertAction) -> &'static str {
    match a {
        InsertAction::Jingle { .. } => "jingle",
        InsertAction::AdBreak { .. } => "ad",
        InsertAction::Promos { .. } => "promo",
        InsertAction::Media { .. } => "program",
        InsertAction::Scene { .. } => "scene",
    }
}

/// Which screen a rule belongs to: "ads", "scenes" or "jingles".
pub fn rule_scope(r: &InsertionRule) -> &'static str {
    match r.action {
        InsertAction::AdBreak { .. } | InsertAction::Promos { .. } => "ads",
        InsertAction::Scene { .. } => "scenes",
        _ => "jingles",
    }
}

fn overlap(a: &[String], b: &[String]) -> bool {
    a.is_empty() || b.is_empty() || a.iter().any(|x| b.contains(x))
}

fn conditions_overlap(a: &Conditions, b: &Conditions) -> bool {
    overlap(&a.categories, &b.categories)
        && overlap(&a.blocks, &b.blocks)
        && overlap(&a.playlists, &b.playlists)
        && (a.weekdays.is_empty() || b.weekdays.is_empty() || a.weekdays.iter().any(|d| b.weekdays.contains(d)))
}

/// Problems of rule `i` (empty = fine). `categories` are known library categories.
pub fn problems(set: &RuleSet, i: usize, categories: &HashSet<String>) -> Vec<String> {
    let Some(r) = set.rules.get(i) else { return vec![] };
    let mut out = Vec::new();
    match &r.trigger {
        Trigger::EveryNItems { n } if *n == 0 => out.push("Триггер: число роликов должно быть больше нуля".into()),
        Trigger::EveryMinutes { minutes } if *minutes <= 0.0 => out.push("Триггер: интервал должен быть больше нуля".into()),
        Trigger::AfterCategory { category } | Trigger::BeforeCategory { category } if category.trim().is_empty() => {
            out.push("Триггер: не указана категория".into())
        }
        Trigger::AfterMedia { items } if items.is_empty() => out.push("Триггер: не выбраны ролики, после которых вставлять".into()),
        Trigger::AfterPlaylist { playlist } if playlist.trim().is_empty() => out.push("Триггер: не выбран плейлист".into()),
        Trigger::AtTimes { times } if times.is_empty() => out.push("Триггер: не указано время".into()),
        _ => {}
    }
    match &r.action {
        InsertAction::AdBreak { ad_break } if ad_break.trim().is_empty() => out.push(if set.ad_breaks.is_empty() {
            "Не выбран рекламный блок: сначала создайте его на вкладке «Рекламные блоки»".into()
        } else {
            "Не выбран рекламный блок".into()
        }),
        InsertAction::AdBreak { ad_break } if !set.ad_breaks.iter().any(|b| &b.id == ad_break) => {
            out.push(format!("Рекламный блок «{ad_break}» не найден"))
        }
        InsertAction::Jingle { category: None, items } if items.is_empty() => {
            out.push("Не выбраны заставки: укажите категорию или ролики".into())
        }
        InsertAction::Jingle { category: Some(c), .. } if !categories.is_empty() && !categories.contains(c) => {
            out.push(format!("В медиатеке нет категории «{c}»"))
        }
        InsertAction::Media { items } if items.is_empty() => out.push("Не выбраны ролики".into()),
        InsertAction::Scene { duration: Some(d), .. } if d.ms() <= 0 => out.push("Длительность сцены должна быть больше нуля".into()),
        _ => {}
    }
    if let (Some(f), Some(t)) = (r.conditions.from, r.conditions.to)
        && f == t
    {
        out.push("Условие времени: начало и конец совпадают".into());
    }
    if r.enabled {
        for (j, o) in set.rules.iter().enumerate() {
            if j == i || !o.enabled {
                continue;
            }
            let same_group = r.group.is_some() && r.group == o.group;
            if !same_group && o.trigger == r.trigger && o.priority == r.priority && conditions_overlap(&r.conditions, &o.conditions) {
                out.push(format!(
                    "Конфликт с «{}»: одинаковый триггер и приоритет — порядок срабатывания не определён. Задайте разный приоритет или общую группу.",
                    if o.name.is_empty() { &o.id } else { &o.name }
                ));
            }
        }
    }
    out
}

/// Related rules / objects of rule `i`.
pub fn dependencies(set: &RuleSet, i: usize) -> Vec<String> {
    let Some(r) = set.rules.get(i) else { return vec![] };
    let mut out = Vec::new();
    if let Some(g) = &r.group {
        let others: Vec<String> = set
            .rules
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != i && o.group.as_deref() == Some(g))
            .map(|(_, o)| if o.name.is_empty() { o.id.clone() } else { o.name.clone() })
            .collect();
        if others.is_empty() {
            out.push(format!("Группа «{g}»: других правил нет"));
        } else {
            out.push(format!("Группа «{g}» (срабатывает одно из): {}", others.join(", ")));
        }
    }
    if let InsertAction::AdBreak { ad_break } = &r.action {
        let used: Vec<String> = set
            .rules
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != i && matches!(&o.action, InsertAction::AdBreak { ad_break: b } if b == ad_break))
            .map(|(_, o)| if o.name.is_empty() { o.id.clone() } else { o.name.clone() })
            .collect();
        out.push(if used.is_empty() {
            format!("Использует рекламный блок «{ad_break}»")
        } else {
            format!("Рекламный блок «{ad_break}» также используют: {}", used.join(", "))
        });
    }
    out
}

/// Unique id for a new rule.
pub fn new_id(set: &RuleSet, base: &str) -> String {
    let mut n = set.rules.len() + 1;
    loop {
        let id = format!("{base}-{n}");
        if !set.rules.iter().any(|r| r.id == id) {
            return id;
        }
        n += 1;
    }
}

/// Folded "Условия" section: "передачи · только news · Пн, Вт · 18:00–23:00".
pub fn conditions_summary(c: &Conditions) -> String {
    const KIND_NAMES: [&str; 7] = ["передачи", "заставки", "реклама", "анонсы", "заполнение", "изображения", "потоки"];
    const DAYS: [&str; 7] = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
    let mut parts: Vec<String> = Vec::new();
    let kinds: Vec<&str> =
        crate::fmt::KINDS.iter().zip(KIND_NAMES).filter(|(k, _)| c.kinds.contains(k)).map(|(_, n)| n).collect();
    if !kinds.is_empty() {
        parts.push(kinds.join(", "));
    }
    if !c.categories.is_empty() {
        parts.push(format!("только {}", c.categories.join(", ")));
    }
    if !c.exclude_categories.is_empty() {
        parts.push(format!("кроме {}", c.exclude_categories.join(", ")));
    }
    if !c.weekdays.is_empty() && c.weekdays.len() < 7 {
        let mut d = c.weekdays.clone();
        d.sort();
        parts.push(d.iter().filter_map(|d| DAYS.get((*d as usize).wrapping_sub(1))).copied().collect::<Vec<_>>().join(", "));
    }
    let hm = |t: &chrono::NaiveTime| t.format("%H:%M").to_string();
    match (&c.from, &c.to) {
        (Some(f), Some(t)) => parts.push(format!("{}–{}", hm(f), hm(t))),
        (Some(f), None) => parts.push(format!("с {}", hm(f))),
        (None, Some(t)) => parts.push(format!("до {}", hm(t))),
        _ => {}
    }
    let more = [!c.blocks.is_empty(), !c.playlists.is_empty(), !c.exclude_media.is_empty(), !c.media.is_empty()]
        .iter()
        .filter(|x| **x)
        .count();
    if more > 0 {
        parts.push(format!("ещё фильтров: {more}"));
    }
    if parts.is_empty() { "без ограничений".into() } else { parts.join(" · ") }
}

/// Folded "Ограничения" section: "случайно · без повтора · приоритет 5".
pub fn limits_summary(r: &InsertionRule) -> String {
    let mut parts: Vec<String> =
        vec![if r.select == lvx_core::rules::SelectMode::Random { "случайно" } else { "по очереди" }.into()];
    if r.no_repeat {
        parts.push("без повтора подряд".into());
    }
    if r.probability < 1.0 {
        parts.push(format!("вероятность {}%", (r.probability * 100.0).round()));
    }
    if r.priority != 0 {
        parts.push(format!("приоритет {}", r.priority));
    }
    if let Some(g) = r.group.as_ref().filter(|g| !g.is_empty()) {
        parts.push(format!("группа {g}"));
    }
    if r.optional {
        parts.push("можно пропустить".into());
    }
    if r.skip_on_manual {
        parts.push("не в ручном режиме".into());
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lvx_core::rules::SelectMode;

    fn rule(id: &str, trigger: Trigger, priority: i32) -> InsertionRule {
        InsertionRule {
            time_conflict: Default::default(),
            id: id.into(),
            name: id.into(),
            enabled: true,
            trigger,
            action: InsertAction::Jingle { category: Some("idents".into()), items: vec![] },
            conditions: Default::default(),
            select: SelectMode::Random,
            probability: 1.0,
            no_repeat: true,
            priority,
            group: None,
            optional: true,
            skip_on_manual: true,
        }
    }

    #[test]
    fn detects_conflicts_and_respects_groups() {
        let mut set = RuleSet::default();
        set.rules.push(rule("a", Trigger::BlockStart, 0));
        set.rules.push(rule("b", Trigger::BlockStart, 0));
        let cats: HashSet<String> = ["idents".to_string()].into();
        assert_eq!(problems(&set, 0, &cats).len(), 1);
        set.rules[0].group = Some("g".into());
        set.rules[1].group = Some("g".into());
        assert!(problems(&set, 0, &cats).is_empty());
        assert!(dependencies(&set, 0)[0].contains("b"));
    }

    #[test]
    fn detects_broken_references() {
        let mut set = RuleSet::default();
        let mut r = rule("a", Trigger::EveryNItems { n: 0 }, 0);
        r.action = InsertAction::AdBreak { ad_break: "nope".into() };
        set.rules.push(r);
        let p = problems(&set, 0, &HashSet::new());
        assert_eq!(p.len(), 2);
        assert_eq!(new_id(&set, "rule"), "rule-2");
    }

    #[test]
    fn summaries_of_folded_sections() {
        let mut r = rule("a", Trigger::BlockStart, 0);
        assert_eq!(conditions_summary(&r.conditions), "без ограничений");
        r.conditions.kinds = vec![crate::fmt::KINDS[0]];
        r.conditions.categories = vec!["news".into()];
        r.conditions.weekdays = vec![2, 1];
        r.conditions.blocks = vec!["b".into()];
        assert_eq!(conditions_summary(&r.conditions), "передачи · только news · Пн, Вт · ещё фильтров: 1");
        r.optional = false;
        r.skip_on_manual = false;
        r.priority = 5;
        assert_eq!(limits_summary(&r), "случайно · без повтора подряд · приоритет 5");
    }
}
