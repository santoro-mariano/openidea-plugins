use crate::{devices, linux::emit};
use anyhow::{Context, bail};
use anyhow::{Result, ensure};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Copy, Clone, Deserialize, Serialize, PartialEq, Eq, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Pico,
    Esp,
    Arduino,
    Platformio,
    Dfu,
}
use Provider::*;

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
        match self {
            Pico => "picotool",
            Esp => "espflash",
            Arduino => "arduino-cli",
            Platformio if executable("pio").is_some() => "pio",
            Platformio => "platformio",
            Dfu => "dfu-util",
        }
    }
    fn local(self, root: &Path) -> Vec<String> {
        if self == Platformio {
            return fs::read_to_string(root.join("platformio.ini"))
                .unwrap_or_default()
                .lines()
                .filter_map(|s| s.trim().strip_prefix("[env:")?.split_once(']').map(|p| p.0))
                .filter(|name| valid_id(name))
                .map(String::from)
                .collect();
        }
        let mut choices = vec![];
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            for path in devices::entries(&dir) {
                let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                    continue;
                };
                if name.starts_with(['-', '.'])
                    || name.contains(':')
                    || name.chars().any(char::is_control)
                    || path.is_symlink()
                {
                    continue;
                }
                if path.is_dir() && dir == root {
                    dirs.push(path);
                    continue;
                }
                let ext = path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if path.is_file()
                    && matches!(
                        (self, ext.as_str()),
                        (Pico, "elf" | "uf2") | (Esp, "elf") | (Arduino, "ino") | (Dfu, "dfu")
                    )
                {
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
fn valid_id(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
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
    for (provider, label, hint) in [
        (
            Pico,
            "Pico / Pico 2",
            "Connect in BOOTSEL mode, then refresh.",
        ),
        (
            Esp,
            "ESP32 family",
            "Choose an ESP firmware ELF and a USB serial port.",
        ),
        (
            Arduino,
            "Arduino",
            "Choose a sketch, serial port and installed board profile.",
        ),
        (
            Platformio,
            "PlatformIO",
            "Select an environment from platformio.ini and a serial port.",
        ),
        (
            Dfu,
            "USB DFU",
            "Enter DFU mode and specify the alternate setting for your .dfu image.",
        ),
    ] {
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

fn runner(path: &Path) -> Result<Vec<String>> {
    let default = || args(&["load", "-v", "-x"]);
    if !path.is_file() {
        return Ok(default());
    }
    let config = fs::read_to_string(path)?.parse::<toml_edit::DocumentMut>()?;
    let target = config
        .get("build")
        .and_then(|b| b.get("target"))
        .and_then(|v| v.as_str());
    let Some(value) = config
        .get("target")
        .and_then(|t| {
            target
                .and_then(|key| t.get(key))
                .or_else(|| t.get(r#"cfg(all(target_arch = "arm", target_os = "none"))"#))
        })
        .and_then(|t| t.get("runner"))
    else {
        return Ok(default());
    };
    let cmd = if let Some(text) = value.as_str() {
        shlex::split(text).context("Invalid runner")?
    } else {
        value
            .as_array()
            .context("Invalid runner")?
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .context("Invalid runner")?
    };
    ensure!(
        cmd.starts_with(&args(&["picotool", "load"]))
            && cmd[2..].iter().all(|s| matches!(
                s.as_str(),
                "-u" | "-v" | "-x" | "-t" | "elf" | "--update" | "--verify" | "--execute"
            )),
        "Expected a picotool load ELF runner in .cargo/config.toml"
    );
    Ok(cmd[1..].to_vec())
}

#[derive(Deserialize)]
pub struct Upload {
    pub provider: Provider,
    board: String,
    identity: String,
    target: String,
    option: String,
    confirmed: bool,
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
                    runner(Path::new(".cargo/config.toml"))?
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
    fn upload_guards_and_arguments() {
        let mut u = Upload {
            provider: Pico,
            board: "2:3".into(),
            target: "../bad.elf".into(),
            option: String::new(),
            identity: "one".into(),
            confirmed: false,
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
    fn runner_allowlist() {
        let dir = crate::linux::fixture();
        let path = dir.path().join("config.toml");
        for (cmd, ok) in [
            ("picotool load -t elf -x", true),
            ("picotool load --bus 2", false),
            ("other load", false),
        ] {
            fs::write(
                &path,
                format!("[build]\ntarget='arm'\n[target.arm]\nrunner='{cmd}'"),
            )
            .unwrap();
            assert_eq!(runner(&path).is_ok(), ok);
        }
    }
}
