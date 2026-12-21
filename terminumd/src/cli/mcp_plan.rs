// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! `terminum mcp`'s plan tools (terminum-agents.md AC-97): what they ask and how they are described; terminumd keeps
//! the plan (agentapi.rs).

use serde_json::{json, Map, Value};

use crate::plans::rules::{self, STATUSES};

/// `v`'s string field `k`, cleaned (rules::clean), of at most `max` characters (None: absent
/// or null).
fn opt_text(v: &Value, k: &str, max: usize, at: &str) -> Result<Option<String>, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => match rules::clean(s) {
            c if c.is_empty() => Err(format!("{at}{k} is empty")),
            c if c.chars().count() > max => Err(format!("{at}{k} is over {max} characters")),
            c => Ok(Some(c)),
        },
        Some(_) => Err(format!("{at}{k} must be a string")),
    }
}

fn need_text(v: &Value, k: &str, max: usize, at: &str) -> Result<String, String> {
    opt_text(v, k, max, at)?.ok_or_else(|| format!("{at}{k} is required"))
}

fn one_of(v: &Value, k: &str, allowed: &[&str], at: &str) -> Result<Option<String>, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if allowed.contains(&s.as_str()) => Ok(Some(s.clone())),
        Some(other) => Err(format!("{at}{k} {other} is not one of {}", allowed.join(", "))),
    }
}

/// The list `k` of `v` with `min`–`max` objects.
fn list<'a>(v: &'a Value, k: &str, min: usize, max: usize, empty: &str) -> Result<&'a Vec<Value>, String> {
    let a = v.get(k).and_then(Value::as_array).ok_or_else(|| format!("{k} must be a list of {min}–{max} objects ({empty})"))?;
    if a.is_empty() {
        return Err(format!("{k} is empty: {empty}"));
    }
    if a.len() > max {
        return Err(format!("{k} has {} entries, at most {max}", a.len()));
    }
    if let Some(i) = a.iter().position(|x| !x.is_object()) {
        return Err(format!("{k}[{i}] must be an object"));
    }
    Ok(a)
}

fn put(m: &mut Map<String, Value>, k: &str, v: Option<String>) {
    if let Some(v) = v {
        m.insert(k.into(), json!(v));
    }
}

/// A plan tool's arguments as terminumd gets them, or why they are refused. update_session_plan's items may be left
/// out: terminumd then keeps the stored plan's and takes the rest, or says that there is no plan yet.
pub(super) fn checked(tool: &str, args: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    match tool {
        "update_session_plan" => {
            if args.get("items").is_some_and(|items| !items.is_null()) {
                let items = list(args, "items", 1, rules::ITEMS_MOST, "send the whole plan, every item with its status")?;
                let mut kept = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let at = format!("items[{i}].");
                    let text = need_text(it, "text", rules::ITEM_TEXT, &at)?;
                    let status = one_of(it, "status", &STATUSES, &at)?.ok_or_else(|| format!("{at}status is required: one of {}", STATUSES.join(", ")))?;
                    kept.push(json!({"text": text, "status": status}));
                }
                out.insert("items".into(), Value::Array(kept));
            }
            put(&mut out, "doing", opt_text(args, "doing", rules::DOING, "")?);
            put(&mut out, "title", opt_text(args, "title", rules::TITLE, "")?);
            match args.get("eta_minutes") {
                None | Some(Value::Null) => {}
                Some(v) => match rules::eta_minutes(v) {
                    Some(m) => { out.insert("eta_minutes".into(), json!(m)); }
                    None => return Err(format!("eta_minutes {v} is not a whole number of minutes from 1 to {}", rules::ETA_MOST)),
                },
            }
            if out.is_empty() {
                return Err(NOTHING.into());
            }
        }
        "get_session_plan" => {}
        other => return Err(format!("unknown tool {other}")),
    }
    Ok(Value::Object(out))
}

/// What a call with nothing to store is told.
pub const NOTHING: &str = "Give items (the whole plan: [{text, status}]), or doing, eta_minutes or title to change those of the stored plan.";

/// The plan tools' definitions.
pub(super) fn tools() -> Vec<Value> {
    let tool = |name: &str, title: &str, description: &str, properties: Value| {
        json!({"name": name, "title": title, "description": description, "annotations": super::mcp::hints(name.starts_with("get_"), true),
               "inputSchema": {"type": "object", "properties": properties, "required": []}})
    };
    vec![
        tool("update_session_plan", "Update the session's plan",
            "Store this session's plan, which terminum shows to the user. items: the whole plan each call, never a patch, every item {text, status: pending, in_progress, completed or blocked}. Without items the stored plan keeps its own (as it does when you keep a plan in your own plan tool) and only doing, eta_minutes and title change. doing: the current step. eta_minutes: your estimate of the minutes left (1–1440, omit when finished).",
            json!({
                "items": {"type": "array", "minItems": 1, "maxItems": rules::ITEMS_MOST, "description": "The whole plan, in order.",
                    "items": {"type": "object", "required": ["text", "status"], "properties": {
                        "text": {"type": "string", "minLength": 1, "maxLength": rules::ITEM_TEXT},
                        "status": {"type": "string", "enum": STATUSES}}}},
                "doing": {"type": "string", "maxLength": rules::DOING, "description": "The current step."},
                "eta_minutes": {"type": "integer", "minimum": 1, "maximum": rules::ETA_MOST},
                "title": {"type": "string", "maxLength": rules::TITLE}})),
        tool("get_session_plan", "Get the session's plan",
            "This session's plan as terminum stores it: [x] completed, [>] in progress, [ ] pending, [!] blocked.",
            json!({})),
    ]
}
