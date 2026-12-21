use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn emit(value: Value) -> Result<()> {
    writeln!(io::stdout().lock(), "{value}")?;
    Ok(())
}

struct Job(Child);
impl Job {
    fn start(cmd: &mut Command) -> Result<Self> {
        let parent = std::process::id();
        cmd.stdin(Stdio::null()).process_group(0);
        // Kill the direct child if the IDE drops the helper between polls.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
                Ok(())
            });
        }
        Ok(Self(cmd.spawn()?))
    }
    fn wait(&mut self, stop: &Receiver<()>, interval: Duration) -> Result<Option<ExitStatus>> {
        if let Some(status) = self.0.try_wait()? {
            return Ok(Some(status));
        }
        match stop.recv_timeout(interval) {
            Err(RecvTimeoutError::Timeout) => Ok(self.0.try_wait()?),
            _ => Err("Stopped".into()),
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            // Only signal our own unreaped child's process group.
            unsafe {
                libc::killpg(self.0.id() as i32, libc::SIGKILL);
            }
            let _ = self.0.wait();
        }
    }
}

fn capture(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut out = vec![];
        let mut buf = [0; 8192];
        loop {
            let n = pipe.read(&mut buf)?;
            if n == 0 {
                return Ok(out);
            }
            if out.len() + n > 16 * 1024 * 1024 {
                return Err(io::Error::other("Cargo output exceeded 16 MiB"));
            }
            out.extend_from_slice(&buf[..n]);
        }
    })
}

fn cargo(args: &[&str], stop: &Receiver<()>) -> Result<Vec<u8>> {
    let mut job = Job::start(
        Command::new("cargo")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let out = capture(job.0.stdout.take().unwrap());
    let err = capture(job.0.stderr.take().unwrap());
    let started = Instant::now();
    loop {
        if let Some(status) = job.wait(stop, Duration::from_millis(50))? {
            let stderr = err.join().map_err(|_| "Cargo stderr unavailable")??;
            if !status.success() {
                return Err(format!(
                    "Cargo failed ({status}). {}",
                    String::from_utf8_lossy(&stderr)
                        .chars()
                        .take(4000)
                        .collect::<String>()
                )
                .into());
            }
            return Ok(out.join().map_err(|_| "Cargo output unavailable")??);
        }
        if started.elapsed() > Duration::from_secs(600) {
            return Err("Cargo timed out".into());
        }
    }
}

fn targets(stop: &Receiver<()>) -> Result<Vec<(String, String)>> {
    let meta: Value = serde_json::from_slice(&cargo(
        &[
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ],
        stop,
    )?)?;
    let mut bins = vec![];
    for pkg in meta["packages"]
        .as_array()
        .ok_or("Missing Cargo packages")?
    {
        for target in pkg["targets"].as_array().ok_or("Missing targets")? {
            if target["kind"] == json!(["bin"]) {
                let name = pkg["name"].as_str().ok_or("Missing package name")?;
                let bin = target["name"].as_str().ok_or("Missing binary name")?;
                bins.push((
                    format!("{name}:{bin}"),
                    pkg["id"].as_str().ok_or("Missing package ID")?.to_owned(),
                ));
            }
        }
    }
    bins.sort();
    Ok(bins)
}

fn build(target: &str, id: &str, stop: &Receiver<()>) -> Result<PathBuf> {
    let (pkg, bin) = target.split_once(':').ok_or("Invalid target")?;
    let data = cargo(
        &[
            "build",
            "--release",
            "--message-format=json-render-diagnostics",
            "--package",
            pkg,
            "--bin",
            bin,
            "--target",
            "x86_64-unknown-linux-gnu",
        ],
        stop,
    )?;
    for line in data.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let item: Value = serde_json::from_slice(line)?;
        if item["reason"] == "compiler-artifact"
            && item["package_id"] == id
            && item["target"]["name"] == bin
            && item["target"]["kind"] == json!(["bin"])
            && let Some(path) = item["executable"].as_str()
        {
            let path = PathBuf::from(path);
            if path.is_absolute() && path.is_file() {
                return Ok(path);
            }
        }
    }
    Err("Cargo did not produce the selected binary".into())
}

fn sample(pid: u32) -> Result<(u64, u64, u64)> {
    let stat = fs::read(format!("/proc/{pid}/stat"))?;
    let end = stat
        .iter()
        .rposition(|&b| b == b')')
        .ok_or("Invalid process stat")?;
    let fields = &stat[end + 1..];
    let fields = std::str::from_utf8(fields)?
        .split_whitespace()
        .collect::<Vec<_>>();
    let read = |index: usize| -> Result<u64> {
        Ok(fields
            .get(index)
            .ok_or("Incomplete process stat")?
            .parse()?)
    };
    let ticks = read(11)? + read(12)?;
    let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
    let rss = status
        .lines()
        .find_map(|l| {
            l.strip_prefix("VmRSS:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .ok_or("RSS unavailable")?;
    Ok((ticks, rss, read(17)?))
}

fn profile(path: PathBuf, stop: &Receiver<()>) -> Result<()> {
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 {
        return Err("Clock frequency unavailable".into());
    }
    let mut job = Job::start(
        Command::new(path)
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )?;
    let pid = job.0.id();
    let start = Instant::now();
    emit(json!({"pid":pid}))?;
    let mut prev = None;
    loop {
        let now = start.elapsed();
        match sample(pid) {
            Ok((ticks, rss, threads)) => {
                let cpu = prev.map(|(then, old): (Duration, u64)| {
                    100. * ticks.saturating_sub(old) as f64 / hz as f64 / (now - then).as_secs_f64()
                });
                emit(
                    json!({"sample":{"ms":now.as_millis(),"rss":rss,"cpu":cpu,"threads":threads}}),
                )?;
                prev = Some((now, ticks));
            }
            Err(e) => {
                if job.0.try_wait()?.is_none() {
                    return Err(e);
                }
            }
        }
        if let Some(status) = job.wait(stop, Duration::from_millis(250))? {
            return emit(json!({"exit":status.code().unwrap_or(-1)}));
        }
    }
}

fn run() -> Result<()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = io::stdin().read(&mut [0]);
        let _ = tx.send(());
    });
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [op] if op == "--list" => {
            emit(json!({"targets":targets(&rx)?.into_iter().map(|t|t.0).collect::<Vec<_>>()}))
        }
        [op, target] if op == "--profile" => {
            let (_, id) = targets(&rx)?
                .into_iter()
                .find(|t| t.0 == *target)
                .ok_or("Unknown binary. Refresh the target list.")?;
            profile(build(target, &id, &rx)?, &rx)
        }
        _ => Err("Start from Rust Profiler".into()),
    }
}
fn main() {
    if let Err(e) = run() {
        let _ = emit(if e.to_string() == "Stopped" {
            json!({"stopped":true})
        } else {
            json!({"error":e.to_string()})
        });
    }
}
