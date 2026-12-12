use crate::{audio::Device, prefs};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

pub const TRAY_MESSAGE: u32 = WM_APP + 1;
pub const SHOW_MESSAGE: u32 = WM_APP + 2;
pub const AUDIO_CYCLE: i32 = 0xbfd2;
pub const POWER_CYCLE: i32 = 0xbfd3;
pub const FIRST_DEVICE: i32 = 0xb000;
pub const TRANSLATE: i32 = 0xbfff;
pub const IMAGE_TRANSLATE: i32 = 0xbfd1;
pub const CLIPBOARD: i32 = 0xbfd0;

pub fn monitor(hwnd: HWND) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info
}

pub fn bounds(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    r
}

fn icon() -> Result<HICON> {
    let bytes = include_bytes!("../../src/app.ico");
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let entry = bytes[6..]
        .as_chunks::<16>()
        .0
        .iter()
        .take(count)
        .min_by_key(|e| e[0].abs_diff(32))
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
    let start = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
    let bits = bytes
        .get(start..start + len)
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    unsafe { CreateIconFromResourceEx(bits, true, 0x30000, 32, 32, LR_DEFAULTCOLOR) }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    pub taskbar_created: u32,
}
impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: icon()?,
            ..Default::default()
        };
        for (dest, c) in data.szTip.iter_mut().zip("OneBox".encode_utf16()) {
            *dest = c;
        }
        let tray = Self {
            data,
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        };
        tray.add()?;
        Ok(tray)
    }
    pub fn add(&self) -> Result<()> {
        unsafe { Shell_NotifyIconW(NIM_ADD, &self.data).ok() }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}

pub struct Popup<T> {
    menu: HMENU,
    items: Vec<T>,
}
impl<T> Popup<T> {
    pub fn new() -> Result<Self> {
        Ok(Self {
            menu: unsafe { CreatePopupMenu()? },
            items: Vec::new(),
        })
    }
    pub fn item(&mut self, label: &str, checked: bool, action: T) -> Result<()> {
        let flags = if checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let label = HSTRING::from(label.replace('&', "&&"));
        unsafe {
            AppendMenuW(self.menu, flags, self.items.len() + 1, &label)?;
        }
        self.items.push(action);
        Ok(())
    }
    pub fn separator(&self) -> Result<()> {
        unsafe { AppendMenuW(self.menu, MF_SEPARATOR, 0, None) }
    }
    pub fn pick(mut self, hwnd: HWND) -> Option<T> {
        let mut point = POINT::default();
        let cmd = unsafe {
            GetCursorPos(&mut point).ok()?;
            let _ = SetForegroundWindow(hwnd);
            let choice = TrackPopupMenu(
                self.menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
            .0;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            choice
        };
        if cmd < 1 || cmd as usize > self.items.len() {
            None
        } else {
            Some(self.items.swap_remove(cmd as usize - 1))
        }
    }
}
impl<T> Drop for Popup<T> {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.menu);
        }
    }
}

pub fn open(path: &str) -> Result<()> {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as usize <= 32 {
        Err(Error::from(E_FAIL))
    } else {
        Ok(())
    }
}

#[derive(Default)]
pub struct Hotkeys(Vec<i32>);
impl Hotkeys {
    fn register(&mut self, hwnd: HWND, id: i32, key: Option<u32>) -> bool {
        let Some(value) = key.filter(|n| n & 0xffff != 0) else {
            return true;
        };
        let mods = HOT_KEY_MODIFIERS((value >> 16) & 15) | MOD_NOREPEAT;
        if unsafe { RegisterHotKey(Some(hwnd), id, mods, value & 0xffff) }.is_err() {
            return false;
        }
        self.0.push(id);
        true
    }
    pub fn clear(&mut self, hwnd: HWND) {
        for id in self.0.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
        }
    }
    pub fn refresh(&mut self, hwnd: HWND, devices: &[Device]) -> bool {
        self.clear(hwnd);
        let mut ok = true;
        if prefs::module("Clipboard") {
            ok &= self.register(hwnd, CLIPBOARD, prefs::number("Clipboard.Hotkey"));
        }
        if prefs::module("Translate") {
            ok &= self.register(
                hwnd,
                IMAGE_TRANSLATE,
                prefs::number("Screenshot.ImageTranslateHotkey"),
            );
            ok &= self.register(hwnd, TRANSLATE, Some(6 << 16 | 0x54));
        }
        if prefs::module("Power") {
            ok &= self.register(hwnd, POWER_CYCLE, prefs::number("Power.CycleHotkey"));
        }
        if prefs::module("Audio") {
            ok &= self.register(hwnd, AUDIO_CYCLE, prefs::number("Audio.CycleHotkey"));
            for (i, dev) in devices.iter().take(256).enumerate() {
                ok &= self.register(hwnd, FIRST_DEVICE + i as i32, dev.hotkey);
            }
        }
        ok
    }
}
