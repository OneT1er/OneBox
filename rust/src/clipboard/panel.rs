use super::*;
use crate::theme::{self, t};
use crate::{
    desktop,
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    ui,
    windows_ui::{self, Frame},
};
use std::{cell::Cell, collections::HashMap};
use windows::{
    Win32::{
        Graphics::{Direct2D::ID2D1Bitmap, Dwm::*},
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
        },
    },
    core::HSTRING,
};

const SIZE_DIP: (f32, f32) = (360., 560.);
const SHOWN: usize = 7;
const STEP: f32 = 61.;
const FILTERS: [&str; 3] = ["全部", "文本", "图片"];
// Shared by painting and hit testing.
fn search_box() -> Rect {
    rect(12., 42., 172., 32.)
}
fn filter_box() -> Rect {
    rect(192., 42., 156., 32.)
}
fn clear_box() -> Rect {
    rect(284., 521., 64., 30.)
}
fn row_box(i: usize) -> Rect {
    rect(12., 82. + i as f32 * STEP, 336., 57.)
}
fn delete_box(row: Rect) -> Rect {
    rect(row.right - 36., row.top + 4., 28., 28.)
}
/// The one action offered when the list is empty.
fn empty_action() -> Rect {
    rect(125., 292., 110., 30.)
}
thread_local! {static WINDOW:Cell<HWND>=Cell::new(HWND::default());}

