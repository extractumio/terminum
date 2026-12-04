#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-263: different project templates and one critical line on a private terminumd; its seeded incidents get their
threads through the collector's quiet beat (AC-217), so a change to the beat runs this check."""
from contextlib import closing
import json
from pathlib import Path
import shlex
import sqlite3
import time

from e2e_supervisor_settings import Fixture
from e2e_ws import Terminumd, check, summary, wait_for
from testrun import free_port, own


def attach(fixture, paths):
    expected = ["open_source_tool", "commercial_app", "prototype", "internal_tool"]
    first = fixture.request(paths[0] + "/settings")
    templates = {entry["id"]: entry for entry in first["templates"]}
    check("AC-263 the four templates offer editable settings without command authority",
          list(templates) == expected and all(
              set(entry) == {"id", "name", "never", "priorities", "targets", "surfaces", "probes"}
              and entry["never"] and entry["priorities"] and len(entry["targets"]) == 7
              and entry["surfaces"]["t2"] and entry["surfaces"]["t3"]
              and set(entry["probes"]) == {"git", "gate_record"}
              for entry in templates.values()))
    check("AC-263 viewing templates leaves the saved pack and switch alone",
          first["revision"] == 0 and not first["settings"]["charter"]["never"]
          and not fixture.request(paths[0])["enabled"])

    calibrated = []
    for path, name in zip(paths, ["open_source_tool", "prototype"]):
        view = fixture.request(path + "/settings")
        saved, template = view["settings"], templates[name]
        charter = saved["charter"]
        for key in ["never", "priorities"]:
            charter[key] = template[key]
        charter["indicator_targets"] = {**template["targets"], "stability": f"Review {name} stability every week."}
        charter["surfaces"].update(template["surfaces"])
        saved["probes"].update(template["probes"])
        view = fixture.request(path + "/settings", "PUT", {"revision": view["revision"], "settings": saved})
        check(f"AC-263 the {name} preferences save with an owner edit and no activation or commands",
              view["settings"] == saved and not view["confirmed_probes"] and not view["unset_probes"]
              and not fixture.request(path)["enabled"])
        scan = fixture.scan(path)
        calibrated.append(scan["detectors"]["flow.wait_human_age"]["observed_thresholds"]["wait_minutes"])
        indicators = fixture.request(path + "/screen")["indicators"]
        check(f"AC-263 {name} attaches with its own goals and code-only scan",
              scan["code_only"] and indicators[1]["target"] == charter["indicator_targets"]["stability"]
              and indicators[1]["verdict"] == "not measured yet")
    check("AC-263 different templates leave each project with its own historical baselines",
          calibrated == [{"min": 300, "max": 300}, {"min": 900, "max": 900}])

    rejected = {"version": 1, "settings": {"source_project": paths[0].split("/")[-2],
                                          "baselines": {"private_fixture": 123}}}
    bad = fixture.request(paths[1] + "/import", "POST", {
        "revision": 1, "file": json.dumps(rejected),
    }, expected=400)
    check("AC-263 a pack cannot name another project as a source of retained state",
          bad["error"] == "The file is not a valid Supervisor settings pack."
          and fixture.request(paths[1] + "/settings")["revision"] == 1)


# A detector this fixture cannot run (no probe has a feedback reference base): a rescan leaves its signals alone,
# where one of a detector that runs resolves them, as it found nothing, and the queued notices become all-clears.
SEEDED_DETECTOR = "product.feedback_age"


def seed_incident(db, project, level):
    # Synthetic incident inputs for the real queue. Insert the lower-level incident first.
    now = int(time.time())
    fingerprint = f"fixture-{level}"
    incident = db.execute("""INSERT INTO supervisor_incidents
        (project, subject_kind, subject_id, opened_at, last_firing_at)
        VALUES (?, 'project', 'private case fixture', ?, ?)""", (project, now, now)).lastrowid
    db.execute("""INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind,
        subject_id, metric, evidence, measure, scores, first_seen, last_seen, count, state)
        VALUES (?, ?, ?, 'project', 'private case fixture', 'fixture_metric',
          '[{"table":"inputs","id":42}]', ?, ?, ?, ?, 1, 'raised')""",
               (fingerprint, project, SEEDED_DETECTOR, json.dumps({"value": 5, "baseline": 4, "threshold": 4,
                                                  "window_start": now - 10, "window_end": now}),
                json.dumps({"impact": level, "blast": 0, "reversibility": 0, "confidence": 1}), now, now))
    event = db.execute("""INSERT INTO supervisor_incident_events (incident, at, kind, actor, fingerprint, level)
        VALUES (?, ?, 'signal', 'system', ?, ?)""", (incident, now, fingerprint, level)).lastrowid
    db.execute("INSERT INTO supervisor_incident_signals VALUES (?, ?, ?, x'01', 5, 4, ?, 0)",
               (fingerprint, incident, level, event))
    return incident


PROBED = """SELECT
    (SELECT count(DISTINCT source) FROM supervisor_probe_samples WHERE project = p.project)
      >= 2 * coalesce((SELECT json_extract(pack, '$.probes.git') FROM supervisor_settings WHERE project = p.project), 1)
       + coalesce((SELECT json_extract(pack, '$.probes.gate_record') FROM supervisor_settings WHERE project = p.project), 1)
       + (SELECT count(*) FROM supervisor_probe_commands WHERE project = p.project)
    AND p.last_ok IS NOT NULL
    AND p.cursor >= coalesce((SELECT max(seq) FROM supervisor_changes WHERE project = p.project), 0)
    FROM project_supervisor p WHERE p.project = ?"""


