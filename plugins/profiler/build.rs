use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=PROFILER_UNIVERSAL");
    println!(
        "cargo:rustc-env=PROFILER_TARGET={}",
        env::var("TARGET").unwrap()
    );
    println!("cargo:rustc-check-cfg=cfg(universal)");
    let universal = env::var("PROFILER_UNIVERSAL").as_deref() == Ok("1");
    if universal {
        println!("cargo:rustc-cfg=universal");
    }
    let wasm = env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "wasm32";
    let all = !wasm || universal;
    let host = env::var("HOST").unwrap();
    let mut found = false;
    for (target, id) in [
        ("x86_64-unknown-linux-gnu", "linux-x64"),
        ("x86_64-pc-windows-msvc", "windows-x64"),
        ("x86_64-apple-darwin", "macos-x64"),
        ("aarch64-apple-darwin", "macos-arm64"),
    ] {
        println!("cargo:rustc-check-cfg=cfg(bundle, values(\"{id}\"))");
        if all || host == target {
            println!("cargo:rustc-cfg=bundle=\"{id}\"");
            found = true;
        }
    }
    assert!(found, "Unsupported profiler build host {host}");
}
