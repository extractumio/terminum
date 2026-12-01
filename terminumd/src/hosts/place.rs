// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A host's folder and project (terminum-remote.md AC-290): two fields of its record, set by a human in its menu.
//! The folder is where the host's [+] opens a window; the project is the board every pane of the host reaches
//! as a worker, and the project a window its [+] opens joins.

use serde_json::{json, Value};

use crate::app::Shared;

/// A host's folder and project as its record keeps them; empty: none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub dir: String,
    pub project: String,
}

/// Host `name`'s place; a project deleted since reads as none.
pub fn of(app: &Shared, name: &str) -> Place {
    let (dir, project) = {
        let hosts = &app.looks.settings.read().hosts;
        let rec = hosts.get(name);
        let field = |k: &str| rec.and_then(|r| r[k].as_str()).unwrap_or("").to_string();
        (field("dir"), field("project"))
    };
    let project = if !project.is_empty() && app.projects.lock().list().iter().any(|p| p.id == project) { project } else { String::new() };
    Place { dir, project }
}

/// The host a pane key's server is (`tmux:<host>:<socket>:%N`), when it is one of the hosts' records.
pub fn host_of_key(app: &Shared, key: &str) -> Option<String> {
    let name = key.strip_prefix("tmux:")?.split(':').next()?;
    app.looks.settings.read().hosts.contains_key(name).then(|| name.to_string())
}

/// The project pane `key` reaches the board of: its own (a member's), else its host's (AC-290).
pub fn project_of_key(app: &Shared, key: &str) -> Option<(String, String)> {
    if let Some(p) = app.projects.lock().of(key) {
        return Some((p.id.clone(), p.name.clone()));
    }
    let project = of(app, &host_of_key(app, key)?).project;
    app.projects.lock().list().iter().find(|p| p.id == project).map(|p| (p.id.clone(), p.name.clone()))
}

/// Whether pane `key` reaches its project only by its host's (a worker: never a manager, never integration's).
pub fn by_host_only(app: &Shared, key: &str) -> bool {
    app.projects.lock().of(key).is_none() && project_of_key(app, key).is_some()
}

/// What the human set in host `name`'s menu: checked, then written to its record.
pub fn set(app: &Shared, name: &str, dir: &str, project: &str) -> Result<(), String> {
    let (dir, project) = (dir.trim(), project.trim());
    crate::tasks::projects::check_folder(dir)?;
    if !project.is_empty() && !app.projects.lock().list().iter().any(|p| p.id == project) {
        return Err("That project is gone: choose another.".into());
    }
    if !app.looks.settings.read().hosts.contains_key(name) {
        return Err(format!("no host named {name}"));
    }
    super::update(app, name, |r| {
        for (k, v) in [("dir", dir), ("project", project)] {
            match r.as_object_mut() {
                Some(o) if v.is_empty() => { o.remove(k); }
                Some(o) => { o.insert(k.into(), json!(v)); }
                None => {}
            }
        }
    })
}

/// Each host's project, as their records say: the hosts a pool agent of that project may start on (AC-291).
pub fn mapped(app: &Shared) -> std::collections::HashMap<String, String> {
    let names: Vec<String> = app.looks.settings.read().hosts.keys().cloned().collect();
    names.into_iter().filter_map(|h| Some(of(app, &h).project).filter(|p| !p.is_empty()).map(|p| (h, p))).collect()
}

/// The fields a host's group carries to the page, its project's name with them.
pub fn shown(app: &Shared, name: &str) -> Value {
    let p = of(app, name);
    let named = app.projects.lock().list().iter().find(|x| x.id == p.project).map(|x| x.name.clone());
    json!({"dir": p.dir, "project": p.project, "name": named})
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
