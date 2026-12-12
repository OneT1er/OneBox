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
pub const SCREENSHOT: i32 = 0xbffe;
pub const STUDIO_SWITCH: i32 = 0xbf80;
pub const STUDIO_STOP: i32 = 0xbf8f;
pub const STUDIO_SOUND: i32 = 0xbf90;

pub fn exe_name(hwnd: HWND) -> Option<(u32, String)> {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut id));
    }
    let path = process_path(id)?;
    let name = std::path::Path::new(&path).file_stem()?.to_str()?;
    Some((id, name.to_owned()))
}
pub fn process_path(id: u32) -> Option<String> {
    use windows::{Win32::System::Threading::*, core::PWSTR};
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..len as usize]))
    }
}

pub fn shortcut_name(key: u32) -> String {
    if key == 0 {
        return "未设置".into();
    }
    let mut label = String::new();
    for (bit, name) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
        if key >> 16 & bit != 0 {
            label.push_str(name)
        }
    }
    unsafe {
        let scan = MapVirtualKeyW(key & 0xffff, MAPVK_VK_TO_VSC_EX);
        let mut name = [0; 64];
        let len = GetKeyNameTextW(
            (((scan & 0xff) << 16) | if scan > 255 { 1 << 24 } else { 0 }) as i32,
            &mut name,
        );
        if len > 0 {
            label.push_str(&String::from_utf16_lossy(&name[..len as usize]))
        } else {
            label.push_str(&format!("VK{:02X}", key & 0xffff));
        }
    }
    label
}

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
    unsafe {
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let icon = LoadImageW(
            Some(HINSTANCE(instance.0)),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            32,
            32,
            LR_DEFAULTCOLOR,
        )?;
        Ok(HICON(icon.0))
    }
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

pub mod menu;
pub struct Popup<T> {
    menu: HMENU,
    items: Vec<T>,
    labels: Vec<String>,
    pub header: bool,
    theme: Option<menu::Theme>,
}
impl<T> Popup<T> {
    pub fn new() -> Result<Self> {
        Ok(Self {
            menu: unsafe { CreatePopupMenu()? },
            items: Vec::new(),
            labels: Vec::new(),
            header: false,
            theme: None,
        })
    }
    pub fn item(&mut self, label: &str, checked: bool, action: T) -> Result<()> {
        let flags = if checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        self.labels.push(label.to_string());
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
            self.theme = menu::Theme::install(
                hwnd,
                self.menu,
                std::mem::take(&mut self.labels),
                self.header,
            );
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
pub struct Hotkeys(Vec<(i32, u32)>);
impl Hotkeys {
    pub fn registered(&self, id: i32, lp: LPARAM) -> bool {
        let encoded = (lp.0 as u32).rotate_left(16);
        self.0.contains(&(id, encoded & 0x000f_ffff))
    }
    fn register(&mut self, hwnd: HWND, id: i32, key: Option<u32>) -> bool {
        let Some(value) = key.filter(|n| n & 0xffff != 0) else {
            return true;
        };
        let mods = HOT_KEY_MODIFIERS((value >> 16) & 15) | MOD_NOREPEAT;
        if unsafe { RegisterHotKey(Some(hwnd), id, mods, value & 0xffff) }.is_err() {
            return false;
        }
        self.0.push((id, value));
        true
    }
    pub fn clear(&mut self, hwnd: HWND) {
        for (id, _) in self.0.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
        }
    }
    pub fn refresh(
        &mut self,
        hwnd: HWND,
        devices: &[Device],
        studio: Option<&crate::studio::control::Shared>,
    ) -> bool {
        self.clear(hwnd);
        let mut ok = true;
        ok &= self.register(hwnd, SCREENSHOT, prefs::number("Screenshot.Hotkey"));
        if let Some(shared) = studio {
            for (i, (name, _)) in crate::studio::control::SWITCHES.iter().enumerate() {
                ok &= self.register(
                    hwnd,
                    STUDIO_SWITCH + i as i32,
                    prefs::number(&format!("AudioStudio.Hotkey.{name}")),
                );
            }
            let controller = shared.borrow();
            if !controller.config.sound_effects.is_empty() {
                ok &= self.register(hwnd, STUDIO_STOP, Some(crate::studio::config::STOP));
                for (i, sound) in controller.config.sound_effects.iter().enumerate() {
                    ok &= self.register(hwnd, STUDIO_SOUND + i as i32, Some(sound.hotkey));
                }
            }
        }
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
