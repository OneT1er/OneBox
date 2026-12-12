use super::*;
use std::cell::{Cell, RefCell};
// Names from .NET 10 KeyInterop.KeyFromVirtualKey, matching HotkeyCaptureDialog.
// The scan code alone aliases Up with NumPad8 and Down with NumPad2.
fn key_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 => return format!("D{}", vk - 0x30),
        0x41..=0x5a => return char::from(vk as u8).to_string(),
        0x60..=0x69 => return format!("NumPad{}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6f),
        0x3 => "Cancel",
        0x8 => "Back",
        0x9 => "Tab",
        0xc => "Clear",
        0xd => "Return",
        0x10 => "LeftShift",
        0x11 => "LeftCtrl",
        0x12 => "LeftAlt",
        0x13 => "Pause",
        0x14 => "Capital",
        0x15 => "KanaMode",
        0x17 => "JunjaMode",
        0x18 => "FinalMode",
        0x19 => "HanjaMode",
        0x1b => "Escape",
        0x1c => "ImeConvert",
        0x1d => "ImeNonConvert",
        0x1e => "ImeAccept",
        0x1f => "ImeModeChange",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "Next",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x29 => "Select",
        0x2a => "Print",
        0x2b => "Execute",
        0x2c => "Snapshot",
        0x2d => "Insert",
        0x2e => "Delete",
        0x2f => "Help",
        0x5b => "LWin",
        0x5c => "RWin",
        0x5d => "Apps",
        0x5f => "Sleep",
        0x6a => "Multiply",
        0x6b => "Add",
        0x6c => "Separator",
        0x6d => "Subtract",
        0x6e => "Decimal",
        0x6f => "Divide",
        0x90 => "NumLock",
        0x91 => "Scroll",
        0xa0 => "LeftShift",
        0xa1 => "RightShift",
        0xa2 => "LeftCtrl",
        0xa3 => "RightCtrl",
        0xa4 => "LeftAlt",
        0xa5 => "RightAlt",
        0xa6 => "BrowserBack",
        0xa7 => "BrowserForward",
        0xa8 => "BrowserRefresh",
        0xa9 => "BrowserStop",
        0xaa => "BrowserSearch",
        0xab => "BrowserFavorites",
        0xac => "BrowserHome",
        0xad => "VolumeMute",
        0xae => "VolumeDown",
        0xaf => "VolumeUp",
        0xb0 => "MediaNextTrack",
        0xb1 => "MediaPreviousTrack",
        0xb2 => "MediaStop",
        0xb3 => "MediaPlayPause",
        0xb4 => "LaunchMail",
        0xb5 => "SelectMedia",
        0xb6 => "LaunchApplication1",
        0xb7 => "LaunchApplication2",
        0xba => "Oem1",
        0xbb => "OemPlus",
        0xbc => "OemComma",
        0xbd => "OemMinus",
        0xbe => "OemPeriod",
        0xbf => "OemQuestion",
        0xc0 => "Oem3",
        0xc1 => "AbntC1",
        0xc2 => "AbntC2",
        0xdb => "OemOpenBrackets",
        0xdc => "Oem5",
        0xdd => "Oem6",
        0xde => "OemQuotes",
        0xdf => "Oem8",
        0xe2 => "OemBackslash",
        0xe5 => "ImeProcessed",
        0xf0 => "OemAttn",
        0xf1 => "OemFinish",
        0xf2 => "OemCopy",
        0xf3 => "DbeSbcsChar",
        0xf4 => "OemEnlw",
        0xf5 => "OemBackTab",
        0xf6 => "DbeNoRoman",
        0xf7 => "DbeEnterWordRegisterMode",
        0xf8 => "DbeEnterImeConfigureMode",
        0xf9 => "EraseEof",
        0xfa => "Play",
        0xfb => "DbeNoCodeInput",
        0xfc => "NoName",
        0xfd => "Pa1",
        0xfe => "OemClear",
        _ => return format!("VK{vk:02X}"),
    }
    .into()
}
pub fn shortcut_name(key: u32) -> String {
    if key == 0 {
        return "未设置".into();
    }
    let mut label = String::new();
    for (mask, prefix) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
        if (key >> 16) & mask != 0 {
            label.push_str(prefix);
        }
    }
    label.push_str(&key_name(key & 0xffff));
    label
}
pub fn capture(vk: u32, mods: u32, sound: bool) -> Option<u32> {
    if vk == 0 || vk > 255 || mods > 15 || matches!(vk,0x10..=0x12|0x1b|0x5b|0x5c|0xa0..=0xa5) {
        return None;
    }
    if mods == 0 && !(sound && (0x70..=0x87).contains(&vk)) {
        return None;
    }
    Some((mods << 16) | vk)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_match_saved_wpf_keys() {
        for (vk, label) in [
            (37, "Left"),
            (38, "Up"),
            (39, "Right"),
            (40, "Down"),
            (104, "NumPad8"),
            (98, "NumPad2"),
            (187, "OemPlus"),
            (189, "OemMinus"),
            (48, "D0"),
            (106, "Multiply"),
            (107, "Add"),
            (108, "Separator"),
            (110, "Decimal"),
            (111, "Divide"),
            (109, "Subtract"),
            (123, "F12"),
        ] {
            assert_eq!(shortcut_name((2 << 16) | vk), format!("Ctrl+{label}"));
        }
        assert_eq!(shortcut_name(6 << 16 | 90), "Ctrl+Shift+Z");
        assert_eq!(shortcut_name(15 << 16 | 65), "Ctrl+Alt+Shift+Win+A");
    }
    #[test]
    fn message_uses_low_modifiers_high_vk_and_current_device_id() {
        let mut reg = Registry::default();
        for (i, vk) in [38u32, 40, 37, 39, 104, 98, 187, 189]
            .into_iter()
            .enumerate()
        {
            let id = FIRST_DEVICE + i as i32;
            let code = capture(vk, 2, false).unwrap();
            reg.entries.push((id, code));
            let lp = LPARAM(((vk << 16) | 2) as isize);
            assert!(reg.matches(id, lp));
            assert!(!reg.matches(id + 1, lp));
            assert!(!reg.matches(id, LPARAM(code as isize)));
            assert!(!reg.matches(id, LPARAM(((vk << 16) | 1) as isize)));
        }
    }
    #[test]
    fn only_soundpad_accepts_standalone_function_keys() {
        for key in [0x70, 0x87] {
            assert!(capture(key, 0, false).is_none());
            assert_eq!(capture(key, 0, true), Some(key));
        }
        for key in [0, 16, 17, 18, 27, 91, 92, 163, 164] {
            assert_eq!(capture(key, 2, true), None);
        }
        assert_eq!(capture(65, 0, true), None);
        assert_eq!(capture(38, 2, false), Some(2 << 16 | 38));
    }
}
pub const TRANSLATE_KEY: u32 = (6 << 16) | 0x54;
pub const COMMANDS: [(i32, &str, &str); 5] = [
    (SCREENSHOT, "Screenshot.Hotkey", ""),
    (CLIPBOARD, "Clipboard.Hotkey", "Clipboard"),
    (
        IMAGE_TRANSLATE,
        "Screenshot.ImageTranslateHotkey",
        "Translate",
    ),
    (POWER_CYCLE, "Power.CycleHotkey", "Power"),
    (AUDIO_CYCLE, "Audio.CycleHotkey", "Audio"),
];
pub fn assigned_command(value: u32) -> bool {
    value != 0
        && (value == TRANSLATE_KEY
            || COMMANDS
                .iter()
                .any(|&(_, pref, _)| prefs::number(pref) == Some(value))
            || crate::studio::control::SWITCHES.iter().any(|(suffix, _)| {
                prefs::number(&format!("AudioStudio.Hotkey.{suffix}")) == Some(value)
            }))
}
#[derive(Default)]
struct Registry {
    hwnd: HWND,
    entries: Vec<(i32, u32)>,
}
thread_local! {
    static REGISTERED:RefCell<Registry>=RefCell::new(Registry::default());
    static RECORDING:Cell<bool>=const{Cell::new(false)};
}
fn flags(id: i32, value: u32) -> HOT_KEY_MODIFIERS {
    let modifiers = HOT_KEY_MODIFIERS((value >> 16) & 15);
    if (STUDIO_SWITCH..CLIPBOARD).contains(&id) {
        modifiers | MOD_NOREPEAT
    } else {
        modifiers
    }
}
impl Registry {
    fn register(&mut self, id: i32, value: Option<u32>) -> bool {
        let Some(value) = value.filter(|v| v & 0xffff != 0) else {
            return true;
        };
        if unsafe { RegisterHotKey(Some(self.hwnd), id, flags(id, value), value & 0xffff) }.is_err()
        {
            return false;
        }
        self.entries.push((id, value));
        true
    }
    fn unbind(&self) {
        for &(id, _) in &self.entries {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
    }
    fn matches(&self, id: i32, lp: LPARAM) -> bool {
        self.entries
            .contains(&(id, (lp.0 as u32).rotate_left(16) & 0xf_ffff))
    }
}
// The capture dialog runs a nested STA message pump. Keep the timer from
// re-registering keys while recording and restore them even on Esc or error.
pub struct Recording;
impl Recording {
    pub fn begin() -> Result<Self> {
        if RECORDING.replace(true) {
            return Err(Error::new(E_FAIL, "正在设置快捷键"));
        }
        REGISTERED.with(|state| state.borrow().unbind());
        Ok(Self)
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        RECORDING.set(false);
        REGISTERED.with(|state| {
            let mut state = state.borrow_mut();
            for (id, key) in std::mem::take(&mut state.entries) {
                state.register(id, Some(key));
            }
        });
    }
}
pub struct Hotkeys;
impl Hotkeys {
    pub fn registered(&self, id: i32, lp: LPARAM) -> bool {
        !RECORDING.get() && REGISTERED.with(|b| b.borrow().matches(id, lp))
    }
    pub fn clear(&mut self, hwnd: HWND) {
        REGISTERED.with(|b| {
            let mut registry = b.borrow_mut();
            if registry.hwnd == hwnd {
                registry.unbind();
                registry.entries.clear();
            }
        });
    }
    pub fn refresh(
        &mut self,
        hwnd: HWND,
        devices: &[Device],
        studio: Option<&crate::studio::control::Shared>,
    ) -> bool {
        if RECORDING.get() {
            return true;
        }
        self.clear(hwnd);
        REGISTERED.with(|b| {
            let mut regs = b.borrow_mut();
            regs.hwnd = hwnd;
            let mut ok = true;
            if studio.is_some() {
                for (i, (suffix, _)) in crate::studio::control::SWITCHES.iter().enumerate() {
                    ok &= regs.register(
                        STUDIO_SWITCH + i as i32,
                        prefs::number(&format!("AudioStudio.Hotkey.{suffix}")),
                    );
                }
            }
            if prefs::module("Translate") {
                ok &= regs.register(TRANSLATE, Some(TRANSLATE_KEY));
            }
            for (id, key, module) in COMMANDS {
                if module.is_empty() || prefs::module(module) {
                    ok &= regs.register(id, prefs::number(key));
                }
            }
            if prefs::module("Audio") {
                for (i, device) in devices.iter().take(256).enumerate() {
                    ok &= regs.register(FIRST_DEVICE + i as i32, device.hotkey);
                }
            }
            if let Some(studio) = studio {
                let controller = studio.borrow();
                let sounds = &controller.config.sound_effects;
                for (i, sound) in sounds.iter().enumerate() {
                    ok &= regs.register(STUDIO_SOUND + i as i32, Some(sound.hotkey));
                }
                if !sounds.is_empty() {
                    ok &= regs.register(STUDIO_STOP, Some(crate::studio::config::STOP));
                }
            }
            ok
        })
    }
}
