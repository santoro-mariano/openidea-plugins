use crate::{devices, linux::emit};
use anyhow::{Context, bail};
use anyhow::{Result, ensure};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use std::{
    io::Read,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    process::{Command, Stdio},
    time::Instant,
};

#[path = "../../../plugins/electronics/src/catalog.rs"]
mod catalog;
use Provider::*;
pub use catalog::Provider;
use catalog::{PROVIDERS, environments, safe_component, valid_id};

fn executable(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}
impl Provider {
    fn tool(self) -> &'static str {
        if self == Platformio && executable("pio").is_some() {
            "pio"
        } else {
            self.default_tool()
        }
    }
    fn local(self, root: &Path) -> Vec<String> {
        if self == Platformio {
            return environments(
                &fs::read_to_string(root.join("platformio.ini")).unwrap_or_default(),
            );
        }
        let mut choices = vec![];
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            for path in devices::entries(&dir) {
                let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                    continue;
                };
                if !safe_component(name) || path.is_symlink() {
                    continue;
                }
                if path.is_dir() && dir == root {
                    dirs.push(path);
                    continue;
                }
                if path.is_file() && self.accepts(name) {
                    choices.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        choices.sort();
        choices
    }
}
fn run(tool: &str, args: &[String], timeout: u64) -> Result<String> {
    let path = executable(tool)
        .with_context(|| format!("Install {tool} on the project host and add it to PATH."))?;
    let mut child = Command::new(path)
        .args(args)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    fn capture(
        mut reader: impl Read + Send + 'static,
    ) -> thread::JoinHandle<std::io::Result<String>> {
        thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0; 8192];
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                if out.len() > 16 << 20 {
                    out.drain(..8192);
                }
            }
            Ok(String::from_utf8_lossy(&out).into_owned())
        })
    }
    let stdout = capture(child.stdout.take().unwrap());
    let stderr = capture(child.stderr.take().unwrap());
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(timeout) {
            let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
            child.wait()?;
            bail!("{tool} timed out")
        }
        thread::sleep(Duration::from_millis(30));
    };
    let out = stdout
        .join()
        .map_err(|_| anyhow::anyhow!("Output reader failed"))??;
    let err = stderr
        .join()
        .map_err(|_| anyhow::anyhow!("Error reader failed"))??;
    if !err.is_empty() {
        log(&err);
    }
    if !out.is_empty() && tool != "cargo" {
        log(&out);
    }
    ensure!(status.success(), "{tool} failed with {status}");
    Ok(out)
}
fn log(text: &str) {
    let start = text.ceil_char_boundary(text.len().saturating_sub(30000));
    emit(json!({"log":&text[start..]}));
}
fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
fn binaries() -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        targets: Vec<Target>,
    }
    #[derive(Deserialize)]
    struct Target {
        name: String,
        kind: Vec<String>,
    }
    let data: Metadata = serde_json::from_str(&run(
        "cargo",
        &args(&[
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ]),
        20,
    )?)?;
    let mut result = vec![];
    for pkg in data.packages {
        for t in pkg.targets {
            if t.kind.iter().any(|k| k == "bin") {
                result.push(format!("{}:{}", pkg.name, t.name));
            }
        }
    }
    Ok(result)
}

pub fn profiles() -> Value {
    let bins = if Path::new("Cargo.toml").is_file() && executable("cargo").is_some() {
        binaries().unwrap_or_else(|e| {
            log(&format!("Cargo discovery failed. {e}\n"));
            vec![]
        })
    } else {
        vec![]
    };
    let mut profiles = std::collections::BTreeMap::new();
    for (provider, label, hint) in PROVIDERS {
        let tool = provider.tool();
        let mut targets = if matches!(provider, Pico | Esp) {
            bins.clone()
        } else {
            vec![]
        };
        targets.extend(provider.local(Path::new(".")));
        profiles.insert(provider,json!({
            "label":label,"tool":tool,"hint":hint,"targets":targets,"devices":devices::list(provider),
            "missing":if executable(tool).is_some(){""}else{tool}
        }));
    }
    json!(profiles)
}

