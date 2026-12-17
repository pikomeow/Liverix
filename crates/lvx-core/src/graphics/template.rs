//! Text templates with `{placeholders}` and item timing helpers.

use std::collections::HashMap;

use crate::rundown::RundownItem;
use crate::{Ms, WallTime, diff_ms};

/// How deep values that hold placeholders themselves are expanded (the
/// ticker text set to `Срочно: {anons}`); a loop of variables stops here.
const NESTED: u8 = 3;

/// Replace `{key}` placeholders using `vars`. Unknown keys become empty.
/// A value with placeholders of its own (a variable set to text with
/// `{title}`) is expanded too; there an unknown `{…}` stays as it is, so a
/// title with braces in it is shown unchanged.
pub fn render_template(tpl: &str, vars: &HashMap<String, String>) -> String {
    render(tpl, vars, NESTED, false)
}

fn render(tpl: &str, vars: &HashMap<String, String>, depth: u8, keep_unknown: bool) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(s) = rest.find('{') {
        out.push_str(&rest[..s]);
        match rest[s..].find('}') {
            Some(e) => {
                let key = &rest[s + 1..s + e];
                match vars.get(key) {
                    Some(v) if depth > 0 && v.contains('{') => out.push_str(&render(v, vars, depth - 1, true)),
                    Some(v) => out.push_str(v),
                    None if keep_unknown => out.push_str(&rest[s..=s + e]),
                    None => {}
                }
                rest = &rest[s + e + 1..];
            }
            None => {
                out.push_str(&rest[s..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// `tpl` with each `{key}` that has a `scope/key` variable pointed at it,
/// so an element shown by a rule reads that rule's own values (its next
/// item of the right category, say).
pub fn scope_template(tpl: &str, vars: &HashMap<String, String>, scope: &str) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(s) = rest.find('{') {
        out.push_str(&rest[..s]);
        match rest[s..].find('}') {
            Some(e) => {
                let key = &rest[s + 1..s + e];
                let scoped = format!("{scope}/{key}");
                out.push('{');
                out.push_str(if vars.contains_key(&scoped) { &scoped } else { key });
                out.push('}');
                rest = &rest[s + e + 1..];
            }
            None => {
                out.push_str(&rest[s..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Remaining / elapsed helpers for the current item.
pub fn item_times(item: &RundownItem, actual_start: WallTime, now: WallTime) -> (Ms, Ms) {
    let elapsed = diff_ms(now, actual_start).max(0);
    (elapsed, (item.duration_ms - elapsed).max(0))
}
