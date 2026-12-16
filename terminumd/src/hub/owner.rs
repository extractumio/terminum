// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-307, AC-309, AC-310, AC-311. Owner-only commands and conversation views.
use super::{
    BAD, Event, Fault, MISSING, Reply, STALE, StatusCode, crypto, ensure,
    model::{self, Request, line},
    new_id, ok,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cmp::Reverse;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Add {
        label: String,
        kind: String,
    },
    Limit {
        id: String,
        ceiling: u8,
    },
    Revoke {
        id: String,
    },
    Delete {
        id: String,
    },
    List {
        #[serde(default)]
        query: String,
        #[serde(default)]
        source: String,
        #[serde(default)]
        view: String,
        #[serde(default)]
        offset: usize,
    },
    Thread {
        id: String,
        before: Option<i64>,
        focus: Option<String>,
    },
    Archive {
        id: String,
        on: bool,
    },
    Seen {
        ids: Vec<String>,
    },
    Dismiss {
        id: String,
    },
    Priority {
        id: String,
        priority: Option<u8>,
    },
    Answer {
        id: String,
        intent: String,
        value: String,
    },
}

pub(super) fn apply(db: &Connection, now: i64, action: Action) -> Reply {
    use Action::*;
    let changed =
        match action {
            Add { label, kind } => {
                ensure(
                    line(&label, 64)
                        && label.trim() == label
                        && matches!(kind.as_str(), "API" | "Slack" | "Jira" | "Gmail" | "Webhook"),
                )?;
                let token = crypto::random_hex::<32>();
                let id = new_id();
                let count = db.execute(
                    "INSERT INTO sources VALUES (?,?,?,?,2) ON CONFLICT(label) DO NOTHING",
                    params![id, label, kind, crypto::sha256_hex(token.as_bytes())],
                )?;
                if count == 0 {
                    return Err(Fault(StatusCode::CONFLICT, "Connection name already used."));
                }
                return ok(json!({"id":id,"token":token}));
            }
            Limit { id, ceiling } => {
                ensure(ceiling <= 3)?;
                db.execute(
                    "UPDATE sources SET ceiling=? WHERE id=? AND verifier IS NOT NULL",
                    params![ceiling, id],
                )?
            }
            Revoke { id } => {
                db.execute(
                    "UPDATE messages SET state='cancelled' WHERE source=? AND state='pending'",
                    [&id],
                )?;
                db.execute("UPDATE sources SET verifier=NULL WHERE id=?", [id])?
            }
            Delete { id } => db.execute("DELETE FROM sources WHERE id=? AND verifier IS NULL", [id])?,
            List {
                query,
                source,
                view,
                offset,
            } => return inbox(db, now, &query, &source, &view, offset),
            Thread { id, before, focus } => return history(db, &id, before, focus),
            Seen { ids } => {
                ensure(!ids.is_empty() && ids.len() <= 100)?;
                let mut stmt = db.prepare("UPDATE messages SET seen=1 WHERE id=?")?;
                for id in ids {
                    stmt.execute([id])?;
                }
                return ok(json!({}));
            }
            Dismiss { id } => {
                if db.execute(
                    "UPDATE messages SET state='cancelled',seen=1 WHERE id=? AND state='pending'",
                    [id],
                )? == 0
                {
                    return Err(STALE);
                }
                return ok(json!({}));
            }
            Archive { id, on } => {
                if on && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE thread=? AND (state='pending' OR delivery='unconfirmed'))",
                    [&id],
                    |r| r.get::<_, bool>(0),
                )? {
                    return Err(Fault(
                        StatusCode::CONFLICT,
                        "Resolve outstanding requests and deliveries before archiving.",
                    ));
                }
                db.execute("UPDATE threads SET archived=? WHERE id=?", params![on, id])?
            }
            Priority { id, priority } => {
                ensure(priority.is_none_or(|p| p <= 3))?;
                db.execute("UPDATE messages SET priority=? WHERE id=?", params![priority, id])?
            }
            Answer { id, intent, value } => return answer(db, now, &id, &intent, &value),
        };
    if changed == 0 {
        return Err(MISSING);
    }
    ok(json!({}))
}

