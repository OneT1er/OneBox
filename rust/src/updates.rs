//! Interactive Velopack update. The service is stopped only after verification
//! and only when SCM points at the service in this installation.
use crate::prefs;
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackApp, sources::HttpSource};
use windows::{
    Win32::{
        Foundation::*,
        System::{Services::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result, w},
};

// GitHub serves both releases.win.json and the full package via Latest.
// Use HttpSource explicitly so Velopack doesn't query the rate-limited releases API.
fn stable_source() -> HttpSource {
    HttpSource::new("https://github.com/OneT1er/OneBox/releases/latest/download")
}

const INSTALLED: &str = "Update.ServiceWasInstalled";
const PENDING: &str = "Update.PendingServiceRepair";
const LAST_ERROR: &str = "Update.LastServiceError";

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}
fn service(access: u32) -> Result<Sc> {
    unsafe {
        let manager = Sc(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        Ok(Sc(OpenServiceW(
            manager.0,
            w!("OneBoxSvc"),
            access | SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
        )?))
    }
}
fn registration(sc: &Sc) -> Result<(bool, SERVICE_START_TYPE)> {
    let mut buf = [0usize; 1024];
    let config = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let mut need = 0;
    unsafe {
        QueryServiceConfigW(sc.0, Some(config), size_of_val(&buf) as u32, &mut need)?;
        let path = (*config)
            .lpBinaryPathName
            .to_string()
            .map_err(|_| Error::from(E_FAIL))?;
        let expected = std::env::current_exe()?.with_file_name("OneBox.Service.exe");
        Ok((
            matches_path(&path, &expected.to_string_lossy()),
            (*config).dwStartType,
        ))
    }
}
fn owned(sc: &Sc) -> Result<bool> {
    Ok(registration(sc)?.0)
}
fn matches_path(value: &str, expected: &str) -> bool {
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(value);
    value
        .replace('/', "\\")
        .eq_ignore_ascii_case(&expected.replace('/', "\\"))
}
fn state(sc: &Sc) -> Result<SERVICE_STATUS_CURRENT_STATE> {
    let mut status = SERVICE_STATUS::default();
    unsafe {
        QueryServiceStatus(sc.0, &mut status)?;
    }
    Ok(status.dwCurrentState)
}
fn change_service(start: bool) -> Result<()> {
    let sc = service(if start { SERVICE_START } else { SERVICE_STOP })?;
    if !owned(&sc)? {
        return Err(Error::new(E_ACCESSDENIED, "服务属于另一份安装"));
    }
    let desired = if start {
        SERVICE_RUNNING
    } else {
        SERVICE_STOPPED
    };
    let current = state(&sc)?;
    if current == desired {
        return Ok(());
    }
    unsafe {
        if start {
            if current != SERVICE_START_PENDING
                && let Err(e) = StartServiceW(sc.0, None)
                && e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult()
            {
                return Err(e);
            }
        } else if current != SERVICE_STOP_PENDING {
            ControlService(sc.0, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default())?;
        }
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    while state(&sc)? != desired {
        if Instant::now() > deadline {
            return Err(Error::new(E_FAIL, "等待服务状态变更超时"));
        }
        thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}
fn installed() -> Option<UpdateManager> {
    UpdateManager::new(stable_source(), None, None)
        .ok()
        .filter(|m| !m.get_is_portable() && m.get_app_id().eq_ignore_ascii_case("OneBox"))
}
pub fn helper(start: bool) -> i32 {
    if installed().is_some() && change_service(start).is_ok() {
        0
    } else {
        1
    }
}
fn transition(start: bool) -> Result<()> {
    if let Err(err) = change_service(start) {
        if err.code() != E_ACCESSDENIED {
            return Err(err);
        }
        let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
        let mut op = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: windows::core::PCWSTR(exe.as_ptr()),
            lpParameters: if start {
                w!("--resume-after-update")
            } else {
                w!("--prepare-update")
            },
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut op)?;
            let process = onebox::transport::Handle(op.hProcess);
            let mut code = 1;
            if WaitForSingleObject(process.0, 18000) != WAIT_OBJECT_0 {
                return Err(Error::new(E_FAIL, "服务操作超时"));
            }
            GetExitCodeProcess(process.0, &mut code)?;
            if code != 0 {
                return Err(Error::new(E_FAIL, "未能完成服务操作"));
            }
        }
    }
    Ok(())
}
fn pending() -> bool {
    prefs::enabled(INSTALLED, false) && prefs::enabled(PENDING, false)
}
fn recover() -> Result<()> {
    if pending() {
        ensure_registered_service(true)?;
        prefs::set(LAST_ERROR, "")?;
    }
    Ok(())
}
fn prepare() -> Result<()> {
    let stop = if prefs::installed() {
        let sc = service(0)?;
        owned(&sc)? && state(&sc)? != SERVICE_STOPPED
    } else {
        false
    };
    prefs::set(INSTALLED, stop as u8)?;
    prefs::set(PENDING, stop as u8)?;
    if stop {
        transition(false)?;
    }
    Ok(())
}
pub fn startup() {
    VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_before_update_fast_callback(|_| {
            if pending()
                && !service(0).is_ok_and(|s| {
                    owned(&s).unwrap_or(false) && state(&s).is_ok_and(|v| v == SERVICE_STOPPED)
                })
            {
                std::process::exit(1);
            }
        })
        .on_after_update_fast_callback(|_| {
            if pending()
                && !std::env::current_exe()
                    .is_ok_and(|p| p.with_file_name("OneBox.Service.exe").is_file())
            {
                std::process::exit(1);
            }
        })
        .run();
}
fn should_start(ours: bool, mode: SERVICE_START_TYPE, state: SERVICE_STATUS_CURRENT_STATE) -> bool {
    ours && mode != SERVICE_DISABLED && matches!(state, SERVICE_STOPPED | SERVICE_STOP_PENDING)
}

// Only an explicit launch or update recovery may start a stopped service.
// Sensor retries never request elevation. A portable copy must leave SCM alone.
pub fn ensure_service() -> Result<bool> {
    if installed().is_none() {
        return Ok(false);
    }
    let repair = pending();
    if !repair && !prefs::installed() {
        return Ok(false);
    }
    let result = ensure_registered_service(repair);
    if let Err(e) = &result {
        let _ = prefs::set(LAST_ERROR, e.to_string());
    } else if matches!(result, Ok(true)) {
        let _ = prefs::set(LAST_ERROR, "");
    }
    result
}

fn ensure_registered_service(repair: bool) -> Result<bool> {
    let sc = service(0)?;
    let (ours, mode) = registration(&sc)?;
    if repair && !ours {
        return Err(Error::new(E_FAIL, "服务路径已改变，请检查 OneBoxSvc"));
    }
    let mut current = state(&sc)?;
    if should_start(ours, mode, current) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while current == SERVICE_STOP_PENDING {
            if Instant::now() >= deadline {
                return Err(Error::new(E_FAIL, "等待 OneBoxSvc 停止超时"));
            }
            thread::sleep(Duration::from_millis(200));
            current = state(&sc)?;
        }
        if current == SERVICE_STOPPED {
            transition(true)?;
        }
    } else if !repair {
        return Ok(false);
    }
    if repair {
        let deadline = Instant::now() + Duration::from_secs(12);
        while state(&sc)? == SERVICE_START_PENDING && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(200));
        }
        if state(&sc)? != SERVICE_RUNNING {
            return Err(Error::new(E_FAIL, "OneBoxSvc 未恢复运行"));
        }
        prefs::set(PENDING, 0)?;
    }
    Ok(true)
}

