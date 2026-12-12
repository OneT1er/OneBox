//! Windows service. Normal execution is through SCM only.
mod memory;
mod pipes;
mod relay;
mod sessions;
use std::{
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{Foundation::*, System::Services::*},
    core::{PCWSTR, PWSTR, Result, w},
};

const NAME: PCWSTR = w!("OneBoxSvc");
static STOP: AtomicBool = AtomicBool::new(false);
type Cancel = Arc<AtomicBool>;
unsafe extern "system" fn handler(
    event: u32,
    _kind: u32,
    _data: *mut c_void,
    _ctx: *mut c_void,
) -> u32 {
    match event {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => STOP.store(true, Ordering::Release),
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    0
}
unsafe extern "system" fn service_main(_count: u32, _args: *mut PWSTR) {
    let Ok(handle) = (unsafe { RegisterServiceCtrlHandlerExW(NAME, Some(handler), None) }) else {
        return;
    };
    let report = |state| {
        let info = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWaitHint: if state == SERVICE_STOP_PENDING {
                10000
            } else {
                0
            },
            ..Default::default()
        };
        unsafe {
            let _ = SetServiceStatus(handle, &info);
        }
    };
    report(SERVICE_RUNNING);
    let mut manager = sessions::Manager::default();
    while !STOP.load(Ordering::Acquire) {
        manager.refresh();
        let next = Instant::now() + Duration::from_secs(5);
        while Instant::now() < next && !STOP.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(125));
        }
    }
    report(SERVICE_STOP_PENDING);
    drop(manager);
    report(SERVICE_STOPPED);
}
fn run() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--startup-probe") {
        pipes::probe(false)?;
        println!("Service startup probe ready");
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--hardware-probe") {
        return pipes::probe(true);
    }
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(NAME.0.cast_mut()),
            lpServiceProc: Some(service_main),
        },
        Default::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
