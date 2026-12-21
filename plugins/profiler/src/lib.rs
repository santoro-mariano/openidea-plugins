#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{ProcessOutput, mock::MockHost};
    #[test]
    fn only_runs_a_confirmed_target_in_its_own_project() {
        let host = MockHost::install()
            .with_capabilities(&["project.read", "process:openidea-rust-profiler"]);
        host.set_project_root(Some("/first"));
        let mut panel = Panel::default();
        let ctx = host.invocation();
        assert!(panel.exchange("shell", &ctx).is_err());
        assert!(panel.exchange("profile --help", &ctx).is_err());
        host.answer_next_prompt(None);
        assert!(
            panel
                .exchange("profile demo:demo", &ctx)
                .unwrap()
                .contains("cancelled")
        );
        assert!(panel.worker.is_none());
        host.answer_next_prompt(Some(&[]));
        assert!(
            panel
                .exchange("profile demo:demo", &ctx)
                .unwrap()
                .contains(HELPER)
        );
        assert!(panel.exchange("list", &ctx).is_err());
        assert!(panel.exchange("stop", &ctx).is_ok());
        host.set_project_root(Some("/second"));
        assert!(panel.exchange("poll", &host.invocation()).is_err());
        assert!(panel.worker.is_none());
    }
    #[test]
    fn windows_setup_verifies_exe_without_chmod() {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/first"));
        let mut panel = Panel::default();
        assert!(
            panel
                .exchange("install ../windows-x64", &host.invocation())
                .is_err()
        );
        host.answer_next_prompt(Some(&[]));
        let reply = panel
            .exchange("install windows-x64", &host.invocation())
            .unwrap();
        let msg: Value = serde_json::from_str(&reply).unwrap();
        let path = msg["helperPath"].as_str().unwrap();
        assert!(path.ends_with("openidea-rust-profiler.exe"));
        assert_eq!(host::fs::read_bytes(path).unwrap(), b"windows-x64");
        let setup: Value = serde_json::from_str(
            &Panel::default()
                .exchange("setup", &host.invocation())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(setup["installed"]["windows-x64"], path);
        host::fs::write_bytes(path, b"wrong binary").unwrap();
        let setup: Value =
            serde_json::from_str(&panel.exchange("setup", &host.invocation()).unwrap()).unwrap();
        assert!(setup["installed"]["windows-x64"].is_null());
        assert!(host.process_runs().is_empty());
    }

    #[test]
    fn setup_requires_grant_and_confirmation() {
        let host = MockHost::install().with_capabilities(&["project.read", "process:chmod"]);
        host.set_project_root(Some("/first"));
        let mut panel = Panel::default();
        assert!(
            panel
                .exchange("install linux-x64", &host.invocation())
                .is_err()
        );
        panel
            .activate(&openidea_plugin::Context {
                capabilities: vec!["process:chmod".into()],
                ..Default::default()
            })
            .unwrap();
        host.answer_next_prompt(None);
        panel
            .exchange("install linux-x64", &host.invocation())
            .unwrap();
        assert!(host.process_runs().is_empty());
        host.answer_next_prompt(Some(&[]));
        host.on_process("chmod", |args, _| {
            assert_eq!(&args[..2], ["--", "700"]);
            assert!(args.last().unwrap().ends_with(HELPER));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let dir =
                    tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
                        .unwrap();
                let file = dir.path().join("helper");
                std::fs::write(&file, b"fixture").unwrap();
                let status = std::process::Command::new("chmod")
                    .env("POSIXLY_CORRECT", "1")
                    .args(&args[..args.len() - 1])
                    .arg(&file)
                    .current_dir(dir.path())
                    .status()
                    .unwrap();
                assert!(status.success());
                assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o700);
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });
        let reply = panel
            .exchange("install linux-x64", &host.invocation())
            .unwrap();
        assert!(reply.contains("helperPath"));
        for platform in ["macos-arm64", "macos-x64"] {
            host.answer_next_prompt(Some(&[]));
            let reply = panel
                .exchange(&format!("install {platform}"), &host.invocation())
                .unwrap();
            let msg: Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(
                host::fs::read_bytes(msg["helperPath"].as_str().unwrap()).unwrap(),
                platform.as_bytes()
            );
        }
        let setup: Value = serde_json::from_str(
            &Panel::default()
                .exchange("setup", &host.invocation())
                .unwrap(),
        )
        .unwrap();
        for id in ["linux-x64", "macos-arm64", "macos-x64"] {
            let path = setup["installed"][id].as_str().unwrap();
            assert_eq!(host::fs::read_bytes(path).unwrap(), id.as_bytes());
        }
        assert!(setup["installed"]["windows-x64"].is_null());
    }
}

use openidea_plugin::{
    Error, Invocation, Plugin, host, register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};
use serde_json::{Value, json};

const HELPER: &str = "openidea-rust-profiler";
macro_rules! helper {
    ($id:literal, $label:literal, $file:literal) => {{
        #[cfg(all(target_arch = "wasm32", universal))]
        let bytes = include_bytes!(concat!(
            env!("PROFILER_HELPERS"),
            "/profiler-",
            $id,
            "/",
            $file
        ));
        #[cfg(all(target_arch = "wasm32", not(universal)))]
        let bytes = include_bytes!(concat!(env!("PROFILER_HELPERS"), "/", $file));
        #[cfg(not(target_arch = "wasm32"))]
        let bytes = $id.as_bytes();
        ($id, $label, bytes)
    }};
}
const BUNDLES: &[(&str, &str, &[u8])] = &[
    #[cfg(bundle = "linux-x64")]
    helper!("linux-x64", "Linux x64", "openidea-rust-profiler"),
    #[cfg(bundle = "windows-x64")]
    helper!("windows-x64", "Windows x64", "openidea-rust-profiler.exe"),
    #[cfg(bundle = "macos-x64")]
    helper!("macos-x64", "macOS Intel", "openidea-rust-profiler"),
    #[cfg(bundle = "macos-arm64")]
    helper!(
        "macos-arm64",
        "macOS Apple Silicon",
        "openidea-rust-profiler"
    ),
];

