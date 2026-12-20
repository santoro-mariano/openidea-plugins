use anyhow::{Result, ensure};
use nix::{
    libc,
    sys::termios::{self as tty, BaudRate::*, ControlFlags, SetArg::TCSANOW},
};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
};

pub const RATES: [u32; 8] = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];
pub struct Serial {
    pub path: String,
    pub id: String,
    pub baud: u32,
    file: File,
    saved: tty::Termios,
    tail: Vec<u8>,
}
impl Serial {
    pub fn open(path: String, id: String, baud: u32) -> Result<Self> {
        let rates = [
            B9600, B19200, B38400, B57600, B115200, B230400, B460800, B921600,
        ];
        let speed = RATES
            .iter()
            .position(|v| *v == baud)
            .ok_or_else(|| anyhow::anyhow!("Unsupported baud rate"))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW)
            .open(&path)?;
        file.try_lock()?;
        let saved = tty::tcgetattr(&file)?;
        let mut settings = saved.clone();
        tty::cfmakeraw(&mut settings);
        settings
            .control_flags
            .insert(ControlFlags::CLOCAL | ControlFlags::CREAD);
        settings.control_flags.remove(ControlFlags::CRTSCTS);
        tty::cfsetspeed(&mut settings, rates[speed])?;
        tty::tcsetattr(&file, TCSANOW, &settings)?;
        Ok(Self {
            path,
            id,
            baud,
            file,
            saved,
            tail: vec![],
        })
    }
    pub fn read(&mut self) -> Result<String> {
        let mut buf = [0; 4096];
        let n = match self.file.read(&mut buf) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(String::new()),
            result => result?,
        };
        ensure!(n != 0, "USB serial device disconnected");
        self.tail.extend_from_slice(&buf[..n]);
        let mut rest = self.tail.as_slice();
        let mut text = String::new();
        while let Err(error) = std::str::from_utf8(rest) {
            let (valid, remaining) = rest.split_at(error.valid_up_to());
            text.push_str(std::str::from_utf8(valid)?);
            let Some(len) = error.error_len() else {
                self.tail = remaining.to_vec();
                return Ok(text);
            };
            text.push('�');
            rest = &remaining[len..];
        }
        text.push_str(std::str::from_utf8(rest)?);
        self.tail.clear();
        Ok(text)
    }
    pub fn send(&mut self, text: &str) -> Result<()> {
        ensure!(
            text.len() <= 1023 && !text.contains(['\r', '\n']),
            "Send a single line up to 1023 bytes"
        );
        self.file.write_all(format!("{text}\n").as_bytes())?;
        Ok(())
    }
}
impl Drop for Serial {
    fn drop(&mut self) {
        let _ = tty::tcsetattr(&self.file, TCSANOW, &self.saved);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_serial_stream() {
        let pair = nix::pty::openpty(None, None).unwrap();
        let path = nix::unistd::ttyname(&pair.slave)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let mut master = File::from(pair.master);
        let before = tty::tcgetattr(&pair.slave).unwrap();
        assert!(Serial::open(path.clone(), String::new(), 42).is_err());
        let mut port = Serial::open(path.clone(), String::new(), 115200).unwrap();
        assert!(Serial::open(path, String::new(), 115200).is_err());
        master.write_all(b"Hi\xc3").unwrap();
        assert_eq!(port.read().unwrap(), "Hi");
        master.write_all(b"\xa9\xff").unwrap();
        assert_eq!(port.read().unwrap(), "é�");
        assert!(port.send("a\nb").is_err());
        port.send("ping").unwrap();
        let mut line = [0; 5];
        master.read_exact(&mut line).unwrap();
        assert_eq!(&line, b"ping\n");
        drop(port);
        assert_eq!(tty::tcgetattr(&pair.slave).unwrap(), before);
    }
}
