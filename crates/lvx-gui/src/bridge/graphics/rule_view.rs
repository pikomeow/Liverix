//! How a display rule reads in the simplified editor: its timing mode, a
//! one-line summary for the folded card and the count of the rarely used
//! conditions behind "Ещё условия".

use chrono::NaiveTime;
use lvx_core::Dur;
use lvx_core::graphics::{GfxTiming, GraphicRule};

use crate::fmt::KINDS;

/// "Всегда", "От начала ролика", "В конце ролика", "В точное время".
pub const MODE_ALWAYS: i32 = 0;
pub const MODE_FROM_START: i32 = 1;
pub const MODE_END: i32 = 2;
pub const MODE_AT: i32 = 3;

const KIND_NAMES: [&str; 7] = ["передачи", "заставки", "реклама", "анонсы", "заполнение", "изображения", "потоки"];

/// The timing mode, in the order the evaluator checks the fields
/// (`lvx_core::graphics::eval::rule_window`).
pub fn mode(t: &GfxTiming) -> i32 {
    if !t.at.is_empty() {
        MODE_AT
    } else if t.last.is_some() {
        MODE_END
    } else if t.after_start.is_some() || t.duration.is_some() || t.every.is_some() || t.before_end.is_some() {
        MODE_FROM_START
    } else {
        MODE_ALWAYS
    }
}

/// Switch the timing to `mode`: fields of the other modes are cleared, and
/// an empty mode gets a starting value so it does not read back as another.
pub fn set_mode(t: &mut GfxTiming, m: i32) {
    if mode(t) == m {
        return;
    }
    match m {
        MODE_FROM_START => {
            t.at.clear();
            t.last = None;
            if t.after_start.is_none() && t.duration.is_none() && t.every.is_none() && t.before_end.is_none() {
                t.after_start = Some(Dur::ZERO);
            }
        }
        MODE_END => {
            t.at.clear();
            t.after_start = None;
            t.duration = None;
            t.every = None;
            t.last = Some(t.last.unwrap_or(Dur::secs(30)));
        }
        MODE_AT => {
            t.after_start = None;
            t.before_end = None;
            t.last = None;
            t.every = None;
            if t.at.is_empty() {
                t.at = vec![NaiveTime::from_hms_opt(12, 0, 0).unwrap_or_default()];
            }
        }
        _ => *t = GfxTiming::default(),
    }
}

