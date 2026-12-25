use windows::{
    Win32::System::Registry::*,
    core::{HSTRING, PCWSTR, Result, w},
};

const APP: PCWSTR = w!("Software\\PowerAudioManager\\App");
const DEVICES: PCWSTR = w!("Software\\PowerAudioManager\\Devices");

fn read(path: PCWSTR, name: &str) -> Option<String> {
    let key = HSTRING::from(name);
    let mut len = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path,
            &key,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut len),
        )
        .ok()
        .ok()?;
        if len == 0 || len > 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u16; len.div_ceil(2) as usize];
        RegGetValueW(
            HKEY_CURRENT_USER,
            path,
            &key,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
        .ok()
        .ok()?;
        let end = buf.iter().position(|&v| v == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..end]).ok()
    }
}

/// Whether Windows apps use the light mode. Defaults to dark when unset.
pub fn system_light() -> bool {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
        .is_ok()
            && value == 1
    }
}

pub const FLUSH_MODIFIED: &str = "Clean.FlushModified";

// Use either explicit legacy selection until the user saves the merged switch.
// A saved "0" takes precedence even if both old switches remain set.
fn flush_modified(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    get(FLUSH_MODIFIED).or_else(|| {
        ["Clean.ModifiedPageList", "Clean.ModifiedFileCache"]
            .iter()
            .any(|key| get(key).as_deref() == Some("1"))
            .then(|| "1".into())
    })
}
pub fn get(key: &str) -> Option<String> {
    if key == FLUSH_MODIFIED {
        return flush_modified(|k| read(APP, k));
    }
    read(APP, key)
}
pub fn enabled(key: &str, default: bool) -> bool {
    match get(key).as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    }
}
pub fn module(name: &str) -> bool {
    enabled(&format!("UI.Show{name}"), true)
}
pub fn number<T: std::str::FromStr>(key: &str) -> Option<T> {
    get(key)?.parse().ok()
}
pub fn set(key: &str, value: impl ToString) -> Result<()> {
    write(APP, key, value)
}
fn write(path: PCWSTR, key: &str, value: impl ToString) -> Result<()> {
    let value = HSTRING::from(value.to_string());
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            path,
            &HSTRING::from(key),
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            ((value.len() + 1) * 2) as u32,
        )
        .ok()
    }
}
pub fn hidden(device: &str) -> bool {
    read(DEVICES, &format!("{device}:hidden")).as_deref() == Some("1")
}
pub fn device_key(device: &str) -> Option<u32> {
    read(DEVICES, &format!("{device}:hotkey"))?.parse().ok()
}
pub fn device_bindings() -> Vec<(String, u32)> {
    let mut keys = Vec::new();
    unsafe {
        let mut handle = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            DEVICES,
            None,
            KEY_QUERY_VALUE,
            &mut handle,
        )
        .is_err()
        {
            return keys;
        }
        let mut buf = vec![0u16; 16384];
        for index in 0.. {
            let mut n = buf.len() as u32;
            if RegEnumValueW(
                handle,
                index,
                Some(windows::core::PWSTR(buf.as_mut_ptr())),
                &mut n,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            let name = String::from_utf16_lossy(&buf[..n as usize]);
            if let Some(device) = name.strip_suffix(":hotkey")
                && let Some(value) = device_key(device).filter(|&k| k != 0)
            {
                keys.push((device.into(), value));
            }
        }
        let _ = RegCloseKey(handle);
    }
    keys
}
pub fn set_device(device: &str, name: &str, value: u32) -> Result<()> {
    write(DEVICES, &format!("{device}:{name}"), value)
}
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
pub fn installed() -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services\\OneBoxSvc"),
            None,
            KEY_READ,
            &mut key,
        )
        .is_err()
        {
            return false;
        }
        let _ = RegCloseKey(key);
        true
    }
}
pub fn starts() -> bool {
    enabled(
        "AutoStart.Enabled",
        installed() || read(RUN, "OneBox").is_some(),
    )
}
pub fn startup(on: bool) -> Result<()> {
    let svc = installed();
    if on && !svc {
        write(
            RUN,
            "OneBox",
            format!("\"{}\"", std::env::current_exe()?.display()),
        )?;
    } else if read(RUN, "OneBox").is_some() {
        unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("OneBox")).ok()?;
        }
    }
    if on {
        set("AutoStart.LastMethod", if svc { 3 } else { 1 })?;
    }
    set("AutoStart.Enabled", on as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merged_modified_pages_respects_old_choices_and_later_disable() {
        for old_page in [None, Some("0"), Some("1")] {
            for old_file in [None, Some("0"), Some("1")] {
                for saved in [None, Some("0"), Some("1")] {
                    let value = flush_modified(|key| {
                        match key {
                            FLUSH_MODIFIED => saved,
                            "Clean.ModifiedPageList" => old_page,
                            "Clean.ModifiedFileCache" => old_file,
                            _ => unreachable!(),
                        }
                        .map(str::to_owned)
                    });
                    let expected =
                        saved.map_or(old_page == Some("1") || old_file == Some("1"), |s| s == "1");
                    assert_eq!(value.as_deref() == Some("1"), expected);
                }
            }
        }
    }
}
