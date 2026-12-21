// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-307 AC-308 AC-309 AC-310 AC-311 AC-313. Fresh connection and clock at each commit.
use super::*;
use std::path::PathBuf;

fn dir() -> PathBuf {
    let dir = crate::testutil::temp_root().join(new_id());
    std::fs::create_dir(&dir).unwrap();
    dir
}
fn action(dir: &Path, data: Value) -> Reply {
    transact(dir, |db, now| owner::apply(db, now, parse(data)?))
}
fn post(dir: &Path, key: &str, event: Value) -> Reply {
    transact(dir, |db, now| {
        let source = service::identify(db, &crypto::sha256_hex(key.as_bytes()))?;
        service::insert(db, now, &source, parse(event)?)
    })
}
fn event() -> Value {
    json!({"event_id":"847","thread_key":"build","title":"Release","text":"Proceed?",
        "response":{"kind":"choice","choices":[{"id":"hold","label":"Hold"},{"id":"go","label":"Go"}]}})
}
fn add(dir: &Path, label: &str) -> String {
    action(dir, json!({"op":"add","label":label,"kind":"API"})).unwrap().1["token"]
        .as_str()
        .unwrap()
        .into()
}
fn list(dir: &Path) -> Value {
    action(dir, json!({"op":"list"})).unwrap().1
}
#[test]
fn isolated_events_and_revoked_clients() {
    let d = dir();
    let a = add(&d, "A");
    let b = add(&d, "B");
    let (created, first) = post(&d, &a, event()).unwrap();
    assert_eq!(created, 201);
    assert_eq!(post(&d, &a, event()).unwrap(), (StatusCode::OK, first.clone()));
    let other = post(&d, &b, event()).unwrap().1;
    assert_ne!(other["thread_id"], first["thread_id"]);
    assert_eq!(list(&d)["total"], 2);
    let mut m = event();
    m["text"] = json!("Changed");
    assert_eq!(post(&d, &a, m).unwrap_err().0, 409);
    let id = first["id"].as_str().unwrap();
    let sources = list(&d)["sources"].clone();
    assert_eq!(
        transact(&d, |db, _| service::read(db, sources[1]["id"].as_str().unwrap(), id))
            .unwrap_err()
            .0,
        404
    );
    action(&d, json!({"op":"revoke","id":sources[0]["id"]})).unwrap();
    assert_eq!(post(&d, &a, event()).unwrap_err().0, 401);
    assert_eq!(post(&d, &b, event()).unwrap().1, other);
    assert_eq!(
        action(&d, json!({"op":"answer","id":id,"intent":"a","value":"hold"}))
            .unwrap_err()
            .0,
        409
    );
    action(&d, json!({"op":"delete","id":sources[0]["id"]})).unwrap();
    assert_eq!(list(&d)["total"], 1);
}
#[test]
fn ac307_a_name_in_use() {
    let d = dir();
    add(&d, "Studio");
    let taken = action(&d, json!({"op":"add","label":"Studio","kind":"API"})).unwrap_err();
    assert_eq!((taken.0, taken.1), (StatusCode::CONFLICT, "Connection name already used."));
    let id = list(&d)["sources"][0]["id"].clone();
    assert_eq!(action(&d, json!({"op":"delete","id":id})).unwrap_err().0, 404, "a live connection is not deleted");
    action(&d, json!({"op":"revoke","id":id})).unwrap();
    action(&d, json!({"op":"delete","id":id})).unwrap();
    assert_ne!(add(&d, "Studio"), "", "the name is free again");
}
#[test]
fn deadlines_and_mixed_thread() {
    let d = dir();
    let a = add(&d, "A");
    assert_eq!(model::urgency(1, Some(1800), 0), 3);
    assert_eq!(model::urgency(1, Some(1801), 0), 2);
    assert_eq!(model::urgency(0, Some(14401), 0), 0);
    assert_eq!(model::priority(0, 3, 0, false, false), 1);
    let first = post(&d, &a, event()).unwrap().1;
    let mut second = event();
    second["event_id"] = json!("848");
    post(&d, &a, second).unwrap();
    let alert = post(
        &d,
        &a,
        json!({"event_id":"a","thread_key":"build","title":"Alarm","text":"Unreachable",
        "severity":3,"impact":2,"urgency":1,"due_at":1,"critical":true}),
    )
    .unwrap()
    .1;
    assert_eq!(list(&d)["items"][0]["priority"], 2);
    action(&d, json!({"op":"limit","id":list(&d)["sources"][0]["id"],"ceiling":0})).unwrap();
    let row = list(&d)["items"][0].clone();
    assert_eq!(row["message"], alert["id"]);
    assert_eq!(row["priority"], 0);
    assert_eq!(row["pending"], 2);
    assert_eq!(
        action(&d, json!({"op":"archive","id":row["id"],"on":true})).unwrap_err().0,
        409
    );
    action(&d, json!({"op":"answer","id":first["id"],"intent":"one","value":"hold"})).unwrap();
    assert_eq!(list(&d)["items"][0]["pending"], 1);
    assert_eq!(
        action(&d, json!({"op":"thread","id":row["id"]})).unwrap().1["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}
#[test]
fn competing_answers_and_single_claim() {
    let d = dir();
    let a = add(&d, "A");
    let req = post(&d, &a, event()).unwrap().1;
    let id = req["id"].as_str().unwrap();
    let answer = |v: &str| json!({"op":"answer","id":id,"intent":v,"value":v});
    assert_eq!(action(&d, answer("other")).unwrap_err().0, 400);
    let winner = std::thread::scope(|s| {
        let one = s.spawn(|| action(&d, answer("hold")));
        let two = s.spawn(|| action(&d, answer("go")));
        match (one.join().unwrap(), two.join().unwrap()) {
            (Ok(yes), Err(no)) | (Err(no), Ok(yes)) => {
                assert_eq!(no.0, 409);
                yes
            }
            _ => panic!("only one answer must commit"),
        }
    });
    let accepted = winner.1["value"].as_str().unwrap();
    assert_eq!(action(&d, answer(accepted)).unwrap(), winner);
    assert_eq!(post(&d, &a, event()).unwrap().1["answer"], winner.1);
    let change = |op| {
        transact(&d, |db, _| {
            service::change(
                db,
                &service::identify(db, &crypto::sha256_hex(a.as_bytes()))?,
                id,
                op,
                json!({"status":"delivered"}),
            )
        })
    };
    assert_eq!(change("claim").unwrap().1["delivery"], "unconfirmed");
    assert_eq!(change("claim").unwrap_err().0, 409);
    let archive = json!({"op":"archive","on":true,"id":req["thread_id"]});
    assert_eq!(action(&d, archive.clone()).unwrap_err().0, 409);
    assert_eq!(change("receipt").unwrap().1["delivery"], "delivered");
    action(&d, archive).unwrap();
    assert_eq!(list(&d)["total"], 0);
}
#[test]
fn invalid_or_expired() {
    let d = dir();
    let a = add(&d, "A");
    let mut x = event();
    x["reply_url"] = json!("unregistered");
    assert_eq!(post(&d, &a, x).unwrap_err().0, 400);
    let mut x = event();
    x["response"]["choices"][1]["id"] = json!("hold");
    assert_eq!(post(&d, &a, x).unwrap_err().0, 400);
    assert_eq!(list(&d)["total"], 0);
    let mut x = event();
    x["expires_at"] = json!(1);
    let req = post(&d, &a, x.clone()).unwrap().1;
    assert_eq!(req["state"], "expired");
    assert_eq!(post(&d, &a, x).unwrap().1, req);
    assert_eq!(
        action(&d, json!({"op":"answer","id":req["id"],"intent":"late","value":"go"}))
            .unwrap_err()
            .0,
        409
    );
}

#[test]
fn older_request_and_dismissal() {
    let d = dir();
    let a = add(&d, "Queue");
    let req = post(&d, &a, event()).unwrap().1;
    let id = &req["id"];
    let thread = &req["thread_id"];
    for n in 0..53 {
        post(
            &d,
            &a,
            json!({"event_id":n.to_string(),"thread_key":"build","title":"Update","text":"Done"}),
        )
        .unwrap();
    }
    let page = action(&d, json!({"op":"thread","id":thread,"focus":id})).unwrap().1;
    assert_eq!(page["pinned"]["id"], *id);
    assert_eq!(page["items"].as_array().unwrap().len(), 50);
    assert_eq!(page["more"], true);
    assert_eq!(
        action(&d, json!({"op":"list","view":"pending"})).unwrap().1["items"][0]["message"],
        *id
    );
    action(&d, json!({"op":"seen","ids":[id,page["items"][0]["id"]]})).unwrap();
    action(&d, json!({"op":"dismiss","id":id})).unwrap();
    assert_eq!(post(&d, &a, event()).unwrap().1["state"], "cancelled");
    assert_eq!(
        action(&d, json!({"op":"answer","id":id,"intent":"q","value":"hold"}))
            .unwrap_err()
            .0,
        409
    );
    assert_eq!(action(&d, json!({"op":"list","view":"pending"})).unwrap().1["total"], 0);
    action(&d, json!({"op":"archive","id":thread,"on":true})).unwrap();
    assert_eq!(list(&d)["total"], 0);
    post(
        &d,
        &a,
        json!({"event_id":"new","thread_key":"build","title":"Update","text":"Done"}),
    )
    .unwrap();
    assert_eq!(list(&d)["total"], 1);
}
