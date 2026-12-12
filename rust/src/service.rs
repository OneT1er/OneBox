use crate::{prefs, wire::*};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{Com::CoCreateGuid, IO::*, Threading::*},
    },
    core::{PWSTR, Result as WinResult},
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn user_sid() -> WinResult<String> {
    unsafe {
        let mut token = Handle(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token.0)?;
        let mut buf = [0usize; 64];
        let mut length = 0;
        GetTokenInformation(
            token.0,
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
fn trusted(pipe: HANDLE) -> WinResult<bool> {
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

struct Pipe {
    file: File,
    event: Handle,
    deadline: Instant,
}
impl Pipe {
    fn open(hardware: bool) -> io::Result<Self> {
        let sid = user_sid().map_err(io::Error::other)?.replace('-', "_");
        let suffix = if hardware { "Hardware" } else { "Command" };
        let path = format!(r"\\.\pipe\OneBox.V{VERSION}.{sid}.{suffix}");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .security_qos_flags(SECURITY_IMPERSONATION.0)
            .open(path)?;
        if !trusted(HANDLE(file.as_raw_handle())).map_err(io::Error::other)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "服务身份验证失败",
            ));
        }
        let event =
            Handle(unsafe { CreateEventW(None, true, false, None) }.map_err(io::Error::other)?);
        Ok(Self {
            file,
            event,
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
        let timeout = self
            .deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        if timeout == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        // The caller lends its buffer for this entire call. An overlapped
        // request must finish even when cancellation races with completion.
        unsafe {
            ResetEvent(self.event.0).map_err(io::Error::other)?;
            if let Err(e) = start(handle, &mut op)
                && e.code() != ERROR_IO_PENDING.to_hresult()
            {
                return Err(io::Error::other(e));
            }
            if let Err(e) = GetOverlappedResultEx(handle, &op, &mut bytes, timeout, false) {
                let _ = CancelIoEx(handle, Some(&op));
                let _ = GetOverlappedResult(handle, &op, &mut bytes, true);
                return Err(io::Error::other(e));
            }
        }
        Ok(bytes as usize)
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

fn connect(command: i32, payload: Value) -> io::Result<(Pipe, Request<Value>)> {
    let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
    let request = Request {
        version: VERSION,
        request_id: format!("{id:?}").to_lowercase(),
        command,
        payload,
    };
    let mut pipe = Pipe::open(command == SUBSCRIBE)?;
    request.send(&mut pipe)?;
    pipe.deadline = Instant::now() + Duration::from_secs(15);
    Ok((pipe, request))
}

pub fn clean(flags: u8) -> io::Result<u64> {
    if flags == 0 {
        return Err(io::Error::other("未选择清理项目"));
    }
    let (pipe, req) = connect(CLEAN, json!({"flags":flags}))?;
    Ok(req.receive::<CleanResult>(pipe)?.freed_bytes)
}

pub fn cache() -> io::Result<u64> {
    let (pipe, req) = connect(MEMORY_LISTS, json!({}))?;
    let m = req.receive::<MemoryLists>(pipe)?;
    Ok(m.standby_bytes.saturating_add(m.modified_bytes))
}

fn subscription(metrics: &str, interval: u32) -> Value {
    let mut selected = Vec::new();
    for key in metrics.split(';') {
        let fields: Vec<_> = key.trim().split('|').collect();
        if fields.len() < 3 || fields[1].is_empty() || fields[2].is_empty() {
            continue;
        }
        let sensor = json!({"hardwareName":fields[1],"sensorName":fields[2],
            "sensorType":if fields[0].is_empty() {"Temperature"} else {fields[0]}});
        if !selected.contains(&sensor) {
            selected.push(sensor);
        }
    }
    json!({"selectedSensors":selected,"includeCatalog":false,
        "minimumIntervalMilliseconds":interval.clamp(500,60000)})
}

fn listen(sender: &SyncSender<Option<Snapshot>>, backoff: &mut u64) -> io::Result<()> {
    let payload = subscription(
        &prefs::get("Monitor.Metrics").unwrap_or_default(),
        prefs::number("Temp.IntervalMs").unwrap_or(1000),
    );
    let (mut pipe, req) = connect(SUBSCRIBE, payload)?;
    loop {
        pipe.deadline = Instant::now() + Duration::from_secs(75);
        let sample = req.receive::<Snapshot>(&mut pipe)?;
        if !sample.selection_applied || (sample.ready && sample.catalog_included) {
            return Err(io::Error::other("采集进程不支持已选传感器订阅"));
        }
        *backoff = 500;
        if sender.send(Some(sample)).is_err() {
            return Ok(());
        }
    }
}

// Only one subscription per GUI. On GUI exit the OS closes the pipe, and
// the relay terminates its private collector. No sensor access on UI thread.
pub fn monitor() -> Receiver<Option<Snapshot>> {
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut backoff = 500;
        while listen(&tx, &mut backoff).is_err() {
            if tx.send(None).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(backoff));
            backoff = (backoff * 2).min(30_000);
        }
    });
    rx
}
pub fn catalog() -> io::Result<Snapshot> {
    let (mut pipe, req) = connect(
        SUBSCRIBE,
        json!({"selectedSensors":[],"includeCatalog":true,"minimumIntervalMilliseconds":1000}),
    )?;
    let end = Instant::now() + Duration::from_secs(25);
    while Instant::now() < end {
        pipe.deadline = end;
        let sample = req.receive::<Snapshot>(&mut pipe)?;
        if sample.ready && sample.catalog_included {
            return Ok(sample);
        }
    }
    Err(io::Error::other("传感器目录暂不可用"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selectors_keep_hardware_identity_but_not_display_overrides() {
        let value = subscription(
            "|CPU|核心|别名|ico;Temperature|CPU|核心;wrong;Fan|板|风扇",
            100,
        );
        assert_eq!(value["selectedSensors"].as_array().unwrap().len(), 2);
        assert_eq!(
            value["selectedSensors"][0],
            json!({"hardwareName":"CPU","sensorName":"核心","sensorType":"Temperature"})
        );
        assert_eq!(value["minimumIntervalMilliseconds"], 500);
        assert_eq!(subscription("", 70000)["selectedSensors"], json!([]));
    }
    #[test]
    #[ignore = "requires an installed OneBoxSvc in the current user session"]
    fn running_service_round_trip() {
        let lists = cache().unwrap();
        assert!(lists > 0);
        let (mut pipe, req) = connect(SUBSCRIBE, subscription("", 500)).unwrap();
        pipe.deadline = Instant::now() + Duration::from_secs(75);
        for _ in 0..2 {
            let snapshot = req.receive::<Snapshot>(&mut pipe).unwrap();
            assert!(snapshot.ready);
            println!(
                "Received snapshot, CPU present {} GPU present {}",
                snapshot.cpu_temperature.is_some(),
                snapshot.gpu_temperature.is_some()
            );
        }
    }
    #[test]
    #[ignore = "requires an installed OneBoxSvc in the current user session"]
    fn running_service_catalog() {
        let snapshot = catalog().unwrap();
        assert!(!snapshot.sensors.is_empty());
        assert!(
            snapshot
                .sensors
                .iter()
                .any(|s| s.sensor_type == "Temperature")
        );
        println!("Catalog returned {} sensors", snapshot.sensors.len());
    }
    #[test]
    fn current_user_is_not_the_system_service() {
        assert!(user_sid().unwrap().starts_with("S-1-"));
        let f = File::open("Cargo.toml").unwrap();
        assert!(!trusted(HANDLE(f.as_raw_handle())).unwrap_or(false));
    }
}
