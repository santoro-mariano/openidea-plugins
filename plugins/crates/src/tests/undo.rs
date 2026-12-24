//! Undo of the last applied change, kept in the plugin's private folder.
use super::*;

const NOTHING: &str = "There is nothing to undo.";

/// Removes the shared `sample`: the root manifest and `a`'s change.
fn changed() -> (MockHost, Panel) {
    let h = fixture();
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    let result = apply(&h, &mut p, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(result["undo"], "");
    assert_eq!(result["unchanged"], false);
    (h, p)
}
fn undo(h: &MockHost, p: &mut Panel) -> Outcome<Value> {
    call(h, p, json!({"op":"undo"}))
}
fn files(h: &MockHost) -> [String; 4] {
    [ROOT, "a/Cargo.toml", "b/Cargo.toml", LOCK].map(|path| read(h, path))
}
fn record_path() -> String {
    let dir = host::fs::plugin_dir().unwrap();
    format!("{dir}/{}", store::file_name("/project", ".undo.json"))
}
fn record() -> Value {
    serde_json::from_str(&host::fs::read_file(&record_path()).unwrap()).unwrap()
}
fn write_record(text: &str) {
    host::fs::write_file(&record_path(), text).unwrap();
}
/// Asserts that Undo is refused with `expected` and writes nothing.
fn refused(h: &MockHost, p: &mut Panel, expected: &str) {
    let before = files(h);
    let error = undo(h, p).expect_err(expected);
    assert!(error.contains(expected), "{expected}: {error}");
    assert_eq!(files(h), before, "{expected}");
}

#[test]
fn undo_restores_the_files_once() {
    let before = files(&fixture());
    let (h, _) = changed();
    let after = files(&h);
    assert_ne!(after, before);

    // The record is on disk, so a new instance can undo.
    let mut p = Panel::default();
    let reply = undo(&h, &mut p).unwrap();
    assert_eq!(reply["undone"], true);
    assert!(
        reply["diff"].as_str().unwrap().contains("+sample='1'"),
        "{reply}"
    );
    assert_eq!(files(&h), before);
    let tasks = h.tasks();
    let task = tasks.last().unwrap();
    assert_eq!(task.title, "Undo Cargo changes");
    assert!(task.ended);
    let reports: Vec<_> = task.reports.iter().map(|r| r.2.clone()).collect();
    assert_eq!(
        reports,
        [
            Some("Restoring Cargo.toml".to_owned()),
            Some("Restoring a/Cargo.toml".to_owned()),
        ]
    );
    refused(&h, &mut p, NOTHING);
}

#[test]
fn undo_refuses_when_anything_changed() {
    let stale = "changed or has unsaved edits, so nothing was undone.";
    for path in ["a/Cargo.toml", LOCK] {
        let (h, mut p) = changed();
        let text = read(&h, path);
        h.add_file(path, &format!("{text}# by hand\n"));
        refused(&h, &mut p, &format!("{path} {stale}"));
        // The record stays, so the user can put the file back and undo.
        h.add_file(path, &text);
        assert_eq!(undo(&h, &mut p).unwrap()["undone"], true);
    }

    let (h, mut p) = changed();
    h.add_file_bytes(ROOT, b"# not what the editor holds\n");
    refused(&h, &mut p, &format!("Cargo.toml {stale}"));

    let (h, mut p) = changed();
    let mut other = record();
    other["root"] = json!("/other");
    write_record(&other.to_string());
    refused(&h, &mut p, NOTHING);

    let (h, mut p) = changed();
    let mut outside = record();
    outside["files"]["c/Cargo.toml"] = json!(["", ""]);
    write_record(&outside.to_string());
    refused(
        &h,
        &mut p,
        "c/Cargo.toml is not part of this workspace, so nothing was undone.",
    );

    let (h, mut p) = changed();
    write_record("{");
    refused(&h, &mut p, NOTHING);

    let (h, mut p) = changed();
    let padding = " ".repeat(4 * 1024 * 1024);
    write_record(&format!("{}{padding}", record()));
    refused(&h, &mut p, NOTHING);

    let (h, mut p) = changed();
    let h = h.with_capabilities(&["project.read", "process:cargo"]);
    refused(&h, &mut p, "project.write");
}

#[test]
fn undo_puts_back_what_it_wrote_when_a_write_fails() {
    let (h, mut p) = changed();
    // An open editor makes the second file's write fail.
    let text = read(&h, "a/Cargo.toml");
    h.open_editor("a/Cargo.toml", "toml", &text, &[]);
    refused(
        &h,
        &mut p,
        "Could not undo a/Cargo.toml. a/Cargo.toml: the editor has unsaved changes",
    );
}

/// What the workspace reply says about the button.
fn can_undo(h: &MockHost, p: &mut Panel) -> bool {
    let reply = call(h, p, json!({"op":"workspace"})).unwrap();
    assert_eq!(reply["members"].as_object().unwrap().len(), 2);
    reply["canUndo"].as_bool().unwrap()
}

#[test]
fn the_workspace_says_whether_undo_is_there() {
    let h = fixture();
    assert!(!can_undo(&h, &mut Panel::default()));

    let (h, mut p) = changed();
    assert!(can_undo(&h, &mut p));
    // A new instance, as after a reload of the panel.
    assert!(can_undo(&h, &mut Panel::default()));
    for path in ["a/Cargo.toml", LOCK] {
        let text = read(&h, path);
        h.add_file(path, &format!("{text}# by hand\n"));
        assert!(!can_undo(&h, &mut p), "{path}");
        h.add_file(path, &text);
        assert!(can_undo(&h, &mut p), "{path}");
    }
    let good = record();
    let mut other = good.clone();
    other["root"] = json!("/other");
    let mut outside = good.clone();
    outside["files"]["c/Cargo.toml"] = json!(["", ""]);
    for bad in ["{", "", &other.to_string(), &outside.to_string()] {
        write_record(bad);
        assert!(!can_undo(&h, &mut p), "{bad}");
    }
    write_record(&good.to_string());
    assert!(can_undo(&h, &mut p));
    undo(&h, &mut p).unwrap();
    assert!(!can_undo(&h, &mut p));
}

/// Applies an update that alters no file, because the fake Cargo writes none.
fn unchanged(h: &MockHost, p: &mut Panel) {
    let update = json!({"action":"updateAll","scope":":workspace","specs":["sample@1.0.0-beta.1"]});
    let plan = preview(h, p, update).unwrap();
    let reply = apply(h, p, &plan).unwrap();
    assert!(reply["error"].is_null(), "{reply}");
    assert_eq!(reply["unchanged"], true);
    assert_eq!(reply["undo"], "");
}

#[test]
fn a_change_that_alters_no_file_keeps_the_one_before() {
    let h = fixture();
    let mut p = Panel::default();
    let before = files(&h);
    let plan = preview(&h, &mut p, membership(json!({"b":true}))).unwrap();
    assert_eq!(apply(&h, &mut p, &plan).unwrap()["undo"], "");
    assert_ne!(files(&h), before);
    unchanged(&h, &mut p);
    assert!(can_undo(&h, &mut p));
    assert_eq!(undo(&h, &mut p).unwrap()["undone"], true);
    assert_eq!(files(&h), before);
}

#[test]
fn undo_is_not_offered_when_nothing_can_be_undone() {
    // The files were put back by hand, so the record no longer matches them.
    let h = fixture();
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    apply(&h, &mut p, &plan).unwrap();
    h.add_file(ROOT, ROOT_TEXT);
    h.add_file("a/Cargo.toml", A);
    unchanged(&h, &mut p);
    assert!(!can_undo(&h, &mut p));
    refused(&h, &mut p, "Cargo.toml changed or has unsaved edits");

    let h = fixture();
    let large = format!("{ROOT_TEXT}# {}\r\n", "x".repeat(2 * 1024 * 1024));
    h.add_file(ROOT, &large);
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    let reply = apply(&h, &mut p, &plan).unwrap();
    assert_eq!(
        reply["undo"],
        "Undo is not offered: the files are larger than 4 MiB."
    );
    refused(&h, &mut p, NOTHING);

    let h = fixture();
    // A folder where the record goes.
    h.add_external_file(&format!("{}/x", record_path()), "");
    let mut p = Panel::default();
    let plan = preview(&h, &mut p, remove()).unwrap();
    let reply = apply(&h, &mut p, &plan).unwrap();
    assert!(reply["error"].is_null(), "{reply}");
    let reason = reply["undo"].as_str().unwrap();
    assert!(
        reason.starts_with("Undo is not offered: it could not be saved."),
        "{reason}"
    );
}

/// The comment goes away with the entry, so each letter is in the record once.
#[test]
fn undo_is_offered_up_to_exactly_the_limit() {
    let changed = |letters: usize| {
        let h = fixture();
        let line = format!("sample='1' # {}\r\n", "x".repeat(letters));
        h.add_file(ROOT, &ROOT_TEXT.replace("sample='1'\r\n", &line));
        let mut p = Panel::default();
        let before = files(&h);
        let plan = preview(&h, &mut p, remove()).unwrap();
        let reply = apply(&h, &mut p, &plan).unwrap();
        assert!(reply["error"].is_null(), "{}", reply["error"]);
        (h, p, before, reply["undo"].clone())
    };
    let size = || host::fs::read_file(&record_path()).unwrap().len();
    let limit = 4 * 1024 * 1024;
    let first = changed(0);
    let letters = limit - size();
    drop(first);

    let (h, mut p, before, reason) = changed(letters);
    assert_eq!(reason, "");
    assert_eq!(size(), limit);
    assert!(can_undo(&h, &mut p), "a record of {limit} bytes");
    undo(&h, &mut p).unwrap();
    assert!(files(&h) == before);
    drop(h);

    let (h, mut p, _, reason) = changed(letters + 1);
    assert_eq!(
        reason,
        "Undo is not offered: the files are larger than 4 MiB."
    );
    assert!(!can_undo(&h, &mut p));
}

#[test]
fn record_names_are_stable() {
    // FNV-1a 64 of "/project", computed outside the plugin.
    assert_eq!(
        store::file_name("/project", ".undo.json"),
        "4129dca95035745f.undo.json"
    );
    assert_eq!(
        store::file_name("/project/", ".undo.json"),
        store::file_name("/project", ".undo.json")
    );
    assert_eq!(
        store::file_name(r"\\?\c:\p", ".undo.json"),
        store::file_name("C:/p", ".undo.json")
    );
}
