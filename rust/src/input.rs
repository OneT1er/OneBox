//! Modal text fields. Standard dialog units and the native edit control keep
//! keyboard navigation, IME, password masking and clipboard behavior intact.
use crate::theme::{self, t};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result},
};

mod inline;
pub use inline::{edit, search};
const FIELD: i32 = 101;
pub struct Field<'a> {
    pub name: &'a str,
    pub initial: &'a str,
    pub secret: bool,
    pub lines: u16,
}

impl<'a> Field<'a> {
    pub fn text(name: &'a str, initial: &'a str) -> Self {
        Self {
            name,
            initial,
            secret: false,
            lines: 1,
        }
    }
}

struct Form<'a> {
    fields: &'a [Field<'a>],
    values: Vec<String>,
}

/// Match the title bar to the theme and repaint. Colors are read on paint.
fn dress(hwnd: HWND) {
    let dark = t().dark as i32;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            4,
        );
        let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        let _ = RedrawWindow(Some(hwnd), None, None, flags);
    }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp.0);
                dress(hwnd);
                let form = &*(lp.0 as *const Form);
                for (i, field) in form.fields.iter().enumerate() {
                    let _ = SetDlgItemTextW(hwnd, FIELD + i as i32, &HSTRING::from(field.initial));
                }
                1
            }
            WM_COMMAND => {
                let id = wp.0 as u16 as i32;
                if id == IDOK.0 {
                    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Form;
                    if data.is_null() {
                        return 0;
                    }
                    let mut values = Vec::new();
                    let count = (&*data).fields.len();
                    for i in 0..count {
                        let mut buf = vec![0u16; 65536];
                        let len = GetDlgItemTextW(hwnd, FIELD + i as i32, &mut buf) as usize;
                        values.push(String::from_utf16_lossy(&buf[..len]));
                    }
                    (*data).values = values;
                } else if id != IDCANCEL.0 {
                    return 0;
                }
                let _ = EndDialog(hwnd, id as isize);
                1
            }
            // The main window reloads the theme during the same broadcast.
            WM_SETTINGCHANGE => {
                let _ = PostMessageW(Some(hwnd), WM_APP, WPARAM(0), LPARAM(0));
                0
            }
            WM_APP => {
                dress(hwnd);
                1
            }
            WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let dc = HDC(wp.0 as *mut _);
                let bg = if msg == WM_CTLCOLOREDIT {
                    COLORREF(theme::bgr(t().well))
                } else {
                    COLORREF(theme::bgr(t().card))
                };
                SetTextColor(dc, COLORREF(theme::bgr(t().text)));
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                GetStockObject(DC_BRUSH).0 as isize
            }
            _ => 0,
        }
    }
}

// Standard DLGTEMPLATE plus UTF-16 variable fields. Each control must start
// on a DWORD boundary, including after non-ASCII labels.
fn template(title: &str, fields: &[Field], accept: &str) -> Vec<u32> {
    let height = fields
        .iter()
        .map(|f| 38 + f.lines.saturating_sub(1) * 12)
        .sum::<u16>()
        + 39;
    let style = WS_POPUP.0
        | WS_CAPTION.0
        | WS_SYSMENU.0
        | DS_MODALFRAME as u32
        | DS_SETFONT as u32
        | DS_CENTER as u32;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        (fields.len() * 2 + 2) as u16,
        0,
        0,
        260,
        height,
        0,
        0,
    ];
    words.extend(title.encode_utf16());
    words.extend([0, 9]);
    words.extend("Microsoft YaHei UI".encode_utf16());
    words.push(0);
    let mut item = |id: u16, class: u16, label: &str, style: u32, [x, y, w, h]: [u16; 4]| {
        if words.len() % 2 != 0 {
            words.push(0);
        }
        let bits = WS_VISIBLE.0 | WS_CHILD.0 | style;
        words.extend([
            bits as u16,
            (bits >> 16) as u16,
            0,
            0,
            x,
            y,
            w,
            h,
            id,
            0xffff,
            class,
        ]);
        words.extend(label.encode_utf16());
        words.extend([0, 0]);
    };
    let mut y = 8;
    for (i, f) in fields.iter().enumerate() {
        let lines = f.lines.max(1);
        let height = 18 + (lines - 1) * 12;
        item(0xffff, 0x82, f.name, 0, [10, y, 240, 12]);
        let edit = if lines == 1 {
            ES_AUTOHSCROLL as u32
        } else {
            (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0
        };
        let mask = if f.secret { ES_PASSWORD as u32 } else { 0 };
        item(
            FIELD as u16 + i as u16,
            0x81,
            "",
            WS_TABSTOP.0 | WS_BORDER.0 | edit | mask,
            [10, y + 13, 240, height],
        );
        y += height + 20;
    }
    item(
        IDOK.0 as u16,
        0x80,
        accept,
        WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
        [136, y, 55, 19],
    );
    item(
        IDCANCEL.0 as u16,
        0x80,
        "取消",
        WS_TABSTOP.0,
        [195, y, 55, 19],
    );
    if words.len() % 2 != 0 {
        words.push(0);
    }
    words
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[lo, hi]| lo as u32 | ((hi as u32) << 16))
        .collect()
}

