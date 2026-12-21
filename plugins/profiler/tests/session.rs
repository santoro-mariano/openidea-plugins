#![cfg(any(target_os = "linux", target_os = "macos", windows))]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};
#[test]
fn profiles_only_the_selected_binary_and_stops_it() {
    let dir = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")).unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='sample'\nversion='0.1.0'\nedition='2024'\n[workspace]\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.rs"),
        r#"fn main() {
        let _task=std::thread::spawn(||std::thread::sleep(std::time::Duration::from_secs(8)));
        let memory=vec![42u8; 4*1024*1024];
        let start=std::time::Instant::now();
        while start.elapsed().as_millis()<1250 {std::hint::black_box(&memory);}
        std::process::exit(7);
    }"#,
    )
    .unwrap();
    fs::write(
        root.join("build.rs"),
        r#"fn main() {
        let start = std::time::Instant::now();
        while !std::path::Path::new("progress-seen").exists() {
            assert!(start.elapsed().as_secs() < 5, "No live Cargo output");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }"#,
    )
    .unwrap();
    let helper = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_openidea-rust-profiler"));
        cmd.current_dir(root)
            .env_remove("CARGO_TARGET_DIR")
            .env("CARGO_BUILD_TARGET", "thumbv8m.main-none-eabihf")
            .env("CARGO_NET_OFFLINE", "true")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        cmd
    };
    let mut list = helper().arg("--list").spawn().unwrap();
    let targets: Value = serde_json::from_reader(list.stdout.take().unwrap()).unwrap();
    assert!(list.wait().unwrap().success());
    assert_eq!(
        targets,
        json!({"buildLog":true,"targets":["sample:sample"]})
    );
    for stop in [false, true] {
        let mut child = helper()
            .args(["--profile", "sample:sample"])
            .spawn()
            .unwrap();
        let mut events = vec![];
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            let event: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if event["build"]
                .as_str()
                .is_some_and(|line| line.contains("Compiling sample"))
            {
                fs::write(root.join("progress-seen"), "").unwrap();
            }
            if stop && event.get("sample").is_some() {
                writeln!(child.stdin.as_mut().unwrap(), "stop").unwrap();
            }
            events.push(event);
        }
        assert!(child.wait().unwrap().success(), "{events:?}");
        let last = events.last().unwrap();
        if stop {
            assert_eq!(last["stopped"], true);
        } else {
            assert!(
                root.join("progress-seen").exists(),
                "No live compile event: {events:?}"
            );
            assert_eq!(last["exit"], 7, "{events:?}");
            assert!(
                events
                    .iter()
                    .any(|e| e["sample"]["rss"].as_u64().unwrap_or(0) > 0
                        && e["sample"]["threads"].as_u64().unwrap_or(0) >= 2
                        && e["sample"]["cpu"].as_f64().unwrap_or(0.) > 0.),
                "{events:?}"
            );
        }
    }
}