fn hhmm(t: &NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// "через 00:00:10 на 00:00:08 · передачи · news".
pub fn summary(r: &GraphicRule) -> String {
    let t = &r.timing;
    let mut when: Vec<String> = Vec::new();
    match mode(t) {
        MODE_AT => {
            when.push(format!("в {}", t.at.iter().map(hhmm).collect::<Vec<_>>().join(", ")));
            when.push(format!("на {}", t.duration.unwrap_or(Dur::mins(1))));
        }
        MODE_END => {
            when.push(format!("последние {}", t.last.unwrap_or(Dur::ZERO)));
            if let Some(be) = t.before_end {
                when.push(format!("скрыть за {be} до конца"));
            }
        }
        MODE_FROM_START => {
            match t.after_start {
                Some(a) if a.ms() > 0 => when.push(format!("через {a}")),
                _ => when.push("с начала".into()),
            }
            when.push(t.duration.map(|d| format!("на {d}")).unwrap_or_else(|| "до конца".into()));
            if let Some(e) = t.every {
                when.push(format!("каждые {e}"));
            }
            if let Some(be) = t.before_end {
                when.push(format!("скрыть за {be} до конца"));
            }
        }
        _ => when.push("всегда".into()),
    }
    let mut parts = vec![when.join(" ")];
    let c = &r.conditions;
    let kinds: Vec<&str> = KINDS.iter().zip(KIND_NAMES).filter(|(k, _)| c.kinds.contains(k)).map(|(_, n)| n).collect();
    if !kinds.is_empty() {
        parts.push(kinds.join(", "));
    }
    if !c.categories.is_empty() {
        parts.push(c.categories.join(", "));
    }
    match (c.from, c.to) {
        (Some(f), Some(to)) => parts.push(format!("{}–{}", hhmm(&f), hhmm(&to))),
        (Some(f), None) => parts.push(format!("с {}", hhmm(&f))),
        (None, Some(to)) => parts.push(format!("до {}", hhmm(&to))),
        _ => {}
    }
    parts.join(" · ")
}

/// Filled-in fields behind "Ещё условия".
pub fn extra_count(r: &GraphicRule) -> i32 {
    let c = &r.conditions;
    [
        !c.exclude_categories.is_empty(),
        c.from.is_some() || c.to.is_some(),
        !c.media.is_empty(),
        !c.exclude_media.is_empty(),
        !c.blocks.is_empty(),
        !c.playlists.is_empty(),
        r.priority != 0,
    ]
    .iter()
    .filter(|x| **x)
    .count() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(timing: serde_json::Value) -> GraphicRule {
        serde_json::from_value(serde_json::json!({ "id": "r", "element": "e", "timing": timing })).unwrap()
    }

    #[test]
    fn mode_follows_the_evaluator_order() {
        assert_eq!(mode(&rule(serde_json::json!({})).timing), MODE_ALWAYS);
        assert_eq!(mode(&rule(serde_json::json!({ "after_start": "00:00:10" })).timing), MODE_FROM_START);
        assert_eq!(mode(&rule(serde_json::json!({ "before_end": "00:00:10" })).timing), MODE_FROM_START);
        assert_eq!(mode(&rule(serde_json::json!({ "last": "00:00:30", "after_start": "00:00:10" })).timing), MODE_END);
        assert_eq!(mode(&rule(serde_json::json!({ "at": ["12:00:00"], "last": "00:00:30" })).timing), MODE_AT);
    }

    #[test]
    fn switching_mode_clears_the_others_and_sticks() {
        let mut t = rule(serde_json::json!({ "after_start": "00:00:10", "duration": "00:00:08", "every": "00:05:00" })).timing;
        set_mode(&mut t, MODE_END);
        assert_eq!(mode(&t), MODE_END);
        assert_eq!(t.last, Some(Dur::secs(30)));
        assert!(t.after_start.is_none() && t.duration.is_none() && t.every.is_none());

        set_mode(&mut t, MODE_AT);
        assert_eq!(mode(&t), MODE_AT);
        assert!(t.last.is_none());
        assert_eq!(t.at.len(), 1);

        set_mode(&mut t, MODE_FROM_START);
        assert_eq!(mode(&t), MODE_FROM_START);
        assert!(t.at.is_empty());
        assert_eq!(t.after_start, Some(Dur::ZERO));

        set_mode(&mut t, MODE_ALWAYS);
        assert_eq!(mode(&t), MODE_ALWAYS);
    }

    #[test]
    fn same_mode_keeps_values() {
        let mut t = rule(serde_json::json!({ "after_start": "00:00:10", "duration": "00:00:08" })).timing;
        set_mode(&mut t, MODE_FROM_START);
        assert_eq!(t.after_start, Some(Dur::secs(10)));
        assert_eq!(t.duration, Some(Dur::secs(8)));
    }

    #[test]
    fn summary_reads_as_a_sentence() {
        let mut r = rule(serde_json::json!({ "after_start": "00:00:10", "duration": "00:00:08" }));
        r.conditions.kinds = vec![KINDS[0]];
        r.conditions.categories = vec!["news".into()];
        assert_eq!(summary(&r), "через 00:00:10 на 00:00:08 · передачи · news");
        assert_eq!(summary(&rule(serde_json::json!({}))), "всегда");
        assert_eq!(summary(&rule(serde_json::json!({ "last": "00:00:30" }))), "последние 00:00:30");
        assert_eq!(summary(&rule(serde_json::json!({ "at": ["12:00:00", "18:30:00"] }))), "в 12:00, 18:30 на 00:01:00");
    }

    #[test]
    fn extra_count_counts_hidden_fields() {
        let mut r = rule(serde_json::json!({}));
        assert_eq!(extra_count(&r), 0);
        r.priority = 5;
        r.conditions.blocks = vec!["b1".into()];
        assert_eq!(extra_count(&r), 2);
    }
}
