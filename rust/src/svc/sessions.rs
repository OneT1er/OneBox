use super::pipes::Runtime;
use onebox::transport::{Handle, token_sid};
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Environment::*, Registry::*, RemoteDesktop::*, Threading::*},
    },
    core::{HSTRING, PWSTR, Result, w},
};

struct Session {
    id: u32,
    sid: String,
    token: Handle,
}
fn active() -> Result<Vec<Session>> {
    unsafe {
        let mut buf = ptr::null_mut();
        let mut count = 0;
        WTSEnumerateSessionsW(None, 0, 1, &mut buf, &mut count)?;
        let mut result = Vec::new();
        for i in 0..count as usize {
            let state = &*buf.add(i);
            if state.SessionId == 0 || (state.State != WTSActive && state.State != WTSConnected) {
                continue;
            }
            let mut token = Handle(HANDLE::default());
            if WTSQueryUserToken(state.SessionId, &mut token.0).is_err() {
                continue;
            }
            if let Ok(sid) = token_sid(token.0) {
                result.push(Session {
                    id: state.SessionId,
                    sid,
                    token,
                });
            }
        }
        WTSFreeMemory(buf.cast());
        Ok(result)
    }
}
fn autostart(enabled: Option<&str>, method: Option<&str>) -> bool {
    enabled != Some("0") && method.and_then(|s| s.parse::<i32>().ok()).unwrap_or(3) == 3
}
impl Session {
    fn pref(&self, name: &str) -> Result<Option<String>> {
        // Read the active user's hive by SID. HKCU on the service thread is SYSTEM.
        let path = HSTRING::from(format!(r"{}\Software\PowerAudioManager\App", self.sid));
        let mut buf = [0u16; 64];
        let mut len = size_of_val(&buf) as u32;
        let code = unsafe {
            RegGetValueW(
                HKEY_USERS,
                &path,
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        code.ok()?;
        Ok(Some(String::from_utf16_lossy(
            &buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())],
        )))
    }
    fn launch(&self) -> Result<()> {
        if !autostart(
            self.pref("AutoStart.Enabled")?.as_deref(),
            self.pref("AutoStart.LastMethod")?.as_deref(),
        ) {
            return Ok(());
        }
        let exe = std::env::current_exe()?.with_file_name("OneBox.exe");
        let dir = HSTRING::from(exe.parent().unwrap().as_os_str());
        let args = HSTRING::from(exe.as_os_str());
        let mut command: Vec<u16> = format!("\"{}\"", exe.display())
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            let mut environment = ptr::null_mut();
            CreateEnvironmentBlock(&mut environment, Some(self.token.0), false)?;
            let mut info = PROCESS_INFORMATION::default();
            let startup = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                lpDesktop: PWSTR(w!("winsta0\\default").0.cast_mut()),
                ..Default::default()
            };
            // WTSQueryUserToken supplies the signed-in user's primary token.
            // No service handles or service environment are inherited by the GUI.
            let created = CreateProcessAsUserW(
                Some(self.token.0),
                &args,
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_UNICODE_ENVIRONMENT,
                Some(environment),
                &dir,
                &startup,
                &mut info,
            );
            let _ = DestroyEnvironmentBlock(environment);
            created?;
            let _ = CloseHandle(info.hThread);
            let _ = CloseHandle(info.hProcess);
        }
        Ok(())
    }
}
#[derive(Default)]
struct Launch {
    done: bool,
    retry: Option<Instant>,
    failures: u32,
}
impl Launch {
    fn due(&self, now: Instant) -> bool {
        !self.done && self.retry.is_none_or(|t| now >= t)
    }
    fn record(&mut self, now: Instant, success: bool) {
        self.done = success;
        if !success {
            self.retry = Some(now + Duration::from_secs((5 << self.failures.min(4)).min(60)));
            self.failures = self.failures.saturating_add(1);
        }
    }
}
#[derive(Default)]
pub struct Manager {
    services: HashMap<String, Runtime>,
    launches: HashMap<(u32, String), Launch>,
}
impl Manager {
    pub fn refresh(&mut self) {
        let Ok(current) = active() else {
            return;
        };
        let mut ids = HashSet::new();
        let mut sids = HashSet::new();
        for session in current {
            let key = (session.id, session.sid.clone());
            ids.insert(key.clone());
            sids.insert(session.sid.clone());
            if let Entry::Vacant(entry) = self.services.entry(session.sid.clone())
                && let Ok(runtime) = Runtime::start(&session.sid)
            {
                entry.insert(runtime);
            }
            let launch = self.launches.entry(key).or_default();
            let now = Instant::now();
            if launch.due(now) {
                launch.record(now, session.launch().is_ok());
            }
        }
        self.services.retain(|sid, _| sids.contains(sid));
        self.launches.retain(|id, _| ids.contains(id));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respects_registry_choice_and_retries_only_failed_launches() {
        assert!(autostart(None, None));
        assert!(autostart(Some("1"), Some("3")));
        assert!(!autostart(Some("0"), None));
        assert!(!autostart(Some("1"), Some("2")));
        let mut launch = Launch::default();
        let mut now = Instant::now();
        for delay in [5, 10, 20, 40, 60, 60] {
            assert!(launch.due(now));
            launch.record(now, false);
            assert!(!launch.due(now));
            now += Duration::from_secs(delay);
        }
        launch.record(now, true);
        assert!(!launch.due(now + Duration::from_secs(3600)));
    }
}
