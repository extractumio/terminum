// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-327: held work is known in another commit by the lines both change.

use super::*;
use crate::integrate::engine::tests::{sh, world, World};
use crate::tasks::integration::Settings;

/// A commit on `base` in which each of `files` has its text, or is gone.
fn commit(w: &World, base: &str, files: &[(&str, Option<&[u8]>)]) -> String {
    sh(&w.api, &["checkout", "-q", "--detach", base]);
    for (name, text) in files {
        match text {
            Some(text) => std::fs::write(w.api.join(name), text).unwrap(),
            None => std::fs::remove_file(w.api.join(name)).unwrap(),
        }
    }
    sh(&w.api, &["add", "-A", "."]);
    sh(&w.api, &["commit", "-qm", "c"]);
    let made = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    made
}

/// The file by which `other` is known to hold what `held` changes, both merged onto `target`.
fn known(w: &World, target: &str, held: &str, other: &str) -> Option<String> {
    onto(&w.api, target, held).unwrap().shared_with(&onto(&w.api, target, other).unwrap()).map(str::to_string)
}

const BASE: &str = "fn door() {\n    deny();\n}\nfn log() {\n    allow();\n}\n";

#[test]
fn ac327_a_copy_is_known_by_the_lines_new_to_the_file_or_gone_from_it() {
    let w = world("copied-lines", Settings::default());
    let base = commit(&w, "origin/main", &[("door.rs", Some(BASE.as_bytes()))]);
    let held = commit(&w, &base, &[("door.rs", Some(BASE.replace("    deny();", "    audit();\n    allow();").as_bytes()))]);
    let with = |text: String| commit(&w, &base, &[("door.rs", Some(text.as_bytes())), ("own.txt", Some(b"own\n"))]);
    for (what, text, is) in [
        ("squashed with other work", BASE.replace("    deny();", "    audit();\n    allow();") + "fn own() {}\n", true),
        ("indented anew", BASE.replace("    deny();", "        audit();\n        allow();"), true),
        ("without the line that is new to the file", BASE.replace("deny();", "allow();"), true),
        ("without the line that goes", BASE.replace("    deny();", "    deny();\n    audit();"), true),
        ("another place of the same file", BASE.to_string() + "fn own() {\n    allow();\n}\n", false),
    ] {
        assert_eq!(known(&w, &base, &held, &with(text)).is_some(), is, "{what}");
    }
    let elsewhere = commit(&w, &base, &[("other.rs", Some(b"    audit();\n    allow();\n"))]);
    assert_eq!(known(&w, &base, &held, &elsewhere), None, "another file with the same lines is no copy that is seen");
}

/// Merged onto a target that moved: a conflict hides nothing, what the target has by now tells nothing any more.
#[test]
fn ac327_a_copy_is_known_on_the_target_as_it_is_now() {
    let w = world("copied-target", Settings::default());
    let base = commit(&w, "origin/main", &[("door.rs", Some(BASE.as_bytes()))]);
    let held = commit(&w, &base, &[("door.rs", Some(BASE.replace("deny", "admit").as_bytes()))]);
    let moved = commit(&w, &base, &[("door.rs", Some(BASE.replace("deny();", "ask();").as_bytes()))]);
    let resolved = commit(&w, &moved, &[("door.rs", Some(BASE.replace("deny();", "admit();\n    ask();").as_bytes()))]);
    assert_eq!(known(&w, &moved, &held, &resolved).as_deref(), Some("door.rs"), "taken over in a conflict resolved by hand");
    let conflicting = commit(&w, &base, &[("door.rs", Some(BASE.replace("deny", "own").as_bytes()))]);
    assert_eq!(known(&w, &moved, &held, &conflicting), None, "the marks git writes about two conflicts are nobody's work");
    let landed = commit(&w, &base, &[("door.rs", Some(BASE.replace("deny", "admit").as_bytes()))]);
    assert_eq!(known(&w, &landed, &held, &commit(&w, &landed, &[("door.rs", Some(b"admit();\n"))])), None, "the target has it by another name");
}

/// What no line tells is told by the file: a new name, a mode, bytes in a conflict, an empty file.
#[test]
fn ac327_what_no_line_tells_is_told_by_the_file() {
    let w = world("copied-files", Settings::default());
    let base = commit(&w, "origin/main", &[("door.rs", Some(BASE.as_bytes())), ("ключ \"1\".bin", Some(b"\0one\n"))]);
    let renamed = commit(&w, &base, &[("door.rs", None), ("gate.rs", Some(BASE.as_bytes()))]);
    let copy = commit(&w, &base, &[("door.rs", None), ("gate.rs", Some(BASE.as_bytes())), ("own.txt", Some(b"own\n"))]);
    assert_eq!(known(&w, &base, &renamed, &copy).as_deref(), Some("door.rs"));
    let edited = commit(&w, &base, &[("door.rs", Some(BASE.replace("deny", "admit").as_bytes()))]);
    let both = commit(&w, &base, &[("door.rs", None), ("gate.rs", Some(BASE.replace("deny", "admit").as_bytes()))]);
    assert_eq!(known(&w, &base, &edited, &both).as_deref(), Some("door.rs"), "copied into the file under its new name");
    let empty = commit(&w, &base, &[("mark", Some(b""))]);
    assert_eq!(known(&w, &base, &empty, &commit(&w, &base, &[("mark", Some(b"")), ("own.txt", Some(b"own\n"))])).as_deref(), Some("mark"));
    sh(&w.api, &["checkout", "-q", "--detach", &base]);
    sh(&w.api, &["update-index", "--chmod=+x", "door.rs"]);
    sh(&w.api, &["commit", "-qm", "mode"]);
    let mode = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["reset", "-q", "--hard"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    assert_eq!(known(&w, &base, &mode, &mode).as_deref(), Some("door.rs"));
    assert_eq!(known(&w, &base, &mode, &empty), None);
    let bytes = |text: &[u8]| commit(&w, &base, &[("ключ \"1\".bin", Some(text))]);
    let (held, moved) = (bytes(b"\0two\n"), bytes(b"\0three\n"));
    let copy = commit(&w, &moved, &[("ключ \"1\".bin", Some(b"\0two\n"))]);
    assert!(known(&w, &moved, &held, &copy).is_some(), "git leaves the target's side of a binary conflict alone in the merge");
}

#[test]
fn ac327_what_git_cannot_compare_is_an_error() {
    let w = world("copied-errors", Settings::default());
    let missing = "0".repeat(40);
    assert!(onto(&w.api, "origin/main", &missing).err().unwrap().starts_with("git could not merge "));
    assert!(between(&w.api, "origin/main", &missing).err().unwrap().starts_with("git could not compare "));
}