def probed(fixture, projects):
    """Each project's first, once-a-day probe samples are in and scanned: a probe's first state is a change that
    rescans the project in full, which resolves the fixture's synthetic signals and clears their incidents."""
    def read():
        with closing(sqlite3.connect(fixture.db)) as db:
            return [db.execute(PROBED, (project,)).fetchone() for project in projects]
    wait_for(read, lambda rows: all(row and row[0] for row in rows), 60, every=0.5)


RESCANNED = """SELECT
    EXISTS (SELECT 1 FROM tasks WHERE project = p.project AND title = 'Supervisor incident ' || ?)
    AND p.cursor >= coalesce((SELECT max(seq) FROM supervisor_changes WHERE project = p.project), 0)
    FROM project_supervisor p WHERE p.project = ?"""


def rescanned(fixture, seeded):
    """Each incident's thread task is made and the collector has scanned the change it makes, before the quiet window
    is lifted: the rescan that would clear a running detector's seeded signals happens in every run, not by chance."""
    def read():
        with closing(sqlite3.connect(fixture.db)) as db:
            return [db.execute(RESCANNED, (incident, project)).fetchone() for project, incident in seeded]
    wait_for(read, lambda rows: all(row and row[0] for row in rows), 60, every=0.5)
    with closing(sqlite3.connect(fixture.db)) as db:
        return db.execute("SELECT fingerprint, state FROM supervisor_signals WHERE fingerprint LIKE 'fixture-%'"
                          " ORDER BY fingerprint").fetchall()


def shared_line(fixture, paths):
    channel, output = (Path(fixture.server.root, name) for name in ("shared channel", "notices"))
    channel.write_text("#!/bin/sh\ncat >> " + shlex.quote(str(output)) + "\n")
    channel.chmod(0o700)
    low_path, high_path = paths
    projects = [path.split("/")[-2] for path in paths]
    probed(fixture, projects)
    with closing(sqlite3.connect(fixture.db)) as db, db:
        low, high = (seed_incident(db, project, level) for project, level in zip(projects, [2, 3]))
        # Seeded behind terminumd's back: a quiet beat runs no chores, so a journal row makes each project's
        # next pass evaluate and then give its incident a thread, as an incident the collector opens gets one.
        db.executemany("INSERT INTO supervisor_changes (project, source, source_id) VALUES (?, 'tasks', 'seeded-incident')",
                       [(project,) for project in projects])
    local = time.localtime()
    minute = local.tm_hour * 60 + local.tm_min
    line = {"channels": [str(channel)], "link_base": None, "ladder": [10, 30, 60],
            "quiet": [(minute - 30) % 1440, (minute + 30) % 1440]}
    saved = fixture.request(low_path + "/line", "PUT", {"revision": 0, "settings": line})
    check("AC-263 both project tabs share the same channels, quiet hours and revision",
          fixture.request(high_path + "/line") == saved)
    check("AC-263 another tab cannot overwrite the shared line with a stale revision",
          "changed in another tab" in fixture.request(high_path + "/line", "PUT", {
              "revision": 0, "settings": line,
          }, expected=400)["error"])
    started = time.monotonic()
    states = rescanned(fixture, [(projects[0], low), (projects[1], high)])
    check("AC-263 the collector's rescan after the incidents' threads leaves the seeded signals raised",
          states == [("fixture-2", "raised"), ("fixture-3", "raised")], states)
    time.sleep(max(0.0, 11 - (time.monotonic() - started)))
    with closing(sqlite3.connect(fixture.db)) as db:
        pending = db.execute("SELECT incident FROM supervisor_line_pending ORDER BY incident").fetchall()
    check("AC-263 the same quiet window defers both projects' notices",
          not output.exists() and pending == [(low,), (high,)],
          f"pending={pending}, sent={output.exists()}")
    fixture.request(high_path + "/line", "PUT", {"revision": saved["revision"], "settings": {**line, "quiet": None}})
    notices = wait_for(lambda: output.read_text().splitlines() if output.exists() else [],
                       lambda lines: len(lines) >= 2, 20, every=0.25)
    opened = [f"Critical incident {incident} · {word} level. Active signals: 1. Acknowledge in Terminum."
              for incident, word in [(high, "Incident"), (low, "Card")]]
    # An all-clear may follow the openings, never precede them.
    all_clear = {f"All-clear on incident {incident}." for incident in (low, high)}
    check("AC-263 one executable receives the higher level first, using only the fixed incident fields",
          notices[:2] == opened and set(notices[2:]) <= all_clear, notices)


def main():
    server = Terminumd(free_port(), own("tm-test-supervisor-projects"))
    try:
        server.start()
        fixture = Fixture(server)
        paths = [fixture.project("API", 300, 28), fixture.project("Lab", 900, 10)]
        attach(fixture, paths)
        shared_line(fixture, paths)
    finally:
        server.cleanup()


if __name__ == "__main__":
    main()
    summary()
