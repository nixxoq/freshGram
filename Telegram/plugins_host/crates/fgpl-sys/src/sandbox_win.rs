use crate::sandbox::{Options, Report};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
};
use windows_sys::Win32::System::JobObjects::{
    IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    QueryInformationJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

fn in_app_container() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: querying current process token with `TOKEN_QUERY`.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let mut flag = 0u32;
    let mut size = 0u32;
    // SAFETY: `token` is valid and `flag` has size `size_of::<u32>()`.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenIsAppContainer,
            (&raw mut flag).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut size,
        )
    };
    // SAFETY: closing handle opened above.
    unsafe {
        CloseHandle(token);
    }
    ok != 0 && flag != 0
}

fn job_enforces(options: &Options) -> (bool, bool) {
    let mut in_job = 0i32;
    // SAFETY: querying whether current process is assigned to any job object.
    if unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut in_job) } == 0
        || in_job == 0
    {
        return (false, false);
    }
    // SAFETY: zero-initializing POD Win32 struct.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: querying extended limit info for the current process's job.
    let ok = unsafe {
        QueryInformationJobObject(
            std::ptr::null_mut(),
            JobObjectExtendedLimitInformation,
            (&raw mut info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return (false, false);
    }
    let flags = info.BasicLimitInformation.LimitFlags;
    let need = |flag: u32| (flags & flag) == flag;
    let limits = need(JOB_OBJECT_LIMIT_ACTIVE_PROCESS)
        && need(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
        && (options.address_space_bytes == 0 || need(JOB_OBJECT_LIMIT_PROCESS_MEMORY))
        && (options.cpu_seconds == 0 || need(JOB_OBJECT_LIMIT_PROCESS_TIME));
    (info.BasicLimitInformation.ActiveProcessLimit == 1, limits)
}

pub(crate) fn supported() -> bool {
    let wide: Vec<u16> = "userenv.dll\0".encode_utf16().collect();
    // SAFETY: loading system DLL from System32 only to probe AppContainer entrypoints.
    let lib = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if lib.is_null() {
        return false;
    }
    // SAFETY: `lib` is a valid module handle and names are NUL-terminated ASCII.
    let has_create = unsafe { GetProcAddress(lib, c"CreateAppContainerProfile".as_ptr().cast()) };
    // SAFETY: `lib` is a valid module handle and names are NUL-terminated ASCII.
    let has_derive = unsafe {
        GetProcAddress(
            lib,
            c"DeriveAppContainerSidFromAppContainerName".as_ptr().cast(),
        )
    };
    has_create.is_some() && has_derive.is_some()
}

pub(crate) fn restrict(options: &Options, mut report: Report) -> Result<Report, String> {
    // SAFETY: restricting DLL search order and suppressing error dialog boxes on self.
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
    if options.layers == 0 {
        return Ok(report);
    }
    if !in_app_container() {
        return Err("the host does not run in an AppContainer".to_string());
    }
    report.filesystem = true;
    let (in_job, limits) = job_enforces(options);
    if !in_job {
        return Err("the host does not run in its job".to_string());
    }
    report.processes = true;
    report.limits = limits;
    Ok(report)
}

pub(crate) fn lock(_options: &Options, report: Report) -> Result<Report, String> {
    Ok(report)
}