#[derive(Default)]
pub struct Panel {
    worker: Option<(String, host::Child)>,
    allow_chmod: bool,
}
impl Plugin for Panel {
    fn activate(&mut self, ctx: &openidea_plugin::Context) -> Result<(), Error> {
        self.allow_chmod = ctx.has("process:chmod");
        Ok(())
    }
    fn run_command(
        &mut self,
        _: &str,
        _: &Invocation,
        _: Option<&str>,
    ) -> Result<Option<String>, Error> {
        Ok(None)
    }
}
impl Panel {
    fn helper_path(platform: &str) -> Result<String, Error> {
        Ok(format!(
            "{}/{}-{platform}-v2-{HELPER}{}",
            host::fs::plugin_dir()?,
            env!("CARGO_PKG_VERSION"),
            if platform == "windows-x64" {
                ".exe"
            } else {
                ""
            }
        ))
    }

    fn setup(&self, reason: &str) -> Result<String, Error> {
        let mut installed = json!({});
        let mut platforms = Vec::new();
        for &(id, label, bytes) in BUNDLES {
            platforms.push((id, label));
            let path = Self::helper_path(id)?;
            if host::fs::read_bytes(&path).is_ok_and(|file| file == bytes) {
                installed[id] = json!(path);
            }
        }
        Ok(json!({"setup":reason,"platforms":platforms,"installed":installed,"chmod":self.allow_chmod}).to_string())
    }

    fn install(&self, platform: &str) -> Result<Value, Error> {
        let &(_, label, bytes) = BUNDLES
            .iter()
            .find(|&&(id, _, _)| id == platform)
            .ok_or("Unsupported project host.")?;
        let windows = platform == "windows-x64";
        if !windows && !self.allow_chmod {
            return Err("Allow process:chmod in Permissions to install the helper.".into());
        }
        let path = Self::helper_path(platform)?;
        let mode = if windows {
            ""
        } else {
            " and run chmod 700 on it"
        };
        if !host::confirm(
            "Install Rust Profiler helper?",
            &format!(
                "Write the bundled {label} executable to {path}{mode}? You must approve the helper separately."
            ),
        )? {
            return Ok(json!({"cancelled":true}));
        }
        host::fs::write_bytes(&path, bytes)?;
        if host::fs::read_bytes(&path)? != bytes {
            return Err("Helper verification failed".into());
        }
        if !windows
            && host::run_process("chmod", &["--".into(), "700".into(), path.clone()], None)?.status
                != Some(0)
        {
            return Err("Could not make the helper executable.".into());
        }
        Ok(json!({"helperPath":path,"platform":platform}))
    }
    fn exchange(&mut self, request: &str, ctx: &Invocation) -> Result<String, Error> {
        let project = ctx.project().ok_or("Open a trusted Cargo project.")?;
        let root = project.root()?;
        if self
            .worker
            .as_ref()
            .is_some_and(|(previous, _)| *previous != root)
        {
            self.worker = None;
            return Err("Project changed. Refresh the target list.".into());
        }
        if request == "permissions" {
            host::open_permissions()?;
            return Ok(json!({"done":true}).to_string());
        }
        if !matches!(request, "poll" | "stop") {
            if self.worker.is_some() {
                return Err("A session is already active.".into());
            }
            if request == "setup" {
                return self.setup("Update the helper to see live build output.");
            }
            if let Some(platform) = request.strip_prefix("install ") {
                return Ok(self.install(platform)?.to_string());
            }
            let args = if request == "list" {
                vec!["--list"]
            } else if let Some(target) = request.strip_prefix("profile ") {
                let valid = |s: &str| {
                    !s.is_empty()
                        && !s.starts_with('-')
                        && s.chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
                };
                if target.len() > 512
                    || !target
                        .split_once(':')
                        .is_some_and(|(p, b)| valid(p) && valid(b))
                {
                    return Err("Invalid Cargo target.".into());
                }
                if !host::confirm(
                    "Profile Rust application?",
                    &format!(
                        "Build and run {target} in release mode in {root}? This executes project code and samples the app's memory, CPU and threads."
                    ),
                )? {
                    return Ok(json!({"cancelled":true}).to_string());
                }
                vec!["--profile", target]
            } else {
                return Err("Unknown profiler action".into());
            };
            let command = host::Command::new(HELPER).args(args);
            let child = match host::start_stream(&command, Some(&project), None) {
                Ok(c) => c,
                Err(e) => return self.setup(&e.to_string()),
            };
            self.worker = Some((root, child));
        }
        let (_, child) = self.worker.as_ref().ok_or("No active session.")?;
        if request == "stop" {
            let _ = child.close_stdin();
        }
        let chunk = match child.poll(65536) {
            Ok(c) => c,
            Err(e) => {
                self.worker = None;
                return Err(e);
            }
        };
        if chunk.status.is_some() {
            self.worker = None;
        }
        Ok(json!({"out":chunk.stdout,"stderr":chunk.stderr,"done":chunk.status.is_some(),"status":chunk.status}).to_string())
    }
}
impl Views for Panel {
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::message("Open Rust Profiler."))
    }
    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if let ViewEvent::Message(request) = event {
            let reply = self
                .exchange(&request, ctx)
                .unwrap_or_else(|e| json!({"error":e.to_string()}).to_string());
            host::post_view_message(view, &reply)?;
        }
        Ok(())
    }
}
register_plugin!(Panel, views);