fn answer(db: &Connection, now: i64, id: &str, intent: &str, value: &str) -> Reply {
    ensure(line(intent, 100) && !value.trim().is_empty() && value.len() <= 16384)?;
    let (state, payload, old, accepted) = db
        .query_row("SELECT state,payload,intent,answer FROM messages WHERE id=?", [id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .optional()?
        .ok_or(MISSING)?;
    if state == "answered" && old.as_deref() == Some(intent) {
        let saved: Value = serde_json::from_str(accepted.as_deref().ok_or(STALE)?).map_err(|_| STALE)?;
        if saved["value"] == value {
            return ok(saved);
        }
    }
    if state != "pending" {
        return Err(STALE);
    }
    let event: Event = serde_json::from_str(&payload).map_err(|_| BAD)?;
    match event.response {
        Request::Text => {}
        Request::Choice { choices } => ensure(choices.iter().any(|c| c.id == value))?,
        Request::None => return Err(STALE),
    }
    let saved = json!({"id":new_id(),"at":now,"value":value});
    db.execute(
        "UPDATE messages SET state='answered',seen=1,intent=?,answer=? WHERE id=?",
        params![intent, saved.to_string(), id],
    )?;
    ok(saved)
}

fn history(db: &Connection, id: &str, before: Option<i64>, focus: Option<String>) -> Reply {
    let mut q = db.prepare(
        "SELECT seq,id,payload,received,state,answer,delivery,seen FROM messages
        WHERE thread=?1 AND (seq IN (SELECT seq FROM messages WHERE thread=?1 AND seq<?2 ORDER BY seq DESC LIMIT 51)
        OR id=?3) ORDER BY seq DESC",
    )?;
    let mut rows = q.query(params![id, before.unwrap_or(i64::MAX), focus])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let event: Value = serde_json::from_str(&row.get::<_, String>(2)?).map_err(|_| STALE)?;
        let answer = row
            .get::<_, Option<String>>(5)?
            .map(|s| serde_json::from_str::<Value>(&s))
            .transpose()
            .map_err(|_| STALE)?;
        items.push(json!({"seq":row.get::<_,i64>(0)?,"id":row.get::<_,String>(1)?,"event":event,
            "at":row.get::<_,i64>(3)?,"state":row.get::<_,String>(4)?,"answer":answer,
            "delivery":row.get::<_,Option<String>>(6)?,"seen":row.get::<_,bool>(7)?}));
    }
    let more = items.len() > 50;
    let pinned = if more && items.last().is_some_and(|m| m["id"].as_str() == focus.as_deref()) {
        items.pop()
    } else {
        None
    };
    items.truncate(50);
    items.reverse();
    ok(json!({"items":items,"more":more,"pinned":pinned}))
}

fn inbox(db: &Connection, now: i64, query: &str, source: &str, view: &str, offset: usize) -> Reply {
    ensure(query.len() <= 512)?;
    let sources = db
        .prepare("SELECT id,label,kind,ceiling,verifier IS NOT NULL FROM sources ORDER BY label")?
        .query_map([], |r| {
            Ok(json!({"id":r.get::<_,String>(0)?,"label":r.get::<_,String>(1)?,
            "kind":r.get::<_,String>(2)?,"ceiling":r.get::<_,u8>(3)?,"active":r.get::<_,bool>(4)?}))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut q = db.prepare(
        "WITH candidates AS (
        SELECT thread, max(seq) AS latest, max(CASE WHEN state='none' THEN seq END) AS info,
        sum(state='pending') AS pending, max(seen=0) AS unread, count(delivery) AS claims, sum(delivery IN ('delivered','failed')) AS receipts
        FROM messages WHERE (?1='' OR source=?1) AND thread IN (SELECT id FROM threads WHERE archived=?3) GROUP BY thread
        HAVING (?4=0 OR pending>0) AND max(CASE WHEN ?2='' THEN 1 ELSE instr(lower(json_extract(payload,'$.title')||' '||json_extract(payload,'$.text')),lower(?2)) END)>0
    )
    SELECT m.seq,m.id,m.thread,m.source,m.received,m.state,m.priority,s.ceiling,c.pending,c.unread,
        c.claims>coalesce(c.receipts,0),json_extract(payload,'$.impact'),json_extract(payload,'$.severity'),
        json_extract(payload,'$.urgency'),json_extract(payload,'$.critical'),json_extract(payload,'$.due_at'),
        json_extract(payload,'$.title'),substr(json_extract(payload,'$.text'),1,160),c.latest,c.claims,coalesce(c.receipts,0)
    FROM candidates c JOIN messages m ON m.thread=c.thread JOIN sources s ON s.id=m.source
    WHERE (m.state='pending' OR m.seq=c.info OR (c.pending=0 AND c.info IS NULL AND m.seq=c.latest))",
    )?;
    let mut rs = q.query(params![source, query, view == "archive", view == "pending"])?;
    let mut best = std::collections::HashMap::new();
    while let Some(r) = rs.next()? {
        let count = r.get::<_, i64>(8)?;
        let state = r.get::<_, String>(5)?;
        let pending = state == "pending";
        let live = pending || state == "none";
        let due = r.get::<_, Option<i64>>(15)?.filter(|_| live);
        let impact = r.get::<_, u8>(11)?;
        let severity = r.get::<_, u8>(12)?;
        let urgency = model::urgency(r.get(13)?, due, now);
        let critical = r.get::<_, bool>(14)?;
        let ceiling = r.get::<_, u8>(7)?;
        let score = model::priority(impact, severity, urgency, critical, pending);
        let auto = if live { score.max(ceiling) } else { 3 };
        let reason = if !live {
            "Request closed"
        } else if auto > score {
            "Limited by the connection"
        } else if auto == 0 {
            "Critical signal, severe impact and immediate deadline"
        } else if pending && urgency == 3 {
            "Immediate response requested"
        } else if severity == 3 {
            "High severity"
        } else if pending {
            "Response requested and combined scores"
        } else {
            "Combined scores"
        };
        let manual = r.get::<_, Option<u8>>(6)?;
        let priority = manual.unwrap_or(auto);
        let seq = r.get::<_, i64>(0)?;
        let thread = r.get::<_, String>(2)?;
        let rank = (priority, due.unwrap_or(i64::MAX), !pending, Reverse(seq));
        if best.get(&thread).is_some_and(|(previous, _)| *previous <= rank) {
            continue;
        }
        let item = json!({"reason":reason,"id":thread,"source":r.get::<_,String>(3)?,"message":r.get::<_,String>(1)?,
            "claims":r.get::<_,i64>(19)?,"receipts":r.get::<_,i64>(20)?,"at":r.get::<_,i64>(4)?,"pending":count,"unread":r.get::<_,bool>(9)?,"uncertain":r.get::<_,bool>(10)?,
            "priority":priority,"impact":impact,"severity":severity,"urgency":urgency,"critical":critical,
            "due":due,"manual":manual,"title":r.get::<_,String>(16)?,"summary":r.get::<_,String>(17)?,"latest":r.get::<_,i64>(18)?});
        best.insert(thread, (rank, item));
    }
    let mut items: Vec<_> = best.into_values().collect();
    items.sort_unstable_by_key(|r| r.0);
    let total = items.len();
    let items: Vec<_> = items.into_iter().skip(offset).take(50).map(|(_, item)| item).collect();
    ok(json!({"sources":sources,"total":total,"items":items}))
}
