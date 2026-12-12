use onebox::{
    transport::{Handle, Pipe},
    wire::{self, Message, Snapshot},
};
use std::{
    io::{self, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::*,
    System::{JobObjects::*, Pipes::PeekNamedPipe},
};

pub fn connected(pipe: &Pipe) -> bool {
    if pipe
        .cancelled
        .as_ref()
        .is_some_and(|stop| stop.load(Ordering::Acquire))
    {
        return false;
    }
    unsafe { PeekNamedPipe(pipe.handle(), None, 0, None, None, None).is_ok() }
}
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
pub fn run(request: Message, pipe: &mut Pipe) -> io::Result<()> {
    let exe = std::env::current_exe()?.with_file_name("OneBox.Hardware.exe");
    if !exe.is_file() {
        return pipe.write_all(&wire::encode(
            &request.fail(11, "Hardware helper unavailable."),
        )?);
    }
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
                let Ok(frame) = wire::encode(&request.reply(sample)) else {
                    break;
                };
                if tx.send(frame).is_err() {
                    break;
                }
            }
        })?;
    let mut last = Instant::now();
    while connected(pipe) && last.elapsed() < Duration::from_secs(75) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(frame) => {
                pipe.deadline = Instant::now() + Duration::from_secs(5);
                if pipe.write_all(&frame).is_err() {
                    break;
                }
                last = Instant::now();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    drop(rx);
    drop(helper);
    let _ = reader.join();
    Ok(())
}
