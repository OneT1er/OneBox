//! Supervise a single read-only hardware subscription in a private job.
//! Used by both the service and the non-elevated portable fallback.
use crate::{
    transport::Handle,
    wire::{Message, SUBSCRIBE, Snapshot},
};
use std::{
    io,
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::Win32::{Foundation::*, System::JobObjects::*};
struct Helper(Child);
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn job(child: &Child) -> windows::core::Result<Handle> {
    unsafe {
        let job = Handle(CreateJobObjectW(None, None)?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
        Ok(job)
    }
}

struct Worker {
    rx: mpsc::Receiver<Snapshot>,
    _job: Handle,
    _helper: Helper,
}
pub struct Collector {
    worker: Option<Worker>,
    reader: Option<std::thread::JoinHandle<()>>,
}
impl Collector {
    pub fn start(request: Message) -> io::Result<Self> {
        request
            .validate(&[SUBSCRIBE])
            .map_err(|(_, message)| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let exe = std::env::current_exe()?.with_file_name("OneBox.Hardware.exe");
        let mut helper = Helper(
            Command::new(&exe)
                .current_dir(exe.parent().unwrap())
                .arg("--stdio")
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let _job = job(&helper.0).map_err(io::Error::other)?;
        let mut output = helper
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("helper output unavailable"))?;
        request.send(
            helper
                .0
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("helper input unavailable"))?,
        )?;
        let (tx, rx) = mpsc::sync_channel(1);
        let reader = std::thread::Builder::new()
            .name("hardware IPC".into())
            .spawn(move || {
                while let Ok(sample) = request.receive::<Snapshot>(&mut output) {
                    if tx.send(sample).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            worker: Some(Worker {
                rx,
                _job,
                _helper: helper,
            }),
            reader: Some(reader),
        })
    }
    pub fn next_while(
        &self,
        deadline: Instant,
        mut active: impl FnMut() -> bool,
    ) -> io::Result<Option<Snapshot>> {
        let worker = self.worker.as_ref().unwrap();
        while active() {
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(200));
            if wait.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "等待硬件采集超时"));
            }
            match worker.rx.recv_timeout(wait) {
                Ok(sample) => return Ok(Some(sample)),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "硬件采集进程已退出",
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        Ok(None)
    }
}
impl Drop for Collector {
    fn drop(&mut self) {
        // Drop receiver before waiting, otherwise a full channel would block shutdown.
        drop(self.worker.take());
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
