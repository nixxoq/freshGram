use crate::sandbox::{Options, Report};
use std::ffi::{CStr, CString};
use std::io;

const SEATBELT_PROFILE: &str = "(version 1)
(deny default)
(allow signal (target self))
(allow process-info* (target self))
(allow sysctl-read
    (sysctl-name
        \"hw.pagesize\"
        \"hw.ncpu\"
        \"hw.activecpu\"
        \"hw.logicalcpu\"
        \"hw.physicalcpu\"
        \"hw.memsize\"))
";

unsafe extern "C" {
    fn sandbox_init(
        profile: *const libc::c_char,
        flags: u64,
        errorbuf: *mut *mut libc::c_char,
    ) -> libc::c_int;
    fn sandbox_free_error(errorbuf: *mut libc::c_char);
}

fn set_limit(resource: libc::c_int, value: u64) -> bool {
    let limit = libc::rlimit {
        rlim_cur: value,
        rlim_max: value,
    };
    // SAFETY: `limit` is valid for `setrlimit`.
    unsafe { libc::setrlimit(resource, &limit) == 0 }
}

pub(crate) fn supported() -> bool {
    true
}

pub(crate) fn restrict(options: &Options, mut report: Report) -> Result<Report, String> {
    // SAFETY: `PT_DENY_ATTACH` prevents debuggers from attaching to this process.
    unsafe {
        libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0);
    }
    if options.layers == 0 {
        return Ok(report);
    }
    let keep = options.ipc_fd as libc::c_int;
    for fd in 3..4096 {
        if fd != keep {
            // SAFETY: closing unused inherited file descriptors.
            unsafe {
                libc::close(fd);
            }
        }
    }
    if !set_limit(libc::RLIMIT_CORE, 0) || !set_limit(libc::RLIMIT_FSIZE, 0) {
        return Err(format!("setrlimit: {}", io::Error::last_os_error()));
    }
    if options.max_open_files > 0 && !set_limit(libc::RLIMIT_NOFILE, options.max_open_files as u64)
    {
        return Err(format!("RLIMIT_NOFILE: {}", io::Error::last_os_error()));
    }
    if options.cpu_seconds > 0 && !set_limit(libc::RLIMIT_CPU, options.cpu_seconds) {
        return Err(format!("RLIMIT_CPU: {}", io::Error::last_os_error()));
    }
    report.limits = true;
    Ok(report)
}

pub(crate) fn lock(options: &Options, mut report: Report) -> Result<Report, String> {
    if options.layers == 0 {
        return Ok(report);
    }
    let profile = CString::new(SEATBELT_PROFILE)
        .map_err(|_| "invalid seatbelt profile string".to_string())?;
    let mut err_buf: *mut libc::c_char = std::ptr::null_mut();
    // SAFETY: `profile` is a valid NUL-terminated C string; `err_buf` is freed via `sandbox_free_error`.
    let rc = unsafe { sandbox_init(profile.as_ptr(), 0, &mut err_buf) };
    if rc != 0 {
        let msg = if err_buf.is_null() {
            "failed".to_string()
        } else {
            // SAFETY: `err_buf` is NUL-terminated when non-null from `sandbox_init`.
            let s = unsafe { CStr::from_ptr(err_buf) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: freeing macOS sandbox error buffer allocated by `sandbox_init`.
            unsafe {
                sandbox_free_error(err_buf);
            }
            s
        };
        return Err(format!("sandbox_init: {msg}"));
    }
    // Verify the Seatbelt profile actually blocks filesystem reads.
    // SAFETY: probing `/etc/passwd` read-only to confirm denial.
    let probe = unsafe { libc::open(c"/etc/passwd".as_ptr(), libc::O_RDONLY) };
    if probe >= 0 {
        // SAFETY: closing opened probe fd.
        unsafe {
            libc::close(probe);
        }
        return Err("the sandbox does not hold".to_string());
    }
    report.filesystem = true;
    report.processes = true;
    Ok(report)
}
