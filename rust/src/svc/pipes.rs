use super::{memory, relay};
use onebox::{
    transport::{Handle, Pipe, Stop, token_sid, user_sid},
    wire::{self, CLEAN, MEMORY_LISTS, Message, PING, Reply, SUBSCRIBE, VERSION},
};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::FromRawHandle},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{Com::CoCreateGuid, Pipes::*, Threading::*},
    },
    core::{Error, HSTRING, Result as WinResult},
};
const MAX: u32 = 4;

struct Rate {
    start: Instant,
    used: u8,
}
impl Rate {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            used: 0,
        }
    }
    fn acquire(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.start) >= Duration::from_secs(1) {
            self.start = now;
            self.used = 0;
        }
        if self.used >= 8 {
            return false;
        }
        self.used += 1;
        true
    }
}
fn endpoint(path: &str, sid: &str, first: bool, production: bool) -> WinResult<File> {
    // All production instances are owned by LocalSystem. FILE_CREATE_PIPE_INSTANCE
    // is deliberately absent from the interactive user's access mask.
    let sddl = HSTRING::from(format!(
        "O:SYD:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012019b;;;{sid})"
    ));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &sddl,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let mut flags = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let h = CreateNamedPipeW(
            &HSTRING::from(path),
            flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX,
            16384,
            4096,
            8000,
            production.then_some(&sa as *const _),
        );
        let err = if h.is_invalid() {
            Some(Error::from_thread())
        } else {
            None
        };
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        if let Some(err) = err {
            return Err(err);
        }
        Ok(File::from_raw_handle(h.0))
    }
}
fn authorized(pipe: &Pipe, expected: &str) -> WinResult<bool> {
    unsafe {
        ImpersonateNamedPipeClient(pipe.handle())?;
        let mut token = Handle(HANDLE::default());
        let opened = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token.0);
        // Never process a privileged request while impersonating the client.
        if RevertToSelf().is_err() {
            std::process::abort();
        }
        opened?;
        Ok(token_sid(token.0)? == expected)
    }
}
fn flags(msg: &Message) -> Option<u8> {
    msg.payload
        .get("flags")?
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
        .filter(|n| *n != 0)
}
fn command(req: &Message) -> Reply {
    use serde_json::json;
    match req.command {
        PING => req.reply(json!({"alive":true})),
        MEMORY_LISTS => memory::lists()
            .map(|v| req.reply(json!(v)))
            .unwrap_or_else(|| req.fail(10, "Memory list information unavailable.")),
        CLEAN => match flags(req) {
            Some(mask) => memory::clean(mask)
                .map(|v| req.reply(json!(v)))
                .unwrap_or_else(|| req.fail(10, "Memory clean failed.")),
            None => req.fail(6, "Invalid memory-clean flags."),
        },
        _ => req.fail(4, "Unsupported command."),
    }
}
fn handle(pipe: &mut Pipe, expected: &str, allowed: &[i32], rate: &Mutex<Rate>) -> io::Result<()> {
    pipe.deadline = Instant::now() + Duration::from_secs(15);
    let req: Message = wire::read(&mut *pipe)?;
    if !authorized(pipe, expected).map_err(io::Error::other)? {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let reply = if let Err((code, msg)) = req.validate(allowed) {
        req.fail(code, msg)
    } else if !rate
        .lock()
        .is_ok_and(|mut rate| rate.acquire(Instant::now()))
    {
        req.fail(8, "Too many requests.")
    } else if req.command == SUBSCRIBE {
        return relay::run(req, pipe);
    } else {
        command(&req)
    };
    pipe.deadline = Instant::now() + Duration::from_secs(5);
    pipe.write_all(&wire::encode(&reply)?)?;
    // One request per connection. Wait for the peer to close after reading
    // the reply, bounded by the same deadline and service stop event.
    let _ = pipe.read(&mut [0]);
    Ok(())
}
fn serve(
    file: File,
    sid: &str,
    hardware: bool,
    stop: Arc<Stop>,
    rate: Arc<Mutex<Rate>>,
) -> io::Result<()> {
    let mut pipe = Pipe::new(file, Some(stop.clone()))?;
    let allowed: &[i32] = if hardware {
        &[SUBSCRIBE]
    } else {
        &[PING, CLEAN, MEMORY_LISTS]
    };
    while !stop.is_set() {
        pipe.deadline = Instant::now() + Duration::from_secs(86400);
        if pipe.accept().is_ok() {
            let _ = handle(&mut pipe, sid, allowed, &rate);
        } else {
            stop.wait(250);
        }
        unsafe {
            let _ = DisconnectNamedPipe(pipe.handle());
        }
    }
    Ok(())
}
pub struct Runtime {
    stop: Arc<Stop>,
    workers: Vec<JoinHandle<()>>,
}
impl Runtime {
    pub fn start(sid: &str) -> WinResult<Self> {
        let stop = Arc::new(Stop::new()?);
        let mut workers = Vec::new();
        for (hardware, kind) in [(false, "Command"), (true, "Hardware")] {
            let sid = sid.to_string();
            let name = format!(
                r"\\.\pipe\OneBox.V{VERSION}.{}.{kind}",
                sid.replace('-', "_")
            );
            let cancel = stop.clone();
            workers.push(thread::spawn(move || {
                let rate = Arc::new(Mutex::new(Rate::new()));
                while !cancel.is_set() {
                    let files = (0..MAX)
                        .map(|n| endpoint(&name, &sid, n == 0, true))
                        .collect::<WinResult<Vec<_>>>();
                    if let Ok(files) = files {
                        thread::scope(|scope| {
                            for file in files {
                                let (stop, shared, owner) = (cancel.clone(), rate.clone(), &sid);
                                scope.spawn(move || {
                                    let _ = serve(file, owner, hardware, stop, shared);
                                });
                            }
                        });
                    } else {
                        cancel.wait(2000);
                    }
                }
            }));
        }
        Ok(Self { stop, workers })
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.signal();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

// A user-owned smoke endpoint with one permitted read-only command. The
// randomly named pipe cannot be used to request memory changes.
pub fn probe(hardware: bool) -> WinResult<()> {
    let sid = user_sid()?;
    let guid = unsafe { CoCreateGuid()? };
    let path = format!(r"\\.\pipe\OneBox.Probe.{guid:?}");
    let server = endpoint(&path, &sid, true, false)
        .map_err(|e| Error::new(e.code(), format!("Create probe: {e}")))?;
    let client = OpenOptions::new()
        .access_mode(0x12019b)
        .custom_flags(FILE_FLAG_OVERLAPPED.0)
        .security_qos_flags(SECURITY_IMPERSONATION.0)
        .open(&path)
        .map_err(|e| Error::new(E_FAIL, format!("Open probe: {e}")))?;
    let command = if hardware { SUBSCRIBE } else { PING };
    let request = Message {
        version: VERSION,
        request_id: format!("{guid:?}"),
        command,
        payload: if hardware {
            serde_json::json!({"includeCatalog":true,"minimumIntervalMilliseconds":500,"selectedSensors":[]})
        } else {
            serde_json::json!({})
        },
    };
    let mut client = Pipe::new(client, None)?;
    let worker = thread::spawn(move || -> io::Result<()> {
        let mut pipe = Pipe::new(server, None)?;
        pipe.accept()?;
        handle(&mut pipe, &sid, &[command], &Mutex::new(Rate::new()))
    });
    request.send(&mut client)?;
    client.deadline = Instant::now() + Duration::from_secs(30);
    let result = if hardware {
        (0..2).try_for_each(|_| {
            let snap = request.receive::<wire::Snapshot>(&mut client)?;
            if !snap.ready || !snap.catalog_included || !snap.selection_applied {
                return Err(io::Error::other("Invalid hardware snapshot"));
            }
            println!(
                "Received {} sensor entries, {} readings",
                snap.sensors.len(),
                snap.metrics.len()
            );
            Ok(())
        })
    } else {
        request
            .receive::<serde_json::Value>(&mut client)
            .and_then(|v| {
                if v["alive"] == true {
                    Ok(())
                } else {
                    Err(io::Error::other("Invalid ping response"))
                }
            })
    };
    drop(client);
    worker.join().map_err(|_| Error::from(E_FAIL))??;
    result.map_err(|e| Error::new(E_FAIL, e.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_ping() {
        probe(false).unwrap();
    }
    #[test]
    fn stop_wakes_all_idle_listeners() {
        let stop = Arc::new(Stop::new().unwrap());
        let sid = user_sid().unwrap();
        let gate = Arc::new(std::sync::Barrier::new(3));
        let workers = (0..2)
            .map(|_| {
                let path = format!(r"\\.\pipe\OneBox.Probe.{:?}", unsafe {
                    CoCreateGuid().unwrap()
                });
                let file = endpoint(&path, &sid, true, false).unwrap();
                let stop = stop.clone();
                let gate = gate.clone();
                thread::spawn(move || {
                    let mut pipe = Pipe::new(file, Some(stop)).unwrap();
                    gate.wait();
                    pipe.accept().unwrap_err()
                })
            })
            .collect::<Vec<_>>();
        gate.wait();
        thread::sleep(Duration::from_millis(25));
        stop.signal();
        for worker in workers {
            assert_eq!(worker.join().unwrap().to_string(), "IPC stopped");
        }
    }
    #[test]
    fn timed_out_read_is_drained_before_pipe_reuse() {
        let sid = user_sid().unwrap();
        let path = format!(r"\\.\pipe\OneBox.Probe.{:?}", unsafe {
            CoCreateGuid().unwrap()
        });
        let file = endpoint(&path, &sid, true, false).unwrap();
        let mut server = Pipe::new(file, Some(Arc::new(Stop::new().unwrap()))).unwrap();
        let mut client = OpenOptions::new().write(true).open(&path).unwrap();
        server.accept().unwrap();
        server.deadline = Instant::now() + Duration::from_millis(25);
        let mut byte = [0];
        assert_eq!(
            server.read(&mut byte).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        server.deadline = Instant::now() + Duration::from_secs(2);
        client.write_all(&[42]).unwrap();
        server.read_exact(&mut byte).unwrap();
        assert_eq!(byte, [42]);
    }
    #[test]
    fn reject_invalid_flags_and_limit_bursts() {
        let mut msg = Message {
            version: VERSION,
            command: CLEAN,
            payload: serde_json::json!({}),
            request_id: String::new(),
        };
        for n in [-1, 0, 256, 99999] {
            msg.payload = serde_json::json!({"flags":n});
            assert!(flags(&msg).is_none());
        }
        msg.payload = serde_json::json!({"flags":255});
        assert_eq!(flags(&msg), Some(255));
        let mut rate = Rate::new();
        let t = Instant::now();
        for _ in 0..8 {
            assert!(rate.acquire(t));
        }
        assert!(!rate.acquire(t));
        assert!(rate.acquire(t + Duration::from_secs(1)));
    }
}
