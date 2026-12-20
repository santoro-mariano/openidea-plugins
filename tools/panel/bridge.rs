use openidea_plugin::{
    Error, Invocation, Plugin, host, register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};

#[derive(Default)]
pub struct Panel {
    allow_chmod: bool,
    worker: Option<(String, host::Child)>,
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
    fn exchange(&mut self, request: &str, ctx: &Invocation) -> Result<String, Error> {
        let project = ctx.project().ok_or("Open a trusted project first.")?;
        let root = project.root()?;
        if self.worker.as_ref().is_some_and(|(key, _)| key != &root) {
            self.worker = None;
        }
        match request {
            r#"{"op":"permissions"}"# => {
                host::open_permissions()?;
                return Ok(format!(">{DONE}"));
            }
            r#"{"op":"installHelper"}"# => return self.install_helper(),
            _ => (),
        }
        let prepared = if request == "poll" {
            None
        } else {
            if request.len() > 8192 || request.contains(['\n', '\r']) {
                return Err("Invalid request".into());
            }
            match runner::prepare(request, &project) {
                Ok(msg) if msg.len() <= 8192 => Some(msg),
                Ok(_) => return Err("Request too large".into()),
                Err(e) => {
                    let event = serde_json::json!({"error":e.to_string(), "done":true});
                    return Ok(format!("?{event}"));
                }
            }
        };
        if self.worker.is_none() {
            if request == "poll" {
                return Ok(">".into());
            }
            let cmd = host::Command::new(HELPER).args(["--stdio-v1"]);
            let child = host::start_stream(&cmd, Some(&project), None).map_err(|e|
                Error::Failed(format!("Check that {HELPER} is on the project host PATH and allow process:{HELPER} in Board Console permissions. {e}"))
            )?;
            self.worker = Some((root, child));
        }
        let (_, child) = self.worker.as_ref().unwrap();
        if let Some(request) = prepared {
            child.write(&format!("{request}\n"))?;
        }
        let chunk = child.poll(32768)?;
        if chunk.status.is_some() || !chunk.stderr.is_empty() {
            self.worker = None;
            return Ok(format!(
                "!Helper stopped. Check the Board Console helper and project trust. {}",
                chunk.stderr
            ));
        }
        Ok(format!(">{}", chunk.stdout))
    }
}

impl Views for Panel {
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::message("Open the tool window."))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if let ViewEvent::Message(request) = event {
            let reply = self
                .exchange(&request, ctx)
                .unwrap_or_else(|error| format!("!{error}"));
            host::post_view_message(view, &reply)?;
            if request == r#"{"op":"scan"}"#
                && reply.starts_with('!')
                && let Some(preview) = project_preview(ctx)
            {
                host::post_view_message(view, &preview)?;
            }
        }
        Ok(())
    }
}

register_plugin!(Panel, views);

#[cfg(test)]
#[test]
fn sdk_routes_messages_to_the_view_and_respects_grants() {
    use openidea_plugin::mock::MockHost;
    let host =
        MockHost::install().with_capabilities(&["project.read", "process:openidea-board-helper"]);
    host.on_process(HELPER, |_, _| {
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    });
    host.set_project_root(Some("/project"));
    let mut panel = Panel::default();
    let event = || ViewEvent::Message(r#"{"op":"scan"}"#.into());
    panel.handle("test", event(), &host.invocation()).unwrap();
    let messages = host.view_messages();
    assert_eq!(messages[0].0, "test");
    assert!(messages[0].1.ends_with("echo: {\"op\":\"scan\"}\n"));
    drop(panel);
    let denied = MockHost::install().with_capabilities(&["project.read"]);
    denied.set_project_root(Some("/project"));
    Panel::default()
        .handle("test", event(), &denied.invocation())
        .unwrap();
    assert!(denied.view_messages()[0].1.starts_with('!'));
}
