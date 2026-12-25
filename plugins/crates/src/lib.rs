use openidea_plugin::{
    Error, Invocation, Plugin, host, register_plugin,
    views::{View, ViewEvent, Viewport, Views},
};

pub struct Panel {
    pending: Option<Pending>,
    sequence: u64,
    /// The token the review dialog confirmed.
    confirmed: Option<String>,
}

/// The previewed change and the reply that describes it, for the review dialog.
struct Pending {
    plan: changes::Plan,
    review: Value,
}

impl Default for Panel {
    fn default() -> Self {
        // Tokens start from the clock, so a dialog that outlived an instance
        // cannot confirm a plan of the next one.
        let sequence = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as u64);
        Self {
            pending: None,
            sequence,
            confirmed: None,
        }
    }
}

impl Plugin for Panel {
    fn run_command(
        &mut self,
        _: &str,
        _: &Invocation,
        _: Option<&str>,
    ) -> Result<Option<String>, Error> {
        Ok(None)
    }
}

impl Views for Panel {
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::message("Open the tool window."))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view == "cargo-review" {
            if event.closed() {
                return host::post_view_message("crates", "review:closed");
            }
            if let ViewEvent::Message(message) = event {
                if message == "review:ready" {
                    let root = ctx.project().and_then(|project| project.root().ok());
                    let review = self
                        .pending
                        .as_ref()
                        .filter(|pending| root.is_some_and(|root| pending.plan.is_for(&root)))
                        .map_or(&Value::Null, |pending| &pending.review);
                    return host::post_view_message(view, &format!("review:data:{review}"))
                        .or_else(|_| host::post_view_message("crates", "review:error"));
                }
                if let Some(token) = message.strip_prefix("review:apply:")
                    && message.len() <= 64
                {
                    self.confirmed = Some(token.into());
                    host::post_view_message("crates", &message)?;
                    return host::post_view_message(view, "review:close");
                }
            }
            return Ok(());
        }
        if let ViewEvent::Message(request) = event {
            if view == "crates" && request.starts_with("review:") {
                if request == "review:open" {
                    return host::reveal_view("cargo-review")
                        .or_else(|_| host::post_view_message(view, "review:error"));
                }
                return Ok(());
            }
            if let Some(url) = request.strip_prefix("docs:") {
                let authority = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .and_then(|rest| rest.split(['/', '?', '#']).next())
                    .unwrap_or_default();
                if url.len() > 8192
                    || authority.is_empty()
                    || authority.contains('@')
                    || url.contains(['\\', ' '])
                    || url.chars().any(char::is_control)
                    || host::open_url(url).is_err()
                {
                    host::post_view_message(view, "docs-error")?;
                }
                return Ok(());
            }
            let reply = self
                .exchange(&request, ctx)
                .unwrap_or_else(|error| format!("!{error}"));
            host::post_view_message(view, &reply)?;
        }
        Ok(())
    }
}

register_plugin!(Panel, views);

mod changes;
mod cooldown;
use cooldown::Cooldown;
mod registry;
mod store;
#[cfg(test)]
mod tests;
mod workspace;

// For the benchmark alone. The mock host cannot change a file while a command runs, so
// no benchmark that applies a change gets this far.
#[doc(hidden)]
pub use changes::altered_by_cargo;

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};
use workspace::Workspace;

fn display_name(value: &str) -> Option<&str> {
    let name = value.split('<').next()?.trim();
    (!name.is_empty() && !name.contains('@')).then_some(name)
}
type Outcome<T> = Result<T, String>;

fn explain(error: Error) -> String {
    match error {
        Error::Denied(cap) => format!("Allow {cap} in Crate Manager permissions."),
        Error::Failed(msg) | Error::Invalid(msg) => msg,
        other => format!("{other:?}"),
    }
}

/// How a Cargo command failed, with what to tell the user.
enum Failure {
    /// Cargo ran to its end and returned an exit code other than zero.
    Code(String),
    /// Cargo ended without an exit code.
    NoStatus(String),
    /// The host could not run Cargo, or stopped it.
    Host(String),
}
impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        let (Failure::Code(reason) | Failure::NoStatus(reason) | Failure::Host(reason)) = failure;
        reason
    }
}

