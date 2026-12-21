use super::{Child, Result, io};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};

pub fn contain_session() -> Result<()> {
    unsafe {
        let handle = CreateJobObjectW(ptr::null(), ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            ptr::addr_of!(limits).cast(),
            size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(handle, GetCurrentProcess()) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        // The helper belongs to the job too. Let Windows close its only handle at exit.
        let _ = job.into_raw_handle();
    }
    Ok(())
}

pub fn frequency() -> Result<f64> {
    Ok(10_000_000.)
}

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn threads(pid: u32) -> Result<u64> {
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error().into());
        }
        let _snapshot = OwnedHandle::from_raw_handle(handle);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(handle, &mut entry);
        while ok != 0 {
            if entry.th32ProcessID == pid {
                return Ok(entry.cntThreads.into());
            }
            ok = Process32NextW(handle, &mut entry);
        }
    }
    Err("Thread count unavailable".into())
}

pub fn sample(child: &Child) -> Result<(u64, u64, u64)> {
    let handle = child.as_raw_handle();
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    let mut mem = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) == 0
            || K32GetProcessMemoryInfo(
                handle,
                &mut mem,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    Ok((
        ticks(user) + ticks(kernel),
        mem.WorkingSetSize as u64 / 1024,
        threads(child.id())?,
    ))
}
