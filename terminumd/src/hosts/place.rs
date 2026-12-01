// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A host's folder and project (terminum-remote.md AC-290): two fields of its record, set by a human in its menu.
//! The folder is where the host's [+] opens a window; the project is the board every pane of the host reaches
//! as a worker, and the project a window its [+] opens joins.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::app::Shared;

/// A host's folder and project as its record keeps them; empty: none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub dir: String,
    pub project: String,
}

/// Every host's place, as their records say (one read of the settings, one of the projects); a project deleted since
/// reads as none. Taken before a store's transaction, never in one: the projects' lock is held across their save.
pub fn all(app: &Shared) -> HashMap<String, Place> {
    let raw: Vec<(String, String, String)> = app.looks.settings.read().hosts.iter().map(|(name, r)| {
        let field = |k: &str| r[k].as_str().unwrap_or("").to_string();
        (name.clone(), field("dir"), field("project"))
    }).collect();
    let projects = app.projects.lock();
    raw.into_iter().map(|(name, dir, project)| {
        let project = if projects.by_id(&project).is_some() { project } else { String::new() };
        (name, Place { dir, project })
    }).collect()
}

/// Host `name`'s place.
pub fn of(app: &Shared, name: &str) -> Place {
    all(app).remove(name).unwrap_or_default()
}

/// The project pane `key` reaches the board of, (id, name, by its host alone): its own, a member's, else its host's (AC-290).
pub fn reach(app: &Shared, key: &str) -> Option<(String, String, bool)> {
    let host = crate::tmux::parse_key(key).map(|(h, ..)| h.to_string());
    let mapped = host.and_then(|h| app.looks.settings.read().hosts.get(&h).and_then(|r| r["project"].as_str().map(str::to_string)));
    let projects = app.projects.lock();
    if let Some(p) = projects.of(key) {
        return Some((p.id.clone(), p.name.clone(), false));
    }
    projects.by_id(&mapped?).map(|p| (p.id.clone(), p.name.clone(), true))
}

/// The project pane `key` reaches the board of, (id, name).
pub fn project_of_key(app: &Shared, key: &str) -> Option<(String, String)> {
    reach(app, key).map(|(id, name, _)| (id, name))
}

/// Whether pane `key` reaches its project only by its host's (a worker: never a manager, never integration's).
pub fn by_host_only(app: &Shared, key: &str) -> bool {
    reach(app, key).is_some_and(|(.., by_host)| by_host)
}

/// What the human set in host `name`'s menu: checked, then written to its record.
pub fn set(app: &Shared, name: &str, dir: &str, project: &str) -> Result<(), String> {
    let (dir, project) = (dir.trim(), project.trim());
    crate::tasks::projects::check_folder(dir)?;
    if !project.is_empty() && app.projects.lock().by_id(project).is_none() {
        return Err("That project is gone: choose another.".into());
    }
    if !app.looks.settings.read().hosts.contains_key(name) {
        return Err(format!("no host named {name}"));
    }
    super::update(app, name, |r| {
        let Some(o) = r.as_object_mut() else { return };
        for (k, v) in [("dir", dir), ("project", project)] {
            if v.is_empty() { o.remove(k); } else { o.insert(k.into(), json!(v)); }
        }
    })
}

/// Each host's project, as their records say: the hosts a pool agent of that project may start on (AC-291).
pub fn mapped(app: &Shared) -> HashMap<String, String> {
    all(app).into_iter().filter(|(_, p)| !p.project.is_empty()).map(|(h, p)| (h, p.project)).collect()
}

/// The fields a host's group carries to the page, its project's name with them.
pub fn shown(app: &Shared, name: &str) -> Value {
    let p = of(app, name);
    let named = app.projects.lock().by_id(&p.project).map(|x| x.name.clone());
    json!({"dir": p.dir, "project": p.project, "name": named})
}

/// Where pool agent `a` of `project` starts (terminum-dispatcher.md AC-291): on its host, in that host's folder, while
/// the host is still that project's; with no host of its own, at `project_place`, the project's (host, folder).
/// `places`: [`all`], taken before any store's transaction.
pub fn agent_place(places: &HashMap<String, Place>, a: &crate::tasks::agents::Agent, project: &str, project_place: (Option<String>, String)) -> Result<(Option<String>, String), String> {
    let Some(h) = a.host.as_deref() else { return Ok(project_place) };
    let place = places.get(h).cloned().unwrap_or_default();
    if place.project != project {
        return Err(format!("{} starts on {h}, which is not this project's host: set its project in the host's menu, or choose another server for {}.", a.name, a.name));
    }
    if place.dir.is_empty() {
        return Err(format!("{h} has no folder: set it in the host's menu."));
    }
    Ok((Some(h.to_string()), place.dir))
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
