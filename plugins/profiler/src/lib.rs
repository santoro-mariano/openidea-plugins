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
    fn setup_requires_grant_and_confirmation() {
        let host = MockHost::install().with_capabilities(&["project.read", "process:chmod"]);
        host.set_project_root(Some("/first"));
        let mut panel = Panel::default();
        assert!(panel.exchange("install", &host.invocation()).is_err());
        panel
            .activate(&openidea_plugin::Context {
                capabilities: vec!["process:chmod".into()],
                ..Default::default()
            })
            .unwrap();
        host.answer_next_prompt(None);
        panel.exchange("install", &host.invocation()).unwrap();
        assert!(host.process_runs().is_empty());
        host.answer_next_prompt(Some(&[]));
        host.on_process("chmod", |args, _| {
            assert_eq!(&args[..2], ["700", "--"]);
            assert!(args[2].ends_with(HELPER));
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });
        let reply = panel.exchange("install", &host.invocation()).unwrap();
        assert!(reply.contains("helperPath"));
    }
}

use openidea_plugin::{
    Error, Invocation, Plugin, host, register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};
use serde_json::{Value, json};

const HELPER: &str = "openidea-rust-profiler";
#[cfg(target_arch = "wasm32")]
const BUNDLE: &[u8] = include_bytes!(env!("PROFILER_LINUX_X64"));
#[cfg(not(target_arch = "wasm32"))]
const BUNDLE: &[u8] = b"fixture";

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
    fn install(&self) -> Result<Value, Error> {
        if !self.allow_chmod {
            return Err("Allow process:chmod in Permissions to install the helper.".into());
        }
        let path = format!(
            "{}/{}-{HELPER}",
            host::fs::plugin_dir()?,
            env!("CARGO_PKG_VERSION")
        );
        if !host::confirm(
            "Install Rust Profiler helper?",
            &format!(
                "Linux x86-64 only. Write the bundled executable to {path} and run chmod 700 on it? You must approve the helper separately."
            ),
        )? {
            return Ok(json!({"cancelled":true}));
        }
        host::fs::write_bytes(&path, BUNDLE)?;
        if host::fs::read_bytes(&path)? != BUNDLE {
            return Err("Helper verification failed".into());
        }
        if host::run_process("chmod", &["700".into(), "--".into(), path.clone()], None)?.status
            != Some(0)
        {
            return Err("Could not make the helper executable.".into());
        }
        Ok(json!({"helperPath":path}))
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
            if request == "install" {
                return Ok(self.install()?.to_string());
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
                Err(e) => return Ok(json!({"setup":e.to_string()}).to_string()),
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
