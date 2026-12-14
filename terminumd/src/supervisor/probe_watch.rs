// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-302. Observe completed runs on the probe clock without polling Git or running custom commands.
use super::{Job, Source, probe_gate};
use futures_util::{stream, StreamExt};
use std::{collections::BTreeMap, os::unix::fs::MetadataExt, path::PathBuf};

#[derive(Clone, PartialEq)]
pub(super) struct Stamp {
    generation: i64,
    config: String,
    path: Option<PathBuf>,
    file: Option<(u64, u64, i64, i64)>,
    batch: i64,
}

pub(super) type Watches = BTreeMap<String, Stamp>;

pub(super) async fn changed(jobs: Vec<Job>, watches: &mut Watches) -> Vec<(Job, Option<Stamp>)> {
    let projects: std::collections::BTreeSet<_> = jobs.iter().filter(|j| j.source == Source::Gate)
        .map(|j| &j.project).collect();
    watches.retain(|project, _| projects.contains(project));
    let known = &*watches;
    stream::iter(jobs.into_iter().map(|job| inspect(job, known)))
        .buffered(4).filter_map(std::future::ready).take(32).collect().await
}

async fn inspect(mut job: Job, watches: &Watches) -> Option<(Job, Option<Stamp>)> {
    if job.source != Source::Gate { return Some((job,None)); }
    let old = watches.get(&job.project).filter(|s| s.config == job.config && s.generation == job.generation);
    let path = match (old, &job.dir) {
        (Some(s), _) if !job.daily => s.path.clone(),
        (_, Some(dir)) => {
            job.gate_path = probe_gate::path(dir).await.ok();
            job.gate_path.clone()
        }
        _ => None,
    };
    let file = match &path {
        Some(p) => tokio::fs::symlink_metadata(p).await.ok().map(|m| (m.ino(), m.len(), m.mtime(), m.mtime_nsec())),
        None => None,
    };
    let stamp = Stamp { path, file, batch: job.batch, generation: job.generation, config: job.config.clone() };
    (job.daily || old != Some(&stamp)).then_some((job, Some(stamp)))
}
