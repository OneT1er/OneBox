//! Framed byte-mode IPC. Every pending operation is cancelled and joined
//! before releasing its stack-owned OVERLAPPED or the borrowed I/O buffer.
use crate::wire::VERSION;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{IO::*, Pipes::*, Threading::*},
    },
    core::{PWSTR, Result as WinResult},
};
pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn user_sid() -> WinResult<String> {
    unsafe {
        let mut token = Handle(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token.0)?;
        token_sid(token.0)
    }
}
pub fn token_sid(token: HANDLE) -> WinResult<String> {
    unsafe {
        let mut buf = [0usize; 64];
        let mut length = 0;
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            size_of_val(&buf) as u32,
            &mut length,
        )?;
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = text.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid)
    }
}

// Match PipeServerIdentityVerifier: validate the pipe object's owner before
// sending any bytes. LocalSystem process handles need not be accessible.
pub fn trusted(pipe: HANDLE) -> WinResult<bool> {
    unsafe {
        let mut owner = PSID::default();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let valid = !owner.0.is_null() && IsWellKnownSid(owner, WinLocalSystemSid).as_bool();
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(valid)
    }
}

pub struct Pipe {
    file: File,
    event: Handle,
    pub deadline: Instant,
    pub cancelled: Option<Arc<AtomicBool>>,
}
impl Pipe {
    pub fn open(hardware: bool) -> io::Result<Self> {
        let sid = user_sid().map_err(io::Error::other)?.replace('-', "_");
        let suffix = if hardware { "Hardware" } else { "Command" };
        let path = format!(r"\\.\pipe\OneBox.V{VERSION}.{sid}.{suffix}");
        let file = OpenOptions::new()
            .access_mode(0x0012019b) // read/write and synchronize, excluding FILE_CREATE_PIPE_INSTANCE
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .security_qos_flags(SECURITY_IMPERSONATION.0)
            .open(path)?;
        if !trusted(HANDLE(file.as_raw_handle())).map_err(io::Error::other)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "服务身份验证失败",
            ));
        }
        Self::new(file, None)
    }
    pub fn handle(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }
    pub fn new(file: File, cancelled: Option<Arc<AtomicBool>>) -> io::Result<Self> {
        let event =
            Handle(unsafe { CreateEventW(None, true, false, None) }.map_err(io::Error::other)?);
        Ok(Self {
            file,
            event,
            cancelled,
            deadline: Instant::now() + Duration::from_secs(5),
        })
    }
    fn transfer(
        &mut self,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> WinResult<()>,
    ) -> io::Result<usize> {
        let handle = HANDLE(self.file.as_raw_handle());
        let mut op = OVERLAPPED {
            hEvent: self.event.0,
            ..Default::default()
        };
        let mut bytes = 0;
        if self.deadline <= Instant::now() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        // The caller lends its buffer for this entire call. An overlapped
        // request must finish even when cancellation races with completion.
        unsafe {
            ResetEvent(self.event.0).map_err(io::Error::other)?;
            if let Err(e) = start(handle, &mut op) {
                if e.code() == ERROR_PIPE_CONNECTED.to_hresult() {
                    return Ok(0);
                }
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(io::Error::other(e));
                }
            }
            loop {
                let timeout = self
                    .deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(250) as u32;
                let cause = if self
                    .cancelled
                    .as_ref()
                    .is_some_and(|v| v.load(Ordering::Acquire))
                {
                    io::Error::other("IPC stopped")
                } else if timeout == 0 {
                    io::ErrorKind::TimedOut.into()
                } else {
                    match GetOverlappedResultEx(handle, &op, &mut bytes, timeout, false) {
                        Ok(()) => return Ok(bytes as usize),
                        Err(e) if e.code() == WIN32_ERROR(WAIT_TIMEOUT.0).to_hresult() => continue,
                        Err(e) => io::Error::other(e),
                    }
                };
                let _ = CancelIoEx(handle, Some(&op));
                let _ = GetOverlappedResult(handle, &op, &mut bytes, true);
                return Err(cause);
            }
        }
    }
    pub fn accept(&mut self) -> io::Result<()> {
        self.transfer(|h, op| unsafe { ConnectNamedPipe(h, Some(op)) })
            .map(|_| ())
    }
}
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(|h, op| unsafe { ReadFile(h, Some(buf), None, Some(op)) })
    }
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.transfer(|h, op| unsafe { WriteFile(h, Some(buf), None, Some(op)) })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
