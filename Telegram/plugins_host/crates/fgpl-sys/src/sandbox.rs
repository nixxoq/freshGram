use crate::process::{Handle, NO_HANDLE};

pub const LAYER_RLIMITS: u32 = 1;
pub const LAYER_LANDLOCK: u32 = 2;
pub const LAYER_SECCOMP: u32 = 4;
pub const LAYERS_ALL: u32 = LAYER_RLIMITS | LAYER_LANDLOCK | LAYER_SECCOMP;

#[derive(Clone, Debug)]
pub struct Options {
    pub ipc_fd: Handle,
    pub layers: u32,
    pub allow_stderr: bool,
    pub max_open_files: i32,
    pub address_space_bytes: u64,
    pub cpu_seconds: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ipc_fd: NO_HANDLE,
            layers: LAYERS_ALL,
            allow_stderr: true,
            max_open_files: 8,
            address_space_bytes: 0,
            cpu_seconds: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub filesystem: bool,
    pub processes: bool,
    pub limits: bool,
    pub landlock_abi: i32,
    pub rlimits: bool,
    pub landlock: bool,
    pub seccomp: bool,
}

impl Report {
    #[must_use]
    pub fn complete(&self) -> bool {
        self.filesystem && self.processes && self.limits
    }
}

#[must_use]
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::sandbox_linux::supported()
    }
    #[cfg(windows)]
    {
        crate::sandbox_win::supported()
    }
    #[cfg(target_os = "macos")]
    {
        crate::sandbox_mac::supported()
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        false
    }
}

pub fn restrict(options: &Options, report: Report) -> Result<Report, String> {
    #[cfg(target_os = "linux")]
    {
        crate::sandbox_linux::restrict(options, report)
    }
    #[cfg(windows)]
    {
        crate::sandbox_win::restrict(options, report)
    }
    #[cfg(target_os = "macos")]
    {
        crate::sandbox_mac::restrict(options, report)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (options, report);
        Err("sandbox not supported on this platform".to_string())
    }
}

pub fn lock(options: &Options, report: Report) -> Result<Report, String> {
    #[cfg(target_os = "linux")]
    {
        crate::sandbox_linux::lock(options, report)
    }
    #[cfg(windows)]
    {
        crate::sandbox_win::lock(options, report)
    }
    #[cfg(target_os = "macos")]
    {
        crate::sandbox_mac::lock(options, report)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (options, report);
        Err("sandbox not supported on this platform".to_string())
    }
}

pub fn apply(options: &Options) -> Result<Report, String> {
    let report = restrict(options, Report::default())?;
    lock(options, report)
}
