use crate::process::Handle;
use fgpl_cbor::{Limits, Value};
use std::time::{Duration, Instant};

pub const MAX_FRAME_BYTES: usize = 256 << 20;
const READ_STEP: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoError {
    Closed,
    Failed,
    TooLarge,
    Timeout,
    Malformed,
}

#[must_use]
pub fn trusted_limits() -> Limits {
    Limits {
        max_depth: 16,
        max_items: 1 << 20,
        max_container: 1 << 18,
        max_string: MAX_FRAME_BYTES,
        max_bytes: MAX_FRAME_BYTES,
    }
}

#[must_use]
pub fn strict_limits() -> Limits {
    Limits {
        max_depth: 24,
        max_items: 1 << 16,
        max_container: 1 << 14,
        max_string: 2 << 20,
        max_bytes: 128 << 20,
    }
}

pub fn write_frame(fd: Handle, message: &Value, max_bytes: usize) -> Result<(), IoError> {
    let mut body = Vec::new();
    if !fgpl_cbor::encode_with_depth(message, &mut body, 24) {
        return Err(IoError::Malformed);
    }
    if body.len() > max_bytes {
        return Err(IoError::TooLarge);
    }
    let size = u32::try_from(body.len()).map_err(|_| IoError::TooLarge)?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&size.to_be_bytes());
    frame.extend_from_slice(&body);
    if !write_all(fd, &frame) {
        return Err(IoError::Failed);
    }
    Ok(())
}

pub fn read_frame(
    fd: Handle,
    limits: Limits,
    max_bytes: usize,
    timeout_ms: i32,
) -> Result<Value, IoError> {
    let timed = timeout_ms >= 0;
    let deadline = if timed {
        Instant::now() + Duration::from_millis(timeout_ms as u64)
    } else {
        Instant::now()
    };
    let mut header = [0u8; 4];
    read_exact(fd, &mut header, deadline, timed)?;
    let size = u32::from_be_bytes(header) as usize;
    if size > max_bytes {
        return Err(IoError::TooLarge);
    }
    let mut body = Vec::new();
    while body.len() != size {
        let at = body.len();
        let step = (size - at).min(READ_STEP);
        body.resize(at + step, 0);
        match read_exact(fd, &mut body[at..at + step], deadline, timed) {
            Ok(()) => {}
            Err(IoError::Closed) => return Err(IoError::Failed),
            Err(err) => return Err(err),
        }
    }
    fgpl_cbor::decode(&body, limits).map_err(|_| IoError::Malformed)
}

#[cfg(unix)]
fn write_all(fd: Handle, data: &[u8]) -> bool {
    let raw_fd = fd as libc::c_int;
    let mut offset = 0usize;
    while offset < data.len() {
        // SAFETY: `raw_fd` is a valid open socket/pipe descriptor and slice bounds are checked.
        let written = unsafe {
            libc::write(
                raw_fd,
                data.as_ptr().add(offset).cast::<libc::c_void>(),
                data.len() - offset,
            )
        };
        if written < 0 {
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EINTR {
                continue;
            }
            return false;
        }
        if written == 0 {
            return false;
        }
        offset += written as usize;
    }
    true
}

#[cfg(unix)]
fn read_exact(fd: Handle, out: &mut [u8], deadline: Instant, timed: bool) -> Result<(), IoError> {
    let raw_fd = fd as libc::c_int;
    let mut offset = 0usize;
    while offset < out.len() {
        if timed {
            let now = Instant::now();
            if now >= deadline {
                return Err(IoError::Timeout);
            }
            let remaining = deadline
                .duration_since(now)
                .as_millis()
                .min(i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: raw_fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` is a valid stack pollfd struct for `raw_fd`.
            let ready = unsafe { libc::poll(&mut pfd, 1, remaining) };
            if ready < 0 {
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == libc::EINTR {
                    continue;
                }
                return Err(IoError::Failed);
            }
            if ready == 0 {
                return Err(IoError::Timeout);
            }
        }
        // SAFETY: `raw_fd` is open and `out[offset..]` is valid writable memory.
        let got = unsafe {
            libc::read(
                raw_fd,
                out.as_mut_ptr().add(offset).cast::<libc::c_void>(),
                out.len() - offset,
            )
        };
        if got < 0 {
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::EINTR {
                continue;
            }
            return Err(IoError::Failed);
        }
        if got == 0 {
            return Err(if offset == 0 {
                IoError::Closed
            } else {
                IoError::Failed
            });
        }
        offset += got as usize;
    }
    Ok(())
}

#[cfg(windows)]
fn write_all(fd: Handle, data: &[u8]) -> bool {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::WriteFile;

    let handle = fd as HANDLE;
    let mut offset = 0usize;
    while offset < data.len() {
        let chunk = (data.len() - offset).min(u32::MAX as usize) as u32;
        let mut written = 0u32;
        // SAFETY: `handle` is an open pipe handle and `data[offset..]` is valid.
        let ok = unsafe {
            WriteFile(
                handle,
                data.as_ptr().add(offset),
                chunk,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            return false;
        }
        offset += written as usize;
    }
    true
}

#[cfg(windows)]
fn read_exact(fd: Handle, out: &mut [u8], deadline: Instant, timed: bool) -> Result<(), IoError> {
    use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, GetLastError, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let handle = fd as HANDLE;
    let mut offset = 0usize;
    while offset < out.len() {
        if timed {
            loop {
                let mut avail = 0u32;
                // SAFETY: `handle` is a valid pipe handle and `avail` is a valid stack out-param.
                let ok = unsafe {
                    PeekNamedPipe(
                        handle,
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                        &mut avail,
                        std::ptr::null_mut(),
                    )
                };
                if ok == 0 {
                    // SAFETY: `GetLastError` is thread-local and safe to query after Win32 failure.
                    let code = unsafe { GetLastError() };
                    return Err(if code == ERROR_BROKEN_PIPE && offset == 0 {
                        IoError::Closed
                    } else {
                        IoError::Failed
                    });
                }
                if avail > 0 {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(IoError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let chunk = (out.len() - offset).min(u32::MAX as usize) as u32;
        let mut got = 0u32;
        // SAFETY: `handle` is an open pipe handle and `out[offset..]` is valid writable memory.
        let ok = unsafe {
            ReadFile(
                handle,
                out.as_mut_ptr().add(offset),
                chunk,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            // SAFETY: `GetLastError` reads thread-local Win32 error state.
            let code = unsafe { GetLastError() };
            return Err(if code == ERROR_BROKEN_PIPE && offset == 0 {
                IoError::Closed
            } else {
                IoError::Failed
            });
        }
        if got == 0 {
            return Err(if offset == 0 {
                IoError::Closed
            } else {
                IoError::Failed
            });
        }
        offset += got as usize;
    }
    Ok(())
}
