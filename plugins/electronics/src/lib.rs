const HELPER: &str = "openidea-board-helper";
include!("../../../tools/panel/bridge.rs");

#[cfg(target_arch = "wasm32")]
const BUNDLE: &[u8] = include_bytes!(env!("BOARD_HELPER_LINUX_X64"));
#[cfg(all(test, not(target_arch = "wasm32")))]
const BUNDLE: &[u8] = b"fixture helper";
#[cfg(all(not(test), not(target_arch = "wasm32")))]
const BUNDLE: &[u8] = &[];

impl Panel {
    fn install_helper(&self) -> Result<String, Error> {
        if self.worker.is_some() {
            return Err("The helper is running. Close Board Console before replacing it.".into());
        }
        if !self.allow_chmod {
            return Err(
                "Allow process:chmod in Board Console permissions, then retry installation.".into(),
            );
        }
        if BUNDLE.is_empty() {
            return Err("This build has no bundled helper.".into());
        }
        let path = format!("{}/{HELPER}", host::fs::plugin_dir()?);
        if !host::confirm(
            "Install Board Console helper?",
            &format!(
                "Only continue on a Linux x86-64 project host. This will write or replace the private helper at {path} and run chmod 700 on it. You must approve the executable separately."
            ),
        )? {
            return Ok(format!(">{DONE}"));
        }
        host::fs::write_bytes(&path, BUNDLE)?;
        if host::fs::read_bytes(&path)? != BUNDLE {
            return Err("The installed helper does not match the bundled file.".into());
        }
        let result = host::run_process("chmod", &["700".into(), "--".into(), path.clone()], None)?;
        if result.status != Some(0) {
            return Err(
                "chmod failed. Check permissions on the plugin's private directory.".into(),
            );
        }
        let event = serde_json::json!({"helperPath": path});
        Ok(format!(">{event}\n{DONE}"))
    }
}

const DONE: &str = "{\"done\":true}\n";

