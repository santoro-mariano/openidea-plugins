//! Files that are open in the editor while a change or Undo runs.
use super::*;

const UNSAVED: &str = "has unsaved edits";

fn undo(h: &MockHost, p: &mut Panel) -> Outcome<Value> {
    call(h, p, json!({"op":"undo"}))
}
fn open(h: &MockHost, path: &str, text: &str) {
    h.open_editor(path, "toml", text, &[]);
}
/// The mock holds one editor, so another file closes the first.
fn close(h: &MockHost) {
    open(h, "notes.md", "");
}
fn files(h: &MockHost) -> [String; 4] {
    [ROOT, "a/Cargo.toml", "b/Cargo.toml", LOCK].map(|path| disk(h, path))
}

#[test]
fn unsaved_edits_refuse_preview_apply_and_undo() {
    for path in [ROOT, "b/Cargo.toml", LOCK] {
        let h = fixture();
        let mut p = Panel::default();
        let edited = |h: &MockHost| open(h, path, &format!("{}# unsaved\n", disk(h, path)));
        let before = files(&h);

        edited(&h);
        let error = preview(&h, &mut p, remove()).unwrap_err();
        assert!(error.contains(path) && error.contains(UNSAVED), "{error}");
        close(&h);

        let plan = preview(&h, &mut p, remove()).unwrap();
        edited(&h);
        let error = apply(&h, &mut p, &plan).unwrap_err();
        assert!(error.contains(path) && error.contains(UNSAVED), "{error}");
        assert_eq!(files(&h), before);
        close(&h);
        if path == "b/Cargo.toml" {
            continue; // Not a file this change writes.
        }

        let plan = preview(&h, &mut p, remove()).unwrap();
        assert_eq!(apply(&h, &mut p, &plan).unwrap()["undo"], "");
        let after = files(&h);
        edited(&h);
        let error = undo(&h, &mut p).unwrap_err();
        assert!(error.contains(path) && error.contains(UNSAVED), "{error}");
        assert_eq!(files(&h), after);
    }
}

#[test]
fn an_editor_that_only_changes_line_endings_is_saved() {
    let h = fixture();
    let mut p = Panel::default();
    open(&h, ROOT, &ROOT_TEXT.replace("\r\n", "\n"));
    let plan = preview(&h, &mut p, membership(json!({"b":true}))).unwrap();
    let result = apply(&h, &mut p, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_eq!(undo(&h, &mut p).unwrap()["undone"], true);
}

#[test]
fn line_endings_come_back_as_they_were() {
    let h = fixture();
    let mut p = Panel::default();
    let before = files(&h);
    let reviewed = |p: &mut Panel| {
        // The editor holds plain line feeds for a file that has CRLF on disk.
        open(&h, ROOT, &ROOT_TEXT.replace("\r\n", "\n"));
        let plan = preview(&h, p, remove()).unwrap();
        close(&h);
        plan
    };
    let plan = reviewed(&mut p);
    process(&h, metadata(), true);
    let result = apply(&h, &mut p, &plan).unwrap();
    assert_eq!(result["error"], "resolution failed");
    assert_eq!(files(&h), before);

    process(&h, metadata(), false);
    let plan = reviewed(&mut p);
    let result = apply(&h, &mut p, &plan).unwrap();
    assert!(result["error"].is_null(), "{result}");
    assert_ne!(files(&h), before);
    assert_eq!(undo(&h, &mut p).unwrap()["undone"], true);
    assert_eq!(files(&h), before);
}

#[test]
fn a_byte_order_mark_is_not_an_unsaved_edit() {
    let h = fixture();
    h.add_file_bytes(ROOT, format!("\u{feff}{ROOT_TEXT}").as_bytes());
    let plan = preview(&h, &mut Panel::default(), remove()).unwrap();
    assert!(
        !plan["preview"].as_str().unwrap().contains('\u{feff}'),
        "{plan}"
    );
}
