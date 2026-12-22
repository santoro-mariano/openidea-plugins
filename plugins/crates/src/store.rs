//! What outlives the instance, in the plugin's private folder.
use super::*;
use serde::{Deserialize, Serialize};

const LIMIT: usize = 4 << 20;

/// The last applied change: each file it changed, before and after.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UndoRecord {
    root: String,
    pub files: BTreeMap<String, (String, String)>,
}

/// One file per project, named by an FNV-1a hash of its normalized root.
pub fn file_name(root: &str, suffix: &str) -> String {
    let hash = workspace::normalize(root)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    format!("{hash:016x}{suffix}")
}

fn path(root: &str) -> Outcome<String> {
    let dir = host::fs::plugin_dir().map_err(explain)?;
    Ok(format!("{dir}/{}", file_name(root, ".undo.json")))
}

/// Replaces the record of `root`, or returns why Undo cannot be offered.
pub fn save(root: &str, files: BTreeMap<String, (String, String)>) -> Outcome<()> {
    if files.values().all(|(before, after)| before == after) {
        return Err("no file changed.".into());
    }
    let record = UndoRecord {
        root: root.into(),
        files,
    };
    let text = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    if text.len() > LIMIT {
        return Err("the files are larger than 4 MiB.".into());
    }
    path(root)
        .and_then(|path| host::fs::write_file(&path, &text).map_err(explain))
        .map_err(|e| format!("it could not be saved. {e}"))
}

/// The record of `root`. One that cannot be read or parsed counts as none.
pub fn load(root: &str) -> Option<UndoRecord> {
    let text = host::fs::read_file(&path(root).ok()?).ok()?;
    if text.len() > LIMIT {
        return None;
    }
    serde_json::from_str(&text)
        .ok()
        .filter(|record: &UndoRecord| record.root == root)
}

/// Empties the record: the plugin's folder has no delete.
pub fn clear(root: &str) {
    if let Ok(path) = path(root) {
        // A record that stays is refused anyway: the files no longer match it.
        let _ = host::fs::write_file(&path, "");
    }
}
