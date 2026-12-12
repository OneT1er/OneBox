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

pub fn get(key: &str) -> Option<String> {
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
    let value = HSTRING::from(value.to_string());
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            APP,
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