fn cargo(
    project: &host::Project,
    args: &[String],
) -> Result<openidea_plugin::ProcessOutput, Failure> {
    let cmd = host::Command::new("cargo").args(args.iter().cloned());
    #[cfg(test)]
    tests::sync_out();
    let out = host::run_captured(&cmd, Some(project), None, None);
    #[cfg(test)]
    tests::sync_in(args);
    let out = out.map_err(|e| Failure::Host(explain(e)))?;
    if out.status == Some(0) {
        return Ok(out);
    }
    let reason = if out.stderr.is_empty() {
        "Cargo failed.".into()
    } else {
        out.stderr.chars().take(8000).collect()
    };
    Err(match out.status {
        Some(_) => Failure::Code(reason),
        None => Failure::NoStatus(reason),
    })
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn identifier(s: &str) -> Outcome<&str> {
    if s.len() > 64
        || s.starts_with('-')
        || s.is_empty()
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err("Invalid crate name.".into());
    }
    Ok(s)
}

impl Panel {
    fn exchange(&mut self, request: &str, ctx: &Invocation) -> Outcome<String> {
        if request == "poll" {
            return Ok(">".into());
        }
        if request.len() > 65536 {
            return Err("Request too large.".into());
        }
        let msg: Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let project = ctx.project().ok_or("Open a trusted Cargo project first.")?;
        let op = msg["op"].as_str().unwrap_or_default();
        let _task = match op {
            "workspace" => Some(host::begin_task("Read Cargo workspace", true)),
            "preview" => Some(host::begin_task("Preview Cargo changes", true)),
            "search" => Some(host::begin_task("Search crates.io", true)),
            "details" => Some(host::begin_task("Load crate details", true)),
            "updates" => Some(host::begin_task("Check crate updates", true)),
            _ => None,
        };
        let response = match op {
            "workspace" => {
                let workspace = Workspace::load(&project)?;
                let mut response = serde_json::to_value(&workspace).map_err(|e| e.to_string())?;
                response["audit"] = json!(workspace.audit(&project));
                response["canUndo"] = json!(changes::can_undo(&workspace));
                match Cooldown::read() {
                    Ok(Some(policy)) => response["cooldown"] = json!(policy.label),
                    Err(error) => response["cooldown"] = json!(error),
                    Ok(None) => {}
                }
                response
            }
            "preview" => {
                self.pending = None;
                self.confirmed = None;
                self.sequence = self.sequence.wrapping_add(1);
                match changes::preview(&project, msg, self.sequence) {
                    Ok((plan, review)) => {
                        let reply = review.clone();
                        self.pending = Some(Pending { plan, review });
                        reply
                    }
                    // Still refused: the flag lets the page ask for the workspace change.
                    Err(e) if e == changes::SHARED_REQUIREMENT => {
                        serde_json::json!({"error":e,"sharedRequirement":true})
                    }
                    Err(e) => return Err(e),
                }
            }
            "apply" => {
                let confirmed = self.confirmed.take();
                let Pending { plan, .. } = self.pending.take().ok_or(changes::EXPIRED)?;
                let task = host::begin_task("Apply Cargo changes", false);
                plan.apply(&project, &msg["token"], confirmed.as_deref(), &task)?
            }
            "undo" => {
                let task = host::begin_task("Undo Cargo changes", false);
                changes::undo(&project, &task)?
            }
            "cancel" => {
                self.pending = None;
                self.confirmed = None;
                json!({})
            }
            "search" => registry::search(serde_json::from_value(msg).map_err(|e| e.to_string())?)?,
            "details" => registry::details(
                identifier(msg["name"].as_str().unwrap_or_default())?,
                msg["versionsOnly"] == true,
            )?,
            "eligible" => registry::eligible(
                identifier(msg["name"].as_str().unwrap_or_default())?,
                &msg["current"],
            )?,
            "updates" => registry::updates(&Workspace::load(&project)?)?,
            _ => return Err("Invalid operation.".into()),
        };
        let reply = format!(">{response}\n{{\"done\":true}}\n");
        if reply.len() > 8 << 20 {
            return Err("Response too large for the panel.".into());
        }
        Ok(reply)
    }
}
