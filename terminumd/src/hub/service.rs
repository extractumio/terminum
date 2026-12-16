// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-308, AC-310, AC-313. No ambient session or project identity.
use super::{BAD, DENIED, Event, Fault, MISSING, Reply, Result, STALE, StatusCode, ensure, model::Request, new_id, ok};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub(super) fn identify(db: &Connection, verifier: &str) -> Result<String> {
    db.query_row("SELECT id FROM sources WHERE verifier=?", [verifier], |r| r.get(0))
        .optional()?
        .ok_or(DENIED)
}
pub(super) fn insert(db: &Connection, now: i64, source: &str, mut event: Event) -> Reply {
    event.validate()?;
    let topic = event.thread_key.get_or_insert_with(|| event.event_id.clone()).clone();
    let payload = serde_json::to_string(&event).map_err(|_| BAD)?;
    let prev = db
        .query_row(
            "SELECT id,payload FROM messages WHERE source=? AND event=?",
            params![source, event.event_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((id, existing)) = prev {
        if existing != payload {
            return Err(Fault(StatusCode::CONFLICT, "Event ID already used."));
        }
        return read(db, source, &id);
    }
    if db.query_row("SELECT count(*) FROM messages WHERE source=?", [source], |r| {
        r.get::<_, i64>(0)
    })? >= 10000
    {
        return Err(Fault(StatusCode::TOO_MANY_REQUESTS, "Connection message limit reached."));
    }
    let thread: String = db.query_row(
        "INSERT INTO threads(id,source,topic) VALUES(?,?,?)
        ON CONFLICT(source,topic) DO UPDATE SET archived=0 RETURNING id",
        params![new_id(), source, topic],
        |r| r.get(0),
    )?;
    let state = if matches!(event.response, Request::None) {
        "none"
    } else if event.expires_at.is_some_and(|s| s <= now) {
        "expired"
    } else {
        "pending"
    };
    let id = new_id();
    db.execute(
        "INSERT INTO messages(id,source,thread,event,received,payload,state,expires) VALUES(?,?,?,?,?,?,?,?)",
        params![id, source, thread, event.event_id, now, payload, state, event.expires_at],
    )?;
    Ok((StatusCode::CREATED, read(db, source, &id)?.1))
}

pub(super) fn read(db: &Connection, source: &str, id: &str) -> Reply {
    let row = db
        .query_row(
            "SELECT thread,state,answer,delivery FROM messages WHERE source=? AND id=?",
            params![source, id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or(MISSING)?;
    let answer = row
        .2
        .map(|s| serde_json::from_str::<Value>(&s))
        .transpose()
        .map_err(|_| STALE)?;
    ok(json!({"id":id,"thread_id":row.0,"state":row.1,"answer":answer,"delivery":row.3}))
}

pub(super) fn change(db: &Connection, source: &str, id: &str, action: &str, data: Value) -> Reply {
    let before = read(db, source, id)?.1;
    match action {
        "cancel" if before["state"] == "pending" => {
            db.execute("UPDATE messages SET state='cancelled' WHERE id=?", [id])?;
        }
        "claim" if before["state"] == "answered" && before["delivery"].is_null() => {
            db.execute("UPDATE messages SET delivery='unconfirmed' WHERE id=?", [id])?;
            db.execute(
                "UPDATE threads SET archived=0 WHERE id=(SELECT thread FROM messages WHERE id=?)",
                [id],
            )?;
        }
        "receipt" if before["delivery"] == "unconfirmed" => {
            let status = data["status"].as_str().ok_or(BAD)?;
            ensure(matches!(status, "delivered" | "failed"))?;
            db.execute("UPDATE messages SET delivery=? WHERE id=?", params![status, id])?;
        }
        "cancel" | "claim" | "receipt" => return Err(STALE),
        _ => return Err(MISSING),
    }
    read(db, source, id)
}
