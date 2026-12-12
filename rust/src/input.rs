//! Modal text fields. Standard dialog units and the native edit control keep
//! keyboard navigation, IME, password masking and clipboard behavior intact.
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Result},
};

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
    key: Option<u32>,
}

unsafe extern "system" fn key_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_CHAR || msg == WM_SYSCHAR {
            return LRESULT(0);
        }
        if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && let Ok(parent) = GetParent(hwnd)
        {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            if matches!(vk, VK_ESCAPE | VK_TAB | VK_RETURN) {
                return DefSubclassProc(hwnd, msg, wp, lp);
            }
            if matches!(vk, VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
                return LRESULT(0);
            }
            let mut mods = 0;
            for (key, bit) in [
                (VK_MENU, 1),
                (VK_CONTROL, 2),
                (VK_SHIFT, 4),
                (VK_LWIN, 8),
                (VK_RWIN, 8),
            ] {
                if GetKeyState(key.0 as i32) < 0 {
                    mods |= bit;
                }
            }
            let key = if matches!(vk, VK_DELETE | VK_BACK) && mods == 0 {
                0
            } else {
                mods << 16 | vk.0 as u32
            };
            let form = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut Form;
            if !form.is_null() {
                (*form).key = Some(key);
                let _ = SetWindowTextW(hwnd, &HSTRING::from(crate::desktop::shortcut_name(key)));
            }
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp.0);
                let dark = 1i32;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&raw const dark).cast(),
                    4,
                );
                let form = &*(lp.0 as *const Form);
                for (i, field) in form.fields.iter().enumerate() {
                    let _ = SetDlgItemTextW(hwnd, FIELD + i as i32, &HSTRING::from(field.initial));
                }
                if form.key.is_some()
                    && let Ok(edit) = GetDlgItem(Some(hwnd), FIELD)
                {
                    let _ = SetWindowSubclass(edit, Some(key_proc), 1, 0);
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
            WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let dc = HDC(wp.0 as *mut _);
                let bg = if msg == WM_CTLCOLOREDIT {
                    COLORREF(0x413332)
                } else {
                    COLORREF(0x28201e)
                };
                SetTextColor(dc, COLORREF(0xfaf0f1));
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
        key: None,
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
pub fn shortcut(owner: HWND, current: u32, check: bool) -> Result<Option<u32>> {
    let label = crate::desktop::shortcut_name(current);
    let fields = [Field::text("按下快捷键，按退格键清除", &label)];
    let layout = template("设置快捷键", &fields, "确定");
    let mut form = Form {
        fields: &fields,
        values: vec![],
        key: Some(current),
    };
    unsafe {
        let result = DialogBoxIndirectParamW(
            None,
            layout.as_ptr().cast(),
            Some(owner),
            Some(dialog),
            LPARAM((&raw mut form) as isize),
        );
        if result < 0 {
            return Err(Error::from_thread());
        }
        if result != IDOK.0 as isize {
            return Ok(None);
        }
        let value = form.key.unwrap_or(0);
        if check && value != 0 && value != current {
            if RegisterHotKey(
                Some(owner),
                0xbe00,
                HOT_KEY_MODIFIERS(value >> 16),
                value & 0xffff,
            )
            .is_err()
            {
                return Err(Error::new(E_FAIL, "快捷键已被占用，请重新设置"));
            }
            UnregisterHotKey(Some(owner), 0xbe00)?;
        }
        Ok(Some(value))
    }
}
