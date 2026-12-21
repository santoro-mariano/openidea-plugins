use super::{Child, Command, Result, io};
use std::{fs, os::unix::process::CommandExt};

pub fn on_parent_exit(cmd: &mut Command) {
    let parent = std::process::id();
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
}

pub fn frequency() -> Result<f64> {
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 {
        return Err("Clock frequency unavailable".into());
    }
    Ok(hz as f64)
}

pub fn sample(child: &Child) -> Result<(u64, u64, u64)> {
    let pid = child.id();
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