#[derive(Deserialize)]
pub struct Upload {
    pub provider: Provider,
    board: String,
    identity: String,
    target: String,
    option: String,
    confirmed: bool,
    #[serde(rename = "picoSettings")]
    pico_settings: Option<catalog::PicoSettings>,
}
impl Upload {
    pub fn validate(&self, devices: &devices::Devices) -> Result<()> {
        ensure!(self.confirmed, "Confirm the upload first.");
        ensure!(
            !self.identity.is_empty() && devices.get(&self.board) == Some(&self.identity),
            "Selected device changed. Refresh and select it again."
        );
        Ok(())
    }
    fn command(&self, image: &str) -> Result<Vec<String>> {
        let (port, opt) = (&self.board, &self.option);
        Ok(match self.provider {
            Pico => {
                let (bus, addr) = port.split_once(':').context("Invalid USB address")?;
                let mut cmd = if image.to_lowercase().ends_with(".uf2") {
                    args(&["load", "-v", "-x"])
                } else {
                    let settings = self
                        .pico_settings
                        .as_ref()
                        .context("Update Board Console before uploading Pico ELF firmware.")?;
                    let mut flags = args(&["load"]);
                    if settings.update {
                        flags.push("-u".into());
                    }
                    if settings.verify {
                        flags.push("-v".into());
                    }
                    if settings.execute {
                        flags.push("-x".into());
                    }
                    if settings.elf {
                        flags.extend(args(&["-t", "elf"]));
                    }
                    flags
                };
                cmd.extend(args(&[image, "--bus", bus, "--address", addr]));
                cmd
            }
            Esp => args(&["flash", "--non-interactive", "--port", port, image]),
            Arduino => {
                ensure!(
                    opt.split(':').count() == 3 && opt.split(':').all(valid_id),
                    "Enter a board ID such as arduino:avr:uno"
                );
                args(&["compile", "--upload", "--fqbn", opt, "--port", port, image])
            }
            Platformio => args(&[
                "run",
                "--environment",
                image,
                "--target",
                "upload",
                "--upload-port",
                port,
            ]),
            Dfu => {
                ensure!(
                    opt.len() <= 3
                        && opt.bytes().all(|b| b.is_ascii_digit())
                        && opt.parse::<u8>().is_ok(),
                    "Select a DFU alternate setting from 0 to 255"
                );
                args(&["--path", port, "--alt", opt, "--download", image])
            }
        })
    }
    fn image(&self) -> Result<String> {
        if matches!(self.provider, Pico | Esp)
            && let Some((pkg, bin)) = self.target.split_once(':')
        {
            ensure!(binaries()?.contains(&self.target), "Unknown Cargo target");
            log(&format!("Building {}…\n", self.target));
            let out = run(
                "cargo",
                &args(&[
                    "build",
                    "--locked",
                    "-p",
                    pkg,
                    "--bin",
                    bin,
                    "--message-format=json-render-diagnostics",
                ]),
                300,
            )?;
            for line in out.lines() {
                let row: Value = serde_json::from_str(line)?;
                if row["target"]["name"] == bin
                    && row["reason"] == "compiler-artifact"
                    && let Some(path) = row["executable"].as_str()
                    && Path::new(path).is_absolute()
                    && Path::new(path).is_file()
                {
                    return Ok(path.to_owned());
                }
            }
            bail!("No firmware executable produced")
        }
        ensure!(
            self.provider.local(Path::new(".")).contains(&self.target),
            "Refresh and select an available firmware target."
        );
        Ok(self.target.clone())
    }
    pub fn flash(&self) -> Result<()> {
        let image = self.image()?;
        let cmd = self.command(&image)?;
        let tool = self.provider.tool();
        self.validate(&devices::list(self.provider))?;
        log(&format!("Running {tool} {}\n", cmd.join(" ")));
        run(tool, &cmd, 600)?;
        log("Flash complete.\n");
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pico_settings_never_override_the_selected_device() {
        let mut msg = json!({"provider":"pico","board":"2:3","identity":"one","confirmed":true,"option":"","target":"app.elf","picoSettings":{"verify":true,"execute":false,"elf":true,"update":true}});
        let u: Upload = serde_json::from_value(msg.clone()).unwrap();
        assert_eq!(
            u.command("app.elf").unwrap(),
            [
                "load",
                "-u",
                "-v",
                "-t",
                "elf",
                "app.elf",
                "--bus",
                "2",
                "--address",
                "3"
            ]
        );
        msg["picoSettings"]["bus"] = json!(1);
        assert!(serde_json::from_value::<Upload>(msg).is_err());
    }

    #[test]
    fn upload_guards_and_arguments() {
        let mut u = Upload {
            provider: Pico,
            board: "2:3".into(),
            target: "../bad.elf".into(),
            option: String::new(),
            identity: "one".into(),
            confirmed: false,
            pico_settings: None,
        };
        let mut ds = devices::Devices::from([(u.board.clone(), u.identity.clone())]);
        assert!(u.validate(&ds).is_err());
        u.confirmed = true;
        u.validate(&ds).unwrap();
        ds.insert(u.board.clone(), "other".into());
        assert!(u.validate(&ds).is_err());
        assert!(u.image().is_err());
        assert_eq!(
            u.command("a.uf2").unwrap(),
            ["load", "-v", "-x", "a.uf2", "--bus", "2", "--address", "3"]
        );
        u.provider = Esp;
        assert_eq!(
            u.command("a.elf").unwrap(),
            ["flash", "--non-interactive", "--port", "2:3", "a.elf"]
        );
        u.provider = Arduino;
        u.option = "--help".into();
        assert!(u.command("blink.ino").is_err());
        u.option = "arduino:avr:uno".into();
        assert_eq!(
            u.command("blink.ino").unwrap(),
            [
                "compile",
                "--upload",
                "--fqbn",
                "arduino:avr:uno",
                "--port",
                "2:3",
                "blink.ino"
            ]
        );
        u.provider = Platformio;
        assert_eq!(
            u.command("uno").unwrap(),
            [
                "run",
                "--environment",
                "uno",
                "--target",
                "upload",
                "--upload-port",
                "2:3"
            ]
        );
        u.provider = Dfu;
        assert!(u.command("app.dfu").is_err());
        u.option = "1".into();
        assert_eq!(
            u.command("app.dfu").unwrap(),
            ["--path", "2:3", "--alt", "1", "--download", "app.dfu"]
        );
    }
    #[test]
    fn missing_pico_settings_fail_closed_for_elf() {
        let u: Upload = serde_json::from_value(json!({"provider":"pico","board":"2:3","identity":"one","confirmed":true,"option":"","target":"app.elf"})).unwrap();
        assert!(u.command("app.elf").is_err());
        assert!(u.command("app.uf2").is_ok());
    }
}
