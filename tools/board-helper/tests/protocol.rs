#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn live_scan_and_rejections() {
    let dir = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")).unwrap();
    let root = dir.path();
    fs::create_dir(root.join("blink")).unwrap();
    for file in [
        "app.elf",
        "app.uf2",
        "device.dfu",
        "blink/blink.ino",
        "-bad.elf",
    ] {
        fs::write(root.join(file), "").unwrap();
    }
    std::os::unix::fs::symlink("app.elf", root.join("other.elf")).unwrap();
    fs::write(
        root.join("platformio.ini"),
        "[env:uno]\n[env:esp32dev]\n[env:--help]",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_openidea-board-helper"))
        .arg("--stdio-v1")
        .current_dir(root)
        .env("PATH", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut send = |msg: Value| {
        writeln!(input, "{msg}").unwrap();
        let response: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap(),
            json!({"done":true})
        );
        response
    };
    let result = send(json!({"op":"scan"}));
    let profiles = &result["profiles"];
    assert_eq!(profiles["pico"]["targets"], json!(["app.elf", "app.uf2"]));
    assert_eq!(profiles["esp"]["targets"], json!(["app.elf"]));
    assert_eq!(profiles["arduino"]["targets"], json!(["blink/blink.ino"]));
    assert_eq!(profiles["arduino"]["missing"], "arduino-cli");
    assert_eq!(
        profiles["platformio"]["targets"],
        json!(["uno", "esp32dev"])
    );
    assert_eq!(profiles["dfu"]["targets"], json!(["device.dfu"]));
    assert!(result["baud"].as_array().unwrap().contains(&json!(115200)));
    for invalid in [
        json!({"op":"shell"}),
        json!({"op":"flash","provider":"esp"}),
        json!({"op":"connect","port":"/dev/null","baud":115200}),
        json!({"op":"send","text":"line"}),
    ] {
        assert!(send(invalid)["error"].is_string());
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}
