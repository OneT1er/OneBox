//! Modeless translation editor. Native EDIT children keep IME, range
//! selection, undo and clipboard shortcuts. The shell uses the panel theme.
use crate::theme::{self, t};
use crate::{
    clipboard,
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, rect},
    prefs,
    translate::{Client, Outcome, Source},
    windows_ui::{self, Frame},
};
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, Result, w},
};

const RUN: u32 = WM_APP + 14;
const LANGS: [(&str, &str); 10] = [
    ("auto", "自动检测"),
    ("zh", "中文"),
    ("en", "英语"),
    ("jp", "日语"),
    ("kor", "韩语"),
    ("fra", "法语"),
    ("de", "德语"),
    ("ru", "俄语"),
    ("spa", "西班牙语"),
    ("ara", "阿拉伯语"),
];
const FROM: &str = "Translate.From";
const TO: &str = "Translate.To";
thread_local! {static WINDOW:Cell<HWND>=Cell::new(HWND::default());}

fn get(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
fn set(hwnd: HWND, text: &str) -> Result<()> {
    let value = text.replace("\r\n", "\n").replace('\n', "\r\n");
    unsafe { SetWindowTextW(hwnd, &HSTRING::from(value)) }
}
fn language(key: &str) -> usize {
    let saved = prefs::get(key).unwrap_or_default();
    LANGS
        .iter()
        .position(|(code, _)| *code == saved)
        .unwrap_or(0)
        .max(usize::from(key == TO))
}
unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _ref: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_KEYDOWN
            && let Ok(parent) = GetParent(hwnd)
        {
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let key = VIRTUAL_KEY(wp.0 as u16);
            if key == VK_RETURN && ctrl {
                let _ = PostMessageW(Some(parent), RUN, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if key == VK_ESCAPE {
                let _ = PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if key == VK_TAB {
                if let Ok(other) = GetDlgItem(
                    Some(parent),
                    if GetDlgCtrlID(hwnd) == 101 { 102 } else { 101 },
                ) {
                    let _ = SetFocus(Some(other));
                }
                return LRESULT(0);
            }
        }
        if msg == WM_CHAR && matches!(wp.0, 9 | 10) {
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
fn edit(parent: HWND, readonly: bool) -> Result<HWND> {
    unsafe {
        let bits = (ES_AUTOVSCROLL
            | ES_MULTILINE
            | ES_WANTRETURN
            | if readonly { ES_READONLY } else { 0 }) as u32;
        let id = if readonly { 102 } else { 101 };
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(bits),
            0,
            0,
            1,
            1,
            Some(parent),
            Some(HMENU(std::ptr::without_provenance_mut(id))),
            None,
            None,
        )?;
        SetWindowSubclass(hwnd, Some(edit_proc), 1, 0).ok()?;
        SendMessageW(
            hwnd,
            windows::Win32::UI::Controls::EM_SETLIMITTEXT,
            Some(WPARAM(1024 * 1024)),
            None,
        );
        Ok(hwnd)
    }
}
struct Inflight {
    cancel: Arc<AtomicBool>,
    result: Receiver<Outcome>,
}
impl Drop for Inflight {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
struct Editor {
    src: HWND,
    dst: HWND,
    font: HFONT,
    canvas: Option<Canvas>,
    scale: f32,
    size: SIZE,
    frame: Frame,
    from: usize,
    to: usize,
    status: String,
    working: Option<Inflight>,
}
impl Drop for Editor {
    fn drop(&mut self) {
        WINDOW.set(HWND::default());
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}
impl Editor {
    fn update_size(&mut self, hwnd: HWND) -> Result<()> {
        unsafe {
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            if r.right <= 0 || r.bottom <= 0 {
                return Ok(());
            }
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
            let px = |v: f32| (v * scale).round() as i32;
            self.size = SIZE {
                cx: r.right,
                cy: r.bottom,
            };
            self.frame.hwnd = hwnd;
            self.frame.width = r.right as f32 / scale;
            self.frame.height = r.bottom as f32 / scale;
            let mid = self.frame.width * 0.5;
            let font = if self.scale == scale {
                self.font
            } else {
                CreateFontW(
                    -px(14.),
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Microsoft YaHei UI"),
                )
            };
            for (control, x) in [(self.src, 26.), (self.dst, mid + 18.)] {
                if control.is_invalid() {
                    continue;
                }
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
                MoveWindow(
                    control,
                    px(x),
                    px(96.),
                    px((mid - 44.).max(60.)),
                    px((self.frame.height - 178.).max(40.)),
                    true,
                )?;
            }
            if font != self.font && !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
            self.font = font;
            self.scale = scale;
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        Ok(())
    }
    fn draw(&self, c: &Canvas, count: i32) {
        let f = self.frame;
        f.header(c, "Translate", "翻译");
        let (w, h) = (f.width, f.height);
        let mid = w / 2.;
        c.symbol("Settings", rect(w - 60., 12., 16., 16.), t().soft);
        for (x, id) in [(12., self.from), (190., self.to)] {
            c.fill(rect(x, 40., 130., 32.), 6., t().raised);
            c.text(
                LANGS[id].1,
                rect(x + 10., 40., 96., 32.),
                Label,
                Left,
                t().text,
            );
            c.symbol("ChevronDown", rect(x + 106., 50., 12., 12.), t().soft);
        }
        f.button(c, rect(150., 40., 32., 32.), "⇄", false);
        for (x, bg) in [(12., t().card), (mid + 4., t().well)] {
            c.fill(rect(x, 82., mid - 16., h - 118.), 10., bg);
            c.line((x + 12., h - 80.), (x + mid - 28., h - 80.), 1., t().border);
        }
        c.text(
            &format!("{count} 字"),
            rect(26., h - 80., (mid - 194.).max(28.), 44.),
            Small,
            Left,
            t().soft,
        );
        c.symbol("Close", rect(mid - 164., h - 65., 14., 14.), t().soft);
        f.button(
            c,
            rect(mid - 136., h - 74., 124., 32.),
            "翻译   Ctrl+Enter",
            true,
        );
        c.text(
            &self.status,
            rect(mid + 18., h - 80., (mid - 145.).max(45.), 44.),
            Small,
            Left,
            t().soft,
        );
        f.button(c, rect(w - 122., h - 74., 102., 32.), "复制译文", false);
        c.text(
            "由百度翻译提供 · Ctrl+Enter 触发翻译 · Ctrl+Shift+T 全局翻译剪贴板",
            rect(12., h - 36., w - 24., 32.),
            Small,
            Center,
            t().faint,
        );
    }
    fn paint(&mut self, dc: HDC) -> Result<()> {
        if self.size.cx < 1 || self.size.cy < 1 {
            return Ok(());
        }
        if self.canvas.is_none() {
            self.canvas = Some(Canvas::new(self.size)?)
        }
        self.canvas.as_mut().unwrap().begin(self.size, self.scale)?;
        let c = self.canvas.as_ref().unwrap();
        self.draw(c, unsafe { GetWindowTextLengthW(self.src) });
        c.blit(dc)
    }
    fn start(&mut self) -> Result<()> {
        let text = get(self.src);
        if text.trim().is_empty() {
            self.status = "请先输入原文".into();
            return Ok(());
        }
        let Some(client) = Client::load(self.frame.hwnd)? else {
            return Ok(());
        };
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.working = Some(Inflight {
            result,
            cancel: cancel.clone(),
        });
        self.status = "翻译中…".into();
        thread::spawn(move || {
            let _ =
                tx.send(client.run_until(Source::Text(text), || cancel.load(Ordering::Relaxed)));
        });
        Ok(())
    }
    fn pick(&mut self, source: bool) -> Result<()> {
        let (key, current) = if source {
            (FROM, &mut self.from)
        } else {
            (TO, &mut self.to)
        };
        let mut popup = Popup::new()?;
        for (i, (_, name)) in LANGS.iter().enumerate().skip(usize::from(!source)) {
            popup.item(name, i == *current, i)?
        }
        if let Some(index) = popup.pick(self.frame.hwnd) {
            prefs::set(key, LANGS[index].0)?;
            *current = index;
            self.working = None;
            self.status.clear();
        }
        Ok(())
    }
    fn click(&mut self) -> Result<()> {
        let f = self.frame;
        let (w, h) = (f.width, f.height);
        if f.over(w - 36., 4., 32., 32.) {
            windows_ui::close(f.hwnd);
        } else if f.over(w - 68., 4., 32., 32.) {
            if crate::settings::translation(f.hwnd)? {
                self.from = language(FROM);
                self.to = language(TO);
                self.status = "已保存设置".into();
            }
        } else if f.y < 40. {
            unsafe {
                SendMessageW(
                    f.hwnd,
                    WM_NCLBUTTONDOWN,
                    Some(WPARAM(HTCAPTION as usize)),
                    Some(LPARAM(0)),
                );
            }
        } else if f.over(12., 40., 130., 32.) {
            self.pick(true)?;
        } else if f.over(190., 40., 130., 32.) {
            self.pick(false)?;
        } else if f.over(150., 40., 32., 32.) && self.from != 0 {
            std::mem::swap(&mut self.from, &mut self.to);
            prefs::set(FROM, LANGS[self.from].0)?;
            prefs::set(TO, LANGS[self.to].0)?;
            self.working = None;
            self.status.clear();
            let translated = get(self.dst);
            if !translated.is_empty() {
                set(self.dst, &get(self.src))?;
                set(self.src, &translated)?;
            }
        } else if f.over(w / 2. - 136., h - 74., 124., 32.) {
            self.start()?
        } else if f.over(w / 2. - 174., h - 74., 32., 32.) {
            self.working = None;
            self.status.clear();
            set(self.src, "")?;
            set(self.dst, "")?;
            unsafe {
                let _ = SetFocus(Some(self.src));
            }
        } else if f.over(w - 122., h - 74., 102., 32.) {
            let dst = get(self.dst);
            if !dst.is_empty() {
                clipboard::write_text(f.hwnd, &dst)?;
                self.status = "已复制".into();
            }
        }
        Ok(())
    }
    fn dispatch(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Result<Option<LRESULT>> {
        unsafe {
            match msg {
                WM_APP => {
                    self.src = edit(hwnd, false)?;
                    self.dst = edit(hwnd, true)?;
                    self.update_size(hwnd)?;
                    SetTimer(Some(hwnd), 1, 125, None);
                }
                WM_NCCALCSIZE | WM_ERASEBKGND => return Ok(Some(LRESULT(0))),
                WM_NCHITTEST => {
                    let p = windows_ui::coordinates(lp);
                    let r = desktop::bounds(hwnd);
                    let hit = match (p.x >= r.right - 7, p.y >= r.bottom - 7) {
                        (true, true) => HTBOTTOMRIGHT,
                        (true, false) => HTRIGHT,
                        (false, true) => HTBOTTOM,
                        _ => HTCLIENT,
                    };
                    return Ok(Some(LRESULT(hit as isize)));
                }
                WM_SIZING if lp.0 != 0 => {
                    let r = &mut *(lp.0 as *mut RECT);
                    r.right = r.right.max(r.left + (460. * self.scale) as i32);
                    r.bottom = r.bottom.max(r.top + (320. * self.scale) as i32);
                    return Ok(Some(LRESULT(1)));
                }
                WM_EXITSIZEMOVE => {
                    let r = desktop::bounds(hwnd);
                    for (key, value) in [
                        ("Left", r.left),
                        ("Top", r.top),
                        ("Width", r.right - r.left),
                        ("Height", r.bottom - r.top),
                    ] {
                        prefs::set(&format!("Translate.{key}"), value as f32 / self.scale)?;
                    }
                }
                WM_SIZE | WM_DPICHANGED => self.update_size(hwnd)?,
                WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                    let dc = HDC(wp.0 as *mut _);
                    let bg = COLORREF(if lp.0 == self.dst.0 as isize {
                        theme::bgr(t().well)
                    } else {
                        theme::bgr(t().card)
                    });
                    SetBkColor(dc, bg);
                    SetTextColor(dc, COLORREF(theme::bgr(t().text)));
                    SetDCBrushColor(dc, bg);
                    return Ok(Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize)));
                }
                WM_PRINTCLIENT => {
                    self.paint(HDC(wp.0 as *mut _))?;
                    return Ok(Some(LRESULT(0)));
                }
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    let result = self.paint(dc);
                    let _ = EndPaint(hwnd, &paint);
                    result?;
                    return Ok(Some(LRESULT(0)));
                }
                WM_LBUTTONDOWN => {
                    let p = windows_ui::coordinates(lp);
                    self.frame.x = p.x as f32 / self.scale;
                    self.frame.y = p.y as f32 / self.scale;
                    self.click()?;
                }
                WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                    if lp.0 == self.src.0 as isize {
                        self.working = None;
                        self.status.clear();
                    }
                }
                RUN => self.start()?,
                WM_TIMER => {
                    let Some(result) = self.working.as_ref().and_then(|w| w.result.try_recv().ok())
                    else {
                        return Ok(Some(LRESULT(0)));
                    };
                    self.working = None;
                    match result {
                        Ok(out) => {
                            set(self.dst, &out.text)?;
                            self.status = "翻译完成".into();
                        }
                        Err(e) => {
                            set(self.dst, &e)?;
                            self.status = "翻译失败".into();
                        }
                    }
                }
                WM_NCDESTROY => {
                    WINDOW.set(HWND::default());
                    return Ok(None);
                }
                _ => return Ok(None),
            }
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        Ok(Some(LRESULT(0)))
    }
}
fn ensure(owner: HWND) -> Result<HWND> {
    unsafe {
        let mut hwnd = WINDOW.get();
        if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
            let mut state = Editor::default();
            state.from = language(FROM);
            state.to = language(TO);
            hwnd = windows_ui::native(
                "OneBox · 翻译",
                WS_EX_TOOLWINDOW,
                WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
                move |hwnd, msg, wp, lp| match state.dispatch(hwnd, msg, wp, lp) {
                    Ok(r) => r,
                    Err(e) => {
                        if msg == WM_APP {
                            windows_ui::close(hwnd);
                        } else {
                            MessageBoxW(
                                Some(hwnd),
                                &HSTRING::from(e.message()),
                                w!("翻译"),
                                MB_ICONWARNING,
                            );
                        }
                        Some(LRESULT(0))
                    }
                },
            )?;
            WINDOW.set(hwnd);
            let area = desktop::monitor(owner).rcWork;
            let scale = GetDpiForWindow(owner).max(96) as f32 / 96.;
            let dim = |key: &str, default: f32| {
                (prefs::number::<f32>(key)
                    .filter(|v| v.is_finite())
                    .unwrap_or(default)
                    * scale)
                    .round() as i32
            };
            let (aw, ah) = (area.right - area.left, area.bottom - area.top);
            let w = dim("Translate.Width", 720.)
                .clamp((460. * scale) as i32, aw.max((460. * scale) as i32));
            let h = dim("Translate.Height", 520.)
                .clamp((320. * scale) as i32, ah.max((320. * scale) as i32));
            let x = dim("Translate.Left", (area.left + (aw - w) / 2) as f32 / scale)
                .clamp(area.left, (area.right - w).max(area.left));
            let y = dim("Translate.Top", (area.top + (ah - h) / 2) as f32 / scale)
                .clamp(area.top, (area.bottom - h).max(area.top));
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast(),
                4,
            );
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )?;
            SendMessageW(hwnd, WM_APP, None, None);
        }
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(Error::from(E_FAIL));
        }
        Ok(hwnd)
    }
}
pub fn preview(owner: HWND, dir: &std::path::Path) -> Result<()> {
    let hwnd = ensure(owner)?;
    let result = (|| unsafe {
        let a = GetDlgItem(Some(hwnd), 101)?;
        let b = GetDlgItem(Some(hwnd), 102)?;
        let text = "OneBox\nTranslate text and images.";
        set(a, text)?;
        set(b, "OneBox\n翻译文本和图片。")?;
        if hwnd != ensure(owner)?
            || get(a) != text.replace('\n', "\r\n")
            || get(b) != "OneBox\r\n翻译文本和图片。"
        {
            return Err(Error::new(E_FAIL, "翻译编辑框读写失败"));
        }
        Canvas::print_window(hwnd, &dir.join("translation.bmp"))
    })();
    windows_ui::close(hwnd);
    result
}
pub fn open(owner: HWND, initial: Option<String>) -> Result<()> {
    let hwnd = ensure(owner)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let src = GetDlgItem(Some(hwnd), 101)?;
        let _ = SetFocus(Some(src));
        if let Some(text) = initial {
            set(src, &text)?;
            PostMessageW(Some(hwnd), RUN, WPARAM(0), LPARAM(0))?;
        }
    }
    Ok(())
}
