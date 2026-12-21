use super::{Child, Result, io};
use std::ptr;

pub fn frequency() -> Result<f64> {
    let mut hz = 0u64;
    let mut size = size_of_val(&hz);
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.tbfrequency".as_ptr(),
            ptr::addr_of_mut!(hz).cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || hz == 0 {
        return Err("Mach clock frequency unavailable".into());
    }
    Ok(hz as f64)
}

pub fn sample(child: &Child) -> Result<(u64, u64, u64)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = size_of::<libc::proc_taskinfo>() as i32;
    let count = unsafe {
        libc::proc_pidinfo(
            child.id() as i32,
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if count != size {
        return Err(io::Error::last_os_error().into());
    }
    let info = unsafe { info.assume_init() };
    Ok((
        info.pti_total_user + info.pti_total_system,
        info.pti_resident_size / 1024,
        info.pti_threadnum.try_into()?,
    ))
}