pub fn ask(
    owner: HWND,
    title: &str,
    fields: &[Field],
    accept: &str,
) -> Result<Option<Vec<String>>> {
    let layout = template(title, fields, accept);
    let mut form = Form {
        fields,
        values: Vec::new(),
    };
    // The call is synchronous. The stack-owned form and template both
    // outlive every notification, including destruction of the dialog.
    let result = unsafe {
        DialogBoxIndirectParamW(
            None,
            layout.as_ptr().cast(),
            Some(owner),
            Some(dialog),
            LPARAM((&raw mut form) as isize),
        )
    };
    match result {
        -1 => Err(Error::from_thread()),
        n if n == IDOK.0 as isize => Ok(Some(form.values)),
        _ => Ok(None),
    }
}
use crate::{
    desktop::{keys, shortcut_name},
    drawing::{Align::*, Canvas, Font::*, rect},
    windows_ui::{self, Content, Frame},
};
use std::{cell::Cell, rc::Rc};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Global,
    GameBar,
    Device,
    Sound,
}
struct Capture {
    current: u32,
    mode: Shortcut,
    value: u32,
    warning: bool,
    result: Rc<Cell<Option<u32>>>,
}
impl Capture {
    fn accept(&self, f: Frame) {
        if self.value != 0 && !self.warning {
            self.result.set(Some(self.value));
            windows_ui::close(f.hwnd);
        }
    }
}
impl Content for Capture {
    fn key(&mut self, f: Frame, key: u32) -> bool {
        if key == VK_ESCAPE.0 as u32 {
            return false;
        }
        let mut mods = 0;
        for (vk, mask) in [
            (VK_MENU, 1),
            (VK_CONTROL, 2),
            (VK_SHIFT, 4),
            (VK_LWIN, 8),
            (VK_RWIN, 8),
        ] {
            if unsafe { GetKeyState(vk.0 as i32) } < 0 {
                mods |= mask;
            }
        }
        if key == VK_RETURN.0 as u32 && mods == 0 {
            self.accept(f);
            return true;
        }
        if let Some(code) = keys::capture(key, mods, self.mode == Shortcut::Sound) {
            self.value = code;
            self.warning =
                code != self.current && self.mode != Shortcut::GameBar && !available(f.hwnd, code);
        }
        true
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.over(172., 146., 72., 32.) {
            windows_ui::close(f.hwnd);
        }
        if f.over(252., 146., 72., 32.) {
            self.accept(f);
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Settings", "设置快捷键");
        if self.value == 0 {
            c.text(
                "(请按键)",
                rect(12., 48., 316., 40.),
                Number,
                Center,
                t().soft,
            );
        } else {
            let label = shortcut_name(self.value);
            let parts: Vec<_> = label.split('+').collect();
            let width = |s: &str| (s.len() as f32 * 8. + 20.).max(36.);
            let total =
                parts.iter().map(|s| width(s)).sum::<f32>() + 18. * (parts.len() - 1) as f32;
            let scale = (316. / total).min(1.);
            let mut x = (340. - total * scale) * 0.5;
            for (i, s) in parts.iter().enumerate() {
                let w = width(s) * scale;
                if i > 0 {
                    c.text("+", rect(x, 48., 18. * scale, 36.), Label, Center, t().soft);
                    x += 18. * scale;
                }
                c.fill(rect(x, 48., w, 36.), 6., t().switch_off);
                c.fill(rect(x + 1., 49., w - 2., 32.), 5., t().raised);
                c.text(
                    s,
                    rect(x, 48., w, 33.),
                    if scale < 0.8 { Small } else { Brand },
                    Center,
                    t().text,
                );
                x += w;
            }
        }
        c.text(
            if self.mode == Shortcut::Sound {
                "请按组合键或 F1–F24，按 Esc 取消"
            } else {
                "请按下组合键，按 Esc 取消"
            },
            rect(10., 92., 320., 22.),
            Label,
            Center,
            t().soft,
        );
        if self.warning {
            c.text(
                "该快捷键已被其他程序占用",
                rect(10., 114., 320., 22.),
                Small,
                Center,
                t().warn,
            );
        }
        f.button(c, rect(172., 146., 72., 32.), "取消", false);
        f.button(c, rect(252., 146., 72., 32.), "确定", true);
    }
}
fn available(hwnd: HWND, code: u32) -> bool {
    unsafe {
        if RegisterHotKey(
            Some(hwnd),
            0xbe00,
            HOT_KEY_MODIFIERS(code >> 16),
            code & 0xffff,
        )
        .is_err()
        {
            return false;
        }
        UnregisterHotKey(Some(hwnd), 0xbe00).is_ok()
    }
}
pub fn shortcut(owner: HWND, current: u32, mode: Shortcut) -> Result<Option<u32>> {
    let result = Rc::new(Cell::new(None));
    let _pause = keys::Recording::begin()?;
    windows_ui::modal(
        owner,
        "设置快捷键",
        340.,
        194.,
        Capture {
            current,
            mode,
            value: current,
            warning: false,
            result: result.clone(),
        },
    )?;
    Ok(result.get())
}
pub fn preview_key(dir: &std::path::Path) -> Result<()> {
    windows_ui::preview(
        &dir.join("settings-shortcut.bmp"),
        340,
        194,
        Capture {
            current: 0,
            value: 2 << 16 | 38,
            mode: Shortcut::Global,
            warning: false,
            result: Rc::new(Cell::new(None)),
        },
    )
}