struct Candidate {
    manager: UpdateManager,
    info: Box<UpdateInfo>,
}
enum Event {
    Found(Candidate),
    Progress(i16),
    Done(String),
    Failed(String),
    Restart,
}
fn check() -> Event {
    let Some(manager) = installed() else {
        return Event::Done(
            "预览版、开发版和便携版不检查正式版更新，可从项目主页查看发布记录。".into(),
        );
    };
    match manager.check_for_updates() {
        Ok(UpdateCheck::UpdateAvailable(info)) => {
            if !valid_asset(
                &info.TargetFullRelease.FileName,
                &info.TargetFullRelease.PackageId,
            ) {
                return Event::Failed("更新包信息无效".into());
            }
            Event::Found(Candidate { manager, info })
        }
        Ok(UpdateCheck::NoUpdateAvailable) => Event::Done("当前已是最新版本".into()),
        Ok(UpdateCheck::RemoteIsEmpty) => Event::Failed("正式版更新清单为空，请稍后重试。".into()),
        Err(e) => Event::Failed(format!(
            "读取正式版更新清单失败，可从「关于」打开 GitHub 主页下载安装版。\n{e}"
        )),
    }
}
fn valid_asset(file: &str, id: &str) -> bool {
    id.eq_ignore_ascii_case("OneBox")
        && file.ends_with("-full.nupkg")
        && !file.contains(['\\', '/', ':', '\0'])
        && !file.starts_with('.')
}
fn apply(c: Candidate, tx: Sender<Event>) -> Event {
    let (progress, rx) = mpsc::channel();
    let notify = tx.clone();
    thread::spawn(move || {
        for n in rx {
            if notify.send(Event::Progress(n)).is_err() {
                break;
            }
        }
    });
    if let Err(e) = c.manager.download_updates(&c.info, Some(progress)) {
        return Event::Failed(format!("下载或验证更新失败\n{e}"));
    }
    // Return control to the main loop to flush history, stop audio and drop
    // the tray icon normally instead of exiting from the download thread.
    let result = prepare().map_err(|e| e.to_string()).and_then(|_| {
        c.manager
            .wait_exit_then_apply_updates(
                &c.info.TargetFullRelease,
                false,
                true,
                Vec::<String>::new(),
            )
            .map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => Event::Restart,
        Err(e) => {
            if let Err(repair) = recover() {
                let _ = prefs::set(LAST_ERROR, repair.to_string());
                return Event::Failed(format!("更新失败\n{e}\n恢复服务失败\n{repair}"));
            }
            Event::Failed(format!("更新失败\n{e}"))
        }
    }
}

#[derive(Default)]
pub struct Updates {
    events: Option<Receiver<Event>>,
    manual: bool,
    pub applying: bool,
}
impl Updates {
    pub fn start(&mut self, manual: bool) {
        self.manual |= manual;
        if self.events.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.events = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(check());
        });
    }
    pub fn poll(&mut self, owner: HWND, mut note: impl FnMut(String)) -> bool {
        while let Some(event) = self.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let message = |s: &str, flags| unsafe {
                MessageBoxW(Some(owner), &HSTRING::from(s), w!("OneBox · 更新"), flags)
            };
            match event {
                Event::Progress(n) => {
                    note(format!("正在下载更新  {n}%"));
                    continue;
                }
                Event::Found(candidate) => {
                    let asset = &candidate.info.TargetFullRelease;
                    let text = format!(
                        "发现新版本 v{}，现在下载并重启 OneBox 吗？\n\n{}",
                        asset.Version,
                        asset.NotesMarkdown.chars().take(750).collect::<String>()
                    );
                    if message(&text, MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2) == IDYES {
                        let (tx, rx) = mpsc::channel();
                        self.events = Some(rx);
                        self.applying = true;
                        thread::spawn(move || {
                            let e = apply(candidate, tx.clone());
                            let _ = tx.send(e);
                        });
                        continue;
                    }
                }
                Event::Done(text) => {
                    if self.manual {
                        message(&text, MB_OK | MB_ICONINFORMATION);
                    }
                }
                Event::Failed(text) => {
                    if self.manual || self.applying {
                        message(&text, MB_OK | MB_ICONWARNING);
                    }
                }
                Event::Restart => return true,
            }
            *self = Self::default();
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_launch_only_starts_an_owned_stopped_service() {
        for mode in [SERVICE_AUTO_START, SERVICE_DEMAND_START] {
            assert!(should_start(true, mode, SERVICE_STOPPED));
            assert!(should_start(true, mode, SERVICE_STOP_PENDING));
            assert!(!should_start(false, mode, SERVICE_STOPPED));
            for state in [SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_PAUSED] {
                assert!(!should_start(true, mode, state));
            }
        }
        assert!(!should_start(true, SERVICE_DISABLED, SERVICE_STOPPED));
    }

    #[test]
    #[ignore = "Reads the public GitHub Latest feed"]
    fn latest_has_a_windows_update_package() {
        use velopack::sources::UpdateSource;
        let feed = stable_source()
            .get_release_feed("win", &Default::default(), "")
            .expect("read releases.win.json");
        let full = feed
            .Assets
            .iter()
            .find(|a| a.Type == "Full")
            .expect("full package");
        assert!(valid_asset(&full.FileName, &full.PackageId));
        assert_eq!(full.FileName, format!("OneBox-{}-full.nupkg", full.Version));
        assert!(full.Size > 0);
        assert_eq!(full.SHA256.len(), 64);
    }

    #[test]
    fn update_uses_only_a_sibling_service_and_a_full_package() {
        let exe = r"C:\Program Files\OneBox\OneBox.Service.exe";
        assert!(matches_path(&format!("\"{exe}\""), exe));
        assert!(!matches_path(&format!("\"{exe}\" --other"), exe));
        assert!(!matches_path(r"D:\older\OneBox.Service.exe", exe));
        assert!(valid_asset("OneBox-1.11.0-full.nupkg", "OneBox"));
        assert!(!valid_asset("../OneBox-1.11.0-full.nupkg", "OneBox"));
        assert!(!valid_asset("OneBox-1.11.0-full.nupkg", "Other"));
        assert!(!valid_asset("OneBox-1.11.0-delta.nupkg", "OneBox"));
    }
}