unsafe extern "system" fn keys(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_KEYDOWN
            && matches!(
                VIRTUAL_KEY(wp.0 as u16),
                VK_DOWN | VK_UP | VK_RETURN | VK_ESCAPE
            )
            && let Ok(parent) = GetParent(hwnd)
        {
            let _ = PostMessageW(Some(parent), msg, wp, lp);
            return LRESULT(0);
        }
        if msg == WM_CHAR && matches!(wp.0, 13 | 27) {
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
#[derive(Default)]
struct List {
    filter: usize,
    query: String,
    selected: usize,
    first: usize,
    rows: Vec<Entry>,
}
impl List {
    fn update(&mut self, items: &[Entry]) {
        self.rows = items
            .iter()
            .filter(|item| match item {
                Entry::Image(_) => self.filter != 1 && self.query.is_empty(),
                Entry::Text(s) => {
                    self.filter != 2
                        && (self.query.is_empty() || s.to_lowercase().contains(&self.query))
                }
            })
            .cloned()
            .collect();
        self.first = self.first.min(self.rows.len().saturating_sub(SHOWN));
        self.select(self.selected);
    }
    fn select(&mut self, i: usize) {
        self.selected = i.min(self.rows.len().saturating_sub(1));
        self.first = self
            .first
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(SHOWN));
    }
    fn index(&self, f: Frame) -> Option<usize> {
        let list = row_box(0);
        if !f.over(list.left, list.top, ui::width(list), SHOWN as f32 * STEP) {
            return None;
        }
        let n = self.first + ((f.y - list.top) / STEP) as usize;
        (n < self.rows.len()).then_some(n)
    }
}
struct Panel {
    data: Arc<Mutex<History>>,
    frame: Frame,
    search: HWND,
    font: HFONT,
    list: List,
    canvas: Canvas,
    scale: f32,
    size: SIZE,
    images: HashMap<PathBuf, Option<ID2D1Bitmap>>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.font.into());
            }
        }
        WINDOW.set(HWND::default());
    }
}
impl Panel {
    fn update(&mut self) {
        self.list.update(&self.data.lock().unwrap().items);
    }
    fn activate(&mut self, i: usize, remove: bool) -> Result<()> {
        let Some(entry) = self.list.rows.get(i) else {
            return Ok(());
        };
        if remove {
            let mut data = self.data.lock().unwrap();
            let mut next = data.items.clone();
            next.retain(|e| e != entry);
            data.replace(next)?;
            self.list.update(&data.items);
        } else {
            match entry {
                Entry::Text(value) => write_text(self.frame.hwnd, value)?,
                Entry::Image(path) => write_png(self.frame.hwnd, &History::image(path)?)?,
            }
            windows_ui::close(self.frame.hwnd);
        }
        Ok(())
    }
    fn empty(&self) -> bool {
        self.data.lock().unwrap().items.is_empty()
    }
    fn show(&mut self, filter: usize) {
        self.list.filter = filter;
        self.list.selected = 0;
        self.update();
    }
    /// Leave an empty list: drop the filters, or close when nothing is saved.
    fn reset(&mut self) -> Result<()> {
        if self.empty() {
            windows_ui::close(self.frame.hwnd);
            return Ok(());
        }
        self.show(0);
        // EN_CHANGE arrives while this handler is borrowed, so set both.
        self.list.query.clear();
        self.update();
        unsafe { SetWindowTextW(self.search, w!("")) }
    }
    fn click(&mut self, right: bool) -> Result<()> {
        let f = self.frame;
        if let Some(i) = self.list.index(f) {
            let row = row_box(i - self.list.first);
            self.activate(i, right || f.on(delete_box(row)))?
        } else if !right {
            if f.over(324., 4., 32., 32.) {
                windows_ui::close(f.hwnd);
            } else if f.y < 40. {
                unsafe {
                    SendMessageW(
                        f.hwnd,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(LPARAM(0)),
                    );
                }
            } else if let Some(i) = ui::segments(filter_box(), FILTERS.len())
                .into_iter()
                .position(|cell| f.on(cell))
            {
                self.show(i);
            } else if self.list.rows.is_empty() && f.on(empty_action()) {
                self.reset()?;
            } else if f.on(clear_box())
                && !self.empty()
                && unsafe {
                    MessageBoxW(
                        Some(f.hwnd),
                        w!("确定清空全部剪贴板历史？"),
                        w!("OneBox"),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                    )
                } == IDYES
            {
                self.data.lock().unwrap().replace(vec![])?;
                self.images.clear();
                self.update();
            }
        }
        Ok(())
    }
    fn paint(&mut self, dc: HDC) -> Result<()> {
        self.canvas.begin(self.size, self.scale)?;
        // This window is opaque: paint the corners outside the rounded ground.
        let whole = rect(0., 0., SIZE_DIP.0, SIZE_DIP.1);
        self.canvas.fill(whole, 0., t().border);
        self.frame.header(&self.canvas, "Clipboard", "剪贴板历史");
        self.draw_filters();
        if self.list.rows.is_empty() {
            self.draw_empty();
        } else {
            self.draw_rows();
        }
        self.draw_footer();
        self.canvas.blit(dc)
    }
    fn draw_filters(&self) {
        let (c, f) = (&self.canvas, self.frame);
        let r = search_box();
        let edge = if f.on(r) { t().primary } else { t().outline };
        ui::outlined(c, r, t().control_radius, t().well, edge);
        c.text(
            "\u{e721}",
            rect(r.left + 4., r.top, 22., 32.),
            Icon,
            Center,
            t().soft,
        );
        let r = filter_box();
        let over = ui::segments(r, FILTERS.len())
            .into_iter()
            .position(|cell| f.on(cell));
        ui::segmented(c, r, &FILTERS, Some(self.list.filter), over);
    }
    fn draw_empty(&self) {
        let (title, hint, action) = if self.empty() {
            ("还没有记录", "复制文本或图片后会出现在这里", "关闭")
        } else {
            ("没有匹配的记录", "换个关键词，或查看全部记录", "查看全部")
        };
        let c = &self.canvas;
        c.symbol("Clipboard", rect(166., 196., 28., 28.), t().faint);
        c.text(title, rect(12., 234., 336., 24.), Heading, Center, t().text);
        c.text(hint, rect(12., 258., 336., 22.), Small, Center, t().soft);
        self.frame.button(c, empty_action(), action, false);
    }
    fn draw_rows(&mut self) {
        let (c, f, list) = (&self.canvas, self.frame, &self.list);
        for (i, row) in list.rows.iter().enumerate().skip(list.first).take(SHOWN) {
            let r = row_box(i - list.first);
            let hovered = f.on(r);
            let edge = if list.selected == i {
                t().primary
            } else if t().dark {
                t().card
            } else {
                t().border
            };
            let ground = if hovered { t().hover } else { t().card };
            ui::outlined(c, r, t().control_radius, ground, edge);
            if hovered || list.selected == i {
                let r = delete_box(r);
                let over = f.on(r);
                if over {
                    c.fill(r, t().control_radius, t().danger_surface);
                }
                let tint = if over { t().danger } else { t().faint };
                c.symbol("Delete", ui::centered(r, 13., 13.), tint);
            }
            let (x, y) = (r.left + 12., r.top);
            match row {
                Entry::Text(s) => {
                    let text = s
                        .chars()
                        .take(110)
                        .collect::<String>()
                        .replace(['\r', '\n'], " ");
                    c.text(&text, rect(x, y + 5., 284., 31.), Paragraph, Left, t().text);
                    c.text(
                        &format!("{} 字", s.chars().count()),
                        rect(x, y + 35., 284., 17.),
                        Small,
                        Left,
                        t().soft,
                    );
                }
                Entry::Image(path) => {
                    let image = self
                        .images
                        .entry(path.clone())
                        .or_insert_with(|| c.bitmap(&History::image(path).ok()?, 144).ok());
                    let r = rect(x, y + 6., 72., 44.);
                    c.fill(r, t().control_radius, t().well);
                    if let Some(bitmap) = image {
                        c.picture(bitmap, r, 1., (0., 0.));
                    }
                    let x = x + 84.;
                    c.text("图片", rect(x, y + 7., 196., 22.), Heading, Left, t().text);
                    let hint = "单击复制图片";
                    c.text(hint, rect(x, y + 28., 196., 20.), Small, Left, t().soft);
                }
            }
        }
        let track = rect(351., row_box(0).top, 4., SHOWN as f32 * STEP - 4.);
        ui::scrollbar(
            c,
            track,
            list.first as f32 * STEP,
            list.rows.len() as f32 * STEP - 4.,
        );
    }
    fn draw_footer(&self) {
        let c = &self.canvas;
        ui::divider(c, 1., 514., SIZE_DIP.0 - 2.);
        c.text(
            "↑↓ 选择 · Enter 复制 · 右键删除 · Esc 关闭",
            rect(12., 514., 268., 44.),
            Hint,
            Left,
            t().soft,
        );
        if !self.empty() {
            let r = clear_box();
            ui::button(c, r, "清空", ui::Kind::Danger, self.frame.on(r));
        }
    }

