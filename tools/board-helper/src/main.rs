#[cfg(target_os = "linux")]
mod devices;
#[cfg(target_os = "linux")]
mod serial;
#[cfg(target_os = "linux")]
mod upload;

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Board Console currently requires a Linux project host.");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{
        devices,
        serial::{self, Serial},
        upload::{self, Upload},
    };
    use anyhow::{Result, ensure};
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::io::{self, BufRead, Read, Write};
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    use std::{thread, time::Duration};

    #[cfg(test)]
    pub(super) fn fixture() -> tempfile::TempDir {
        tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target")).unwrap()
    }

    pub(super) fn emit(event: Value) {
        if writeln!(io::stdout().lock(), "{event}").is_err() {
            std::process::exit(1)
        }
    }
    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "lowercase")]
    enum Action {
        Scan,
        Connect { port: String, baud: u32 },
        Disconnect,
        Send { text: String },
        Flash(Upload),
    }

    #[derive(Default)]
    struct Monitor {
        port: Option<Serial>,
    }
    impl Monitor {
        fn disconnect(&mut self) {
            self.port = None;
            emit(json!({"connected":""}));
        }
        fn connect(&mut self, path: String, baud: u32, expected: Option<&str>) -> Result<()> {
            ensure!(self.port.is_none(), "Disconnect the current port first.");
            let id = devices::ports()
                .remove(&path)
                .ok_or_else(|| anyhow::anyhow!("Select an available port first."))?;
            ensure!(
                expected.is_none_or(|value| value == id),
                "Device changed before reconnection"
            );
            self.port = Some(Serial::open(path.clone(), id, baud)?);
            emit(json!({"connected":path}));
            Ok(())
        }
        fn restore(&mut self, id: &str, baud: u32) {
            if !id.is_empty() {
                for _ in 0..40 {
                    if let Some(path) = devices::unique(devices::ports(), id)
                        && self.connect(path, baud, Some(id)).is_ok()
                    {
                        return;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
            emit(
                json!({"log":"Could not identify the original device. Select a port and reconnect.\n"}),
            );
        }
        fn handle(&mut self, msg: &[u8]) -> Result<()> {
            ensure!(msg.len() <= 8193, "Request too large");
            match serde_json::from_slice(msg)? {
                Action::Scan => emit(
                    json!({"ports":devices::ports(),"profiles":upload::profiles(),"baud":serial::RATES,"connected":self.port.as_ref().map(|s|s.path.as_str()).unwrap_or_default()}),
                ),
                Action::Connect { port, baud } => self.connect(port, baud, None)?,
                Action::Disconnect => self.disconnect(),
                Action::Send { text } => self
                    .port
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("Connect a serial port first."))?
                    .send(&text)?,
                Action::Flash(upload) => {
                    upload.validate(&devices::list(upload.provider))?;
                    let resume = self.port.as_ref().map(|s| (s.id.clone(), s.baud));
                    self.disconnect();
                    let result = upload.flash();
                    if let Some((id, baud)) = resume {
                        self.restore(&id, baud);
                    }
                    result?;
                }
            }
            Ok(())
        }
    }

    pub(super) fn run() -> Result<()> {
        ensure!(
            std::env::args().skip(1).eq(["--stdio-v1"]),
            "Start this helper from Board Console."
        );
        let (tx, rx) = sync_channel(1);
        thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            loop {
                let mut line = vec![];
                match stdin.by_ref().take(8194).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if !line.ends_with(b"\n") => break,
                    _ => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut monitor = Monitor::default();
        loop {
            let wait = if let Some(port) = &mut monitor.port {
                match port.read() {
                    Err(e) => {
                        monitor.disconnect();
                        emit(json!({"error":e.to_string()}));
                        Duration::ZERO
                    }
                    Ok(text) if text.is_empty() => Duration::from_millis(10),
                    Ok(text) => {
                        emit(json!({"serial":text}));
                        Duration::ZERO
                    }
                }
            } else {
                Duration::from_secs(60)
            };
            match rx.recv_timeout(wait) {
                Ok(line) => {
                    if let Err(e) = monitor.handle(&line) {
                        emit(json!({"error":e.to_string()}));
                    }
                    emit(json!({"done":true}));
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}
