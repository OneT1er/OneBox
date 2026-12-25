//! Modeless translation editor. Native EDIT children keep IME, range
//! selection, undo and clipboard shortcuts. The shell uses the panel theme.
use crate::theme::{self, t};
use crate::{
    clipboard,
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    prefs,
    translate::{Client, Outcome, Source},
    ui,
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
            Controls::WM_MOUSELEAVE,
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
/// Everything clickable below the title bar, laid out for one window size.
/// Painting and hit testing read the same rectangles.
struct Layout {
    settings: Rect,
    from: Rect,
    swap: Rect,
    to: Rect,
    source: Rect,
    result: Rect,
    clear: Rect,
    run: Rect,
    copy: Rect,
}
impl Layout {
    fn new(w: f32, h: f32) -> Self {
        let half = (w - 44.) * 0.5;
        let (right, foot) = (28. + half, h - 80.);
        Self {
            settings: rect(w - 68., 4., 32., 32.),
            from: rect(16., 44., 130., 32.),
            swap: rect(154., 44., 32., 32.),
            to: rect(194., 44., 130., 32.),
            source: rect(16., 88., half, h - 124.),
            result: rect(right, 88., half, h - 124.),
            clear: rect(16. + half - 172., foot + 6., 32., 32.),
            run: rect(16. + half - 132., foot + 6., 120., 32.),
            copy: rect(right + half - 104., foot + 6., 92., 32.),
        }
    }
    /// The native edit control inside a pane, above its footer row.
    fn edit(pane: Rect) -> Rect {
        rect(
            pane.left + 12.,
            pane.top + 12.,
            (ui::width(pane) - 24.).max(60.),
            (ui::height(pane) - 68.).max(40.),
        )
    }
}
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
    failed: bool,
    /// The theme the edit controls were last painted with.
    theme: &'static str,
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
            let panes = Layout::new(self.frame.width, self.frame.height);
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
            for (control, pane) in [(self.src, panes.source), (self.dst, panes.result)] {
                if control.is_invalid() {
                    continue;
                }
                SendMessageW(
                    control,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
                let r = Layout::edit(pane);
                MoveWindow(
                    control,
                    px(r.left),
                    px(r.top),
                    px(ui::width(r)),
                    px(ui::height(r)),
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
        let at = Layout::new(f.width, f.height);
        // This window is opaque: paint the corners outside the rounded ground.
        c.fill(rect(0., 0., f.width, f.height), 0., t().border);
        f.header(c, "Translate", "翻译");
        ui::icon_button(c, at.settings, "Settings", t().soft, f.on(at.settings));
        self.draw_languages(c, &at);
        self.draw_source(c, &at, count);
        self.draw_result(c, &at);
        c.text(
            "由百度翻译提供 · Ctrl+Shift+T 翻译剪贴板 · Tab 切换 · Esc 关闭",
            rect(16., f.height - 34., f.width - 32., 32.),
            Hint,
            Center,
            t().faint,
        );
    }
    fn draw_languages(&self, c: &Canvas, at: &Layout) {
        let f = self.frame;
        for (r, id) in [(at.from, self.from), (at.to, self.to)] {
            ui::field(c, r, LANGS[id].1, "", f.on(r));
            c.symbol(
                "ChevronDown",
                rect(r.right - 24., r.top + 10., 12., 12.),
                t().soft,
            );
        }
        // Automatic detection has no language to swap into the target.
        let (r, ready) = (at.swap, self.from != 0);
        if ready && f.on(r) {
            c.fill(r, t().control_radius, t().hover);
        }
        let tint = if ready { t().text } else { t().disabled };
        c.text("⇄", r, Heading, Center, tint);
    }
    fn draw_source(&self, c: &Canvas, at: &Layout, count: i32) {
        let (f, r) = (self.frame, at.source);
        ui::card(c, r);
        let foot = r.bottom - 44.;
        // The clear button appears only once there is something to clear.
        let end = if count > 0 {
            at.clear.left
        } else {
            at.run.left
        };
        ui::divider(c, r.left + 12., foot, ui::width(r) - 24.);
        c.text(
            &if count == 0 {
                "输入或粘贴原文".to_owned()
            } else {
                format!("{count} 字")
            },
            rect(r.left + 12., foot, (end - r.left - 16.).max(28.), 44.),
            Small,
            Left,
            t().soft,
        );
        if count > 0 {
            ui::icon_button(c, at.clear, "Close", t().soft, f.on(at.clear));
        }
        f.button(c, at.run, "翻译 Ctrl+Enter", true);
    }
    fn draw_result(&self, c: &Canvas, at: &Layout) {
        let (f, r) = (self.frame, at.result);
        ui::outlined(c, r, t().card_radius, t().well, t().border);
        let foot = r.bottom - 44.;
        ui::divider(c, r.left + 12., foot, ui::width(r) - 24.);
        c.text(
            if self.status.is_empty() {
                "译文会显示在这里"
            } else {
                &self.status
            },
            rect(
                r.left + 12.,
                foot,
                (at.copy.left - r.left - 20.).max(45.),
                44.,
            ),
            Small,
            Left,
            if self.failed { t().danger } else { t().soft },
        );
        f.button(c, at.copy, "复制译文", false);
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
    fn say(&mut self, status: &str) {
        self.failed = false;
        self.status = status.into();
    }
    fn start(&mut self) -> Result<()> {
        let text = get(self.src);
        if text.trim().is_empty() {
            self.say("请先输入原文");
            unsafe {
                let _ = SetFocus(Some(self.src));
            }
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
        self.say("翻译中…");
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
            self.say("");
        }
        Ok(())
    }
    fn click(&mut self) -> Result<()> {
        let f = self.frame;
        let at = Layout::new(f.width, f.height);
        if f.over(f.width - 36., 4., 32., 32.) {
            windows_ui::close(f.hwnd);
        } else if f.on(at.settings) {
            if crate::settings::translation(f.hwnd)? {
                self.from = language(FROM);
                self.to = language(TO);
                self.say("已保存设置");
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
        } else if f.on(at.from) {
            self.pick(true)?;
        } else if f.on(at.to) {
            self.pick(false)?;
        } else if f.on(at.swap) && self.from != 0 {
            std::mem::swap(&mut self.from, &mut self.to);
            prefs::set(FROM, LANGS[self.from].0)?;
            prefs::set(TO, LANGS[self.to].0)?;
            self.working = None;
            self.say("");
            let translated = get(self.dst);
            if !translated.is_empty() {
                set(self.dst, &get(self.src))?;
                set(self.src, &translated)?;
            }
        } else if f.on(at.run) {
            self.start()?
        } else if f.on(at.clear) {
            self.working = None;
            self.say("");
            set(self.src, "")?;
            set(self.dst, "")?;
            unsafe {
                let _ = SetFocus(Some(self.src));
            }
        } else if f.on(at.copy) {
            let dst = get(self.dst);
            if !dst.is_empty() {
                clipboard::write_text(f.hwnd, &dst)?;
                self.say("已复制");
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
                    self.theme = t().id;
                    (self.frame.x, self.frame.y) = (-1., -1.);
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
                WM_MOUSELEAVE => (self.frame.x, self.frame.y) = (-1., -1.),
                WM_LBUTTONDOWN | WM_MOUSEMOVE => {
                    if self.frame.x < 0. {
                        // One WM_MOUSELEAVE, so hover states do not stick.
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            hwndTrack: hwnd,
                            dwFlags: TME_LEAVE,
                            ..Default::default()
                        };
                        let _ = TrackMouseEvent(&mut track);
                    }
                    let p = windows_ui::coordinates(lp);
                    self.frame.x = p.x as f32 / self.scale;
                    self.frame.y = p.y as f32 / self.scale;
                    if msg == WM_LBUTTONDOWN {
                        self.click()?;
                    }
                }
                WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                    if lp.0 == self.src.0 as isize {
                        self.working = None;
                        self.say("");
                    }
                }
                RUN => self.start()?,
                WM_TIMER => {
                    // The edit controls ask for their colors only when they
                    // repaint, so a new theme has to invalidate them too.
                    if self.theme != t().id {
                        self.theme = t().id;
                        for control in [self.src, self.dst] {
                            let _ = InvalidateRect(Some(control), None, true);
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    let Some(result) = self.working.as_ref().and_then(|w| w.result.try_recv().ok())
                    else {
                        return Ok(Some(LRESULT(0)));
                    };
                    self.working = None;
                    match result {
                        Ok(out) => {
                            set(self.dst, &out.text)?;
                            self.say("翻译完成");
                        }
                        Err(e) => {
                            set(self.dst, &e)?;
                            self.say("翻译失败");
                            self.failed = true;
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