#[test]
fn native_monitor_uses_only_the_board_helper() {
    let host = openidea_plugin::mock::MockHost::install()
        .with_capabilities(&["project.read", "process:openidea-board-helper"]);
    host.set_project_root(Some("/project"));
    host.on_process("openidea-board-helper", |args, _| {
        assert_eq!(args, ["--stdio-v1"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    });
    let mut panel = Panel::default();
    let result = panel
        .exchange(r#"{"op":"scan"}"#, &host.invocation())
        .unwrap();
    assert!(result.ends_with("echo: {\"op\":\"scan\"}\n"));
    assert!(panel.exchange("{}\n{}", &host.invocation()).is_err());
}

#[cfg(test)]
mod setup_tests {
    use super::*;
    use openidea_plugin::{Context, ProcessOutput, mock::MockHost};

    fn send(panel: &mut Panel, host: &MockHost, op: &str) -> String {
        let request = format!(r#"{{"op":"{op}"}}"#);
        panel
            .handle(
                "electronics",
                ViewEvent::Message(request),
                &host.invocation(),
            )
            .unwrap();
        host.view_messages().last().unwrap().1.clone()
    }

    #[test]
    fn setup_requires_permission_and_confirmation_and_only_changes_the_private_helper() {
        let host = MockHost::install().with_capabilities(&["project.read", "process:chmod"]);
        host.set_project_root(Some("/project"));
        let mut panel = Panel::default();
        let dir = host::fs::plugin_dir().unwrap();
        assert!(send(&mut panel, &host, "installHelper").contains("process:chmod"));
        assert!(host::fs::read_dir(&dir).unwrap().is_empty());
        assert!(send(&mut panel, &host, "permissions").contains("done"));
        assert_eq!(host.opened_permissions(), 1);
        panel
            .activate(&Context {
                capabilities: vec!["process:chmod".into()],
                ..Default::default()
            })
            .unwrap();
        host.answer_next_prompt(None);
        assert!(!send(&mut panel, &host, "installHelper").contains("helperPath"));
        assert!(host::fs::read_dir(&dir).unwrap().is_empty());
        assert!(host.process_runs().is_empty());

        let path = format!("{dir}/{HELPER}");
        let expected = path.clone();
        host.on_process("chmod", move |args, _| {
            assert_eq!(args, ["700", "--", &expected]);
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });
        host.answer_next_prompt(Some(&[]));
        let reply = send(&mut panel, &host, "installHelper");
        assert!(
            reply.contains("helperPath") && reply.contains(&path),
            "{reply}"
        );
        assert_eq!(host::fs::read_bytes(&path).unwrap(), b"fixture helper");
        assert_eq!(host.process_runs().len(), 1);
    }

    #[test]
    fn failed_chmod_does_not_report_a_ready_helper() {
        let host = MockHost::install().with_capabilities(&["project.read", "process:chmod"]);
        host.set_project_root(Some("/project"));
        let mut panel = Panel::default();
        panel
            .activate(&Context {
                capabilities: vec!["process:chmod".into()],
                ..Default::default()
            })
            .unwrap();
        host.on_process("chmod", |_, _| {
            Ok(ProcessOutput {
                status: Some(1),
                stdout: String::new(),
                stderr: "failed".into(),
            })
        });
        host.answer_next_prompt(Some(&[]));
        let reply = send(&mut panel, &host, "installHelper");
        assert!(reply.starts_with('!') && reply.contains("chmod"), "{reply}");
        assert!(!reply.contains("helperPath"));
    }
}

#[test]
fn missing_helper_still_previews_project_targets_without_running_tools() {
    use serde_json::json;
    let host = openidea_plugin::mock::MockHost::install().with_capabilities(&["project.read"]);
    host.set_project_root(Some("/project"));
    for path in [
        "blink/blink.ino",
        "image.ELF",
        "app.uf2",
        "device.dfu",
        "-skip.elf",
        "deep/sub/file.ino",
        ".hidden/b.ino",
    ] {
        host.add_file(path, "");
    }
    host.add_file("platformio.ini", "[env:uno]\n[env:--flag]\n[env:../escape]");
    Panel::default()
        .handle(
            "electronics",
            ViewEvent::Message(r#"{"op":"scan"}"#.into()),
            &host.invocation(),
        )
        .unwrap();
    let messages = host.view_messages();
    let preview = messages
        .iter()
        .find_map(|(_, s)| serde_json::from_str::<serde_json::Value>(s.strip_prefix('>')?).ok())
        .expect("project preview");
    let p = &preview["preview"];
    assert_eq!(p["pico"]["targets"], json!(["app.uf2", "image.ELF"]));
    assert_eq!(p["esp"]["targets"], json!(["image.ELF"]));
    assert_eq!(p["arduino"]["targets"], json!(["blink/blink.ino"]));
    assert_eq!(p["platformio"]["targets"], json!(["uno"]));
    assert_eq!(p["dfu"]["targets"], json!(["device.dfu"]));
    assert_eq!(p["pico"]["tool"], "picotool");
    assert!(host.process_runs().is_empty());
}

mod catalog;
mod runner;

fn project_preview(ctx: &Invocation) -> Option<String> {
    use catalog::{PROVIDERS, Provider, safe_component};
    use serde_json::json;
    let project = ctx.project()?;
    let root = project.root().ok()?;
    let prefix = format!("{}/", root.trim_end_matches('/'));
    let mut files = Vec::new();
    for glob in ["*.*", "*/*.*"] {
        for file in project.find_files(glob, 2048).unwrap_or_default() {
            if let Some(relative) = file.strip_prefix(&prefix)
                && relative.split('/').count() <= 2
                && relative.split('/').all(safe_component)
            {
                files.push(relative.to_owned());
            }
        }
    }
    files.sort();
    files.dedup();
    let mut profiles = std::collections::BTreeMap::new();
    for (provider, label, hint) in PROVIDERS {
        let targets = if provider == Provider::Platformio {
            catalog::environments(&project.read_file("platformio.ini").unwrap_or_default())
        } else {
            files
                .iter()
                .filter(|path| provider.accepts(path))
                .cloned()
                .collect()
        };
        profiles.insert(
            provider,
            json!({"label":label,"tool":provider.default_tool(),"hint":hint,"targets":targets}),
        );
    }
    let event = json!({"preview":profiles});
    Some(format!(">{event}\n"))
}

#[test]
fn pico_settings_are_derived_from_the_project_before_sending_a_flash() {
    use serde_json::{Value, json};
    let host = openidea_plugin::mock::MockHost::install()
        .with_capabilities(&["project.read", "process:openidea-board-helper"]);
    host.set_project_root(Some("/project"));
    host.on_process(HELPER, |_, _| {
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    });
    let mut panel = Panel::default();
    let send = |panel: &mut Panel, target: &str| {
        let msg = json!({"op":"flash","provider":"pico","target":target,"confirmed":true,"picoSettings":{"update":true}});
        panel
            .exchange(&msg.to_string(), &host.invocation())
            .unwrap()
    };
    let payload = |reply: String| {
        serde_json::from_str::<Value>(reply.split_once("echo: ").unwrap().1).unwrap()
    };
    let defaults = json!({"verify":true,"execute":true,"update":false,"elf":false});
    assert_eq!(
        payload(send(&mut panel, "fw.elf"))["picoSettings"],
        defaults
    );
    for runner in [
        "'picotool load -u -v -x -t elf'",
        "['picotool','load','--update','--verify','--execute','-t','elf']",
    ] {
        host.add_file(
            ".cargo/config.toml",
            &format!("[build]\ntarget='arm'\n[target.arm]\nrunner={runner}"),
        );
        assert_eq!(
            payload(send(&mut panel, "demo:firmware"))["picoSettings"],
            json!({"verify":true,"execute":true,"update":true,"elf":true})
        );
    }
    host.add_file(
        ".cargo/config.toml",
        r#"[target.'cfg(all(target_arch = "arm", target_os = "none"))']
runner = "picotool load -u -v -x -t elf"
[build]
target = "thumbv8m.main-none-eabihf""#,
    );
    assert_eq!(
        payload(send(&mut panel, "demo:firmware"))["picoSettings"],
        json!({"verify":true,"execute":true,"update":true,"elf":true})
    );
    for runner in [
        "picotool load --bus 2",
        "other load",
        "picotool load -t",
        "picotool load elf",
    ] {
        host.add_file(
            ".cargo/config.toml",
            &format!("[build]\ntarget='arm'\n[target.arm]\nrunner='{runner}'"),
        );
        let reply = send(&mut panel, "fw.elf");
        assert!(
            reply.starts_with('?')
                && reply.contains("error")
                && reply.contains("done")
                && !reply.contains("echo:"),
            "{reply}"
        );
        assert!(
            payload(send(&mut panel, "fw.UF2"))
                .get("picoSettings")
                .is_none()
        );
    }
}