    fn dispatch(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Result<Option<LRESULT>> {
        self.frame.hwnd = hwnd;
        unsafe {
            match msg {
                WM_APP => {
                    let px = |v: f32| (v * self.scale).round() as i32;
                    self.search = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        w!("EDIT"),
                        None,
                        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                        px(38.),
                        px(49.),
                        px(140.),
                        px(20.),
                        Some(hwnd),
                        None,
                        None,
                        None,
                    )?;
                    self.font = CreateFontW(
                        -px(13.),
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
                    );
                    SendMessageW(
                        self.search,
                        WM_SETFONT,
                        Some(WPARAM(self.font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                    SetWindowSubclass(self.search, Some(keys), 1, 0).ok()?;
                    self.update();
                }
                WM_CTLCOLOREDIT => {
                    let dc = HDC(wp.0 as *mut _);
                    SetTextColor(dc, COLORREF(theme::bgr(t().text)));
                    SetBkColor(dc, COLORREF(theme::bgr(t().well)));
                    SetDCBrushColor(dc, COLORREF(theme::bgr(t().well)));
                    return Ok(Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize)));
                }
                WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                    let mut buf = vec![0u16; GetWindowTextLengthW(self.search) as usize + 1];
                    let n = GetWindowTextW(self.search, &mut buf);
                    self.list.query = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
                    self.list.selected = 0;
                    self.update();
                }
                WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                    VK_DOWN => self.list.select(self.list.selected + 1),
                    VK_UP => self.list.select(self.list.selected.saturating_sub(1)),
                    VK_RETURN => self.activate(self.list.selected, false)?,
                    VK_ESCAPE => windows_ui::close(hwnd),
                    _ => return Ok(None),
                },
                WM_MOUSEWHEEL => {
                    let delta = (wp.0 >> 16) as i16;
                    self.list.select(
                        self.list
                            .selected
                            .saturating_add_signed(-2 * delta.signum() as isize),
                    );
                }
                // Sent by `redraw_all` after a theme change. The search box
                // asks for its colors again when it repaints.
                WM_TIMER => {
                    let _ = InvalidateRect(Some(self.search), None, true);
                }
                WM_MOUSELEAVE => (self.frame.x, self.frame.y) = (-1., -1.),
                WM_LBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEMOVE => {
                    if self.frame.x < 0. {
                        track_leave(hwnd);
                    }
                    let p = windows_ui::coordinates(lp);
                    self.frame.x = p.x as f32 / self.scale;
                    self.frame.y = p.y as f32 / self.scale;
                    if msg != WM_MOUSEMOVE {
                        self.click(msg == WM_RBUTTONUP)?
                    }
                }
                WM_PRINTCLIENT => {
                    self.paint(HDC(wp.0 as *mut _))?;
                    return Ok(Some(LRESULT(0)));
                }
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut ps);
                    let result = self.paint(dc);
                    let _ = EndPaint(hwnd, &ps);
                    result?;
                    return Ok(Some(LRESULT(0)));
                }
                WM_ERASEBKGND => return Ok(Some(LRESULT(1))),
                _ => return Ok(None),
            }
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        Ok(Some(LRESULT(0)))
    }
}
/// Ask Windows for one WM_MOUSELEAVE so hover states do not stick.
fn track_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        hwndTrack: hwnd,
        dwFlags: TME_LEAVE,
        ..Default::default()
    };
    unsafe {
        let _ = TrackMouseEvent(&mut track);
    }
}
fn position(work: RECT, size: SIZE, cursor: Option<POINT>) -> POINT {
    let point = cursor.map_or(
        POINT {
            x: (work.left + work.right - size.cx) / 2,
            y: (work.top + work.bottom - size.cy) / 2,
        },
        |p| POINT {
            x: p.x + 8,
            y: p.y + 8,
        },
    );
    POINT {
        x: point
            .x
            .clamp(work.left, (work.right - size.cx).max(work.left)),
        y: point
            .y
            .clamp(work.top, (work.bottom - size.cy).max(work.top)),
    }
}
fn create(owner: HWND, data: Arc<Mutex<History>>, at_cursor: bool) -> Result<HWND> {
    unsafe {
        let old = WINDOW.get();
        if !old.is_invalid() && IsWindow(Some(old)).as_bool() {
            windows_ui::close(old);
        }
        let mut work = desktop::monitor(owner).rcWork;
        let mut cursor = POINT::default();
        if at_cursor {
            GetCursorPos(&mut cursor)?;
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
                &mut info,
            )
            .as_bool()
            {
                work = info.rcWork
            }
        }
        let scale = (GetDpiForWindow(owner).max(96) as f32 / 96.)
            .min((work.bottom - work.top) as f32 / SIZE_DIP.1)
            .max(0.5);
        let size = SIZE {
            cx: (SIZE_DIP.0 * scale) as i32,
            cy: (SIZE_DIP.1 * scale) as i32,
        };
        let p = position(work, size, at_cursor.then_some(cursor));
        let mut state = Panel {
            data,
            frame: Frame {
                width: SIZE_DIP.0,
                height: SIZE_DIP.1,
                x: -1.,
                y: -1.,
                ..Default::default()
            },
            search: HWND::default(),
            font: HFONT::default(),
            list: List::default(),
            canvas: Canvas::new(size)?,
            scale,
            size,
            images: HashMap::new(),
        };
        let hwnd = windows_ui::native(
            "剪贴板历史",
            WS_EX_TOOLWINDOW,
            WS_POPUP | WS_CLIPCHILDREN,
            move |hwnd, msg, wp, lp| match state.dispatch(hwnd, msg, wp, lp) {
                Ok(value) => value,
                Err(e) => {
                    if msg == WM_APP {
                        windows_ui::close(hwnd);
                    } else {
                        MessageBoxW(
                            Some(hwnd),
                            &HSTRING::from(e.message()),
                            w!("剪贴板历史"),
                            MB_ICONWARNING,
                        );
                    }
                    Some(LRESULT(0))
                }
            },
        )?;
        WINDOW.set(hwnd);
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
            p.x,
            p.y,
            size.cx,
            size.cy,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        SendMessageW(hwnd, WM_APP, None, None);
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(Error::from(E_FAIL));
        }
        Ok(hwnd)
    }
}
pub(super) fn open(owner: HWND, data: Arc<Mutex<History>>, at_cursor: bool) -> Result<()> {
    let hwnd = create(owner, data, at_cursor)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(GetWindow(hwnd, GW_CHILD)?));
    }
    Ok(())
}
pub(super) fn preview(owner: HWND, dir: &Path) -> Result<()> {
    let mut history = History {
        dir: dir.into(),
        items: vec![
            Entry::Text("OneBox 剪贴板历史".into()),
            Entry::Text("测试文本 · 只读预览".into()),
        ],
    };
    let file = dir.join("sample.bin");
    storage::atomic_write(
        &file,
        &storage::protect(&fs::read(dir.join("chart.bmp"))?, ENTROPY)?,
    )?;
    history.items.insert(1, Entry::Image(file));
    let hwnd = create(owner, Arc::new(Mutex::new(history)), false)?;
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_DOWN.0 as usize)), None);
    }
    let result = Canvas::print_window(hwnd, &dir.join("clipboard.bmp"));
    windows_ui::close(hwnd);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_scroll_and_identity() {
        let mut items: Vec<_> = (0..20).map(|i| Entry::Text(format!("Abc {i}"))).collect();
        items.insert(1, Entry::Image("fake.png".into()));
        let mut list = List::default();
        list.update(&items);
        list.select(20);
        assert_eq!(list.first, 14);
        list.query = "abc 12".to_owned();
        list.update(&items);
        assert_eq!(list.rows, [Entry::Text("Abc 12".into())]);
        assert_eq!(list.first, 0);
        assert_eq!(list.selected, 0);
        list.filter = 2;
        list.update(&items);
        assert!(list.rows.is_empty());
        list.query.clear();
        list.update(&items);
        assert_eq!(list.rows, [items[1].clone()]);
    }
    #[test]
    fn cursor_window_clamps_on_secondary_monitor() {
        let p = position(
            RECT {
                left: -1280,
                top: 40,
                right: 0,
                bottom: 768,
            },
            SIZE { cx: 360, cy: 560 },
            Some(POINT { x: -30, y: 740 }),
        );
        assert_eq!(p, POINT { x: -360, y: 208 });
    }
}
