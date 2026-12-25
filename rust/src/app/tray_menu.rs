//! The tray uses a single transparent window for the menu and its flyout.
//! Keep the panel's native popup menus and their commands independent.
use super::{App, Command, Event};
use crate::{
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    machine, prefs,
    theme::{self, t},
    ui, windows_ui,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::Result,
};

const WIDTH: f32 = 240.;
const ROW: f32 = 32.;

struct Item {
    top: f32,
    label: &'static str,
    icon: &'static str,
    checked: Option<bool>,
    command: Command,
}

#[derive(Default)]
struct Menu {
    rows: Vec<Item>,
    rules: Vec<f32>,
    status: String,
    memory_hint: String,
    height: f32,
    hidden: Vec<String>,
    /// Index of the saved theme.
    theme: usize,
    current: Option<usize>,
    expanded: bool,
    /// Highlighted flyout row.
    device: Option<usize>,
    first: usize,
}

impl Menu {
    fn add(
        &mut self,
        label: &'static str,
        icon: &'static str,
        checked: Option<bool>,
        command: Command,
    ) {
        self.rows.push(Item {
            top: self.height,
            label,
            icon,
            checked,
            command,
        });
        self.height += ROW;
    }
    fn group(&mut self) {
        self.rules.push(self.height + 4.);
        self.height += 9.;
    }
    fn build(
        plan: &str,
        memory: Option<u32>,
        mem_enabled: bool,
        mic: bool,
        audio: Option<Vec<String>>,
        switches: [bool; 3],
    ) -> Self {
        let mut parts = Vec::new();
        if let Some(percent) = memory {
            parts.push(format!("内存 {percent}%"));
        }
        if !plan.is_empty() {
            parts.push(plan.to_owned());
        }
        let mut m = Self {
            height: if parts.is_empty() { 45. } else { 63. },
            status: parts.join(" · "),
            memory_hint: memory
                .map_or_else(|| "中键".into(), |percent| format!("{percent}% · 中键")),
            ..Default::default()
        };
        m.rules.push(m.height - 5.);
        m.add("显示窗口", "Window", None, Command::Show);
        if mic {
            m.add("OneMic…", "OneMic", None, Command::Studio);
        }
        m.group();
        m.add("开机自启", "", Some(switches[0]), Command::Startup);
        m.add("窗口置顶", "", Some(switches[1]), Command::Top);
        m.add("锁定位置", "", Some(switches[2]), Command::Lock);
        if let Some(devices) = audio {
            m.hidden = devices;
            m.add("显示已隐藏设备", "Eye", None, Command::Hidden);
        }
        m.group();
        if mem_enabled {
            m.add("内存清理", "MemoryClean", None, Command::Clean);
        }
        m.add("主题", "Dashboard", None, Command::Themes);
        m.add("设置…", "Settings", None, Command::Settings(0));
        m.add("检查更新…", "Refresh", None, Command::CheckUpdate);
        m.group();
        m.add("退出 OneBox", "Exit", None, Command::Exit);
        m.height += 5.;
        m
    }

    fn capacity(&self) -> usize {
        ((self.height - 10.) / ROW) as usize
    }
    /// Flyout rows of the current item, or `None` for a plain command.
    fn children(&self) -> Option<Vec<&str>> {
        match self.rows.get(self.current?)?.command {
            Command::Hidden => Some(self.hidden.iter().map(String::as_str).collect()),
            Command::Themes => Some(theme::CHOICES.iter().map(|c| c.1).collect()),
            _ => None,
        }
    }
    fn count(&self) -> usize {
        self.children().map_or(0, |rows| rows.len())
    }
    fn flyout(&self) -> Option<(f32, f32)> {
        let row = self.rows.get(self.current?)?;
        if !self.expanded || self.children().is_none() {
            return None;
        }
        let height = 10. + self.count().clamp(1, self.capacity()) as f32 * ROW;
        Some(((row.top - 5.).min(self.height - height), height))
    }
    fn selected(&self) -> Option<Command> {
        match &self.rows.get(self.current?)?.command {
            Command::Hidden => self
                .hidden
                .get(self.device?)
                .map(|name| Command::HideDevice(name.clone(), false)),
            Command::Themes => theme::CHOICES
                .get(self.device?)
                .map(|(value, _, _)| Command::Theme(value)),
            action => Some(action.clone()),
        }
    }
    fn move_selection(&mut self, key: VIRTUAL_KEY) {
        let count = if self.expanded {
            self.count()
        } else {
            self.rows.len()
        };
        if count == 0 {
            return;
        }
        let selection = if self.expanded {
            self.device
        } else {
            self.current
        };
        let index = match key {
            VK_UP => (selection.unwrap_or(0) + count - 1) % count,
            VK_DOWN => selection.map_or(0, |i| (i + 1) % count),
            VK_HOME => 0,
            VK_END => count - 1,
            _ => return,
        };
        if self.expanded {
            self.device = Some(index);
            self.first = self
                .first
                .clamp((index + 1).saturating_sub(self.capacity()), index);
        } else {
            self.current = Some(index);
        }
    }
    fn open_flyout(&mut self) {
        if self.children().is_some() {
            self.expanded = true;
            self.first = 0;
            self.device = (self.count() > 0).then_some(0);
        }
    }
    fn hover(&mut self, layout: &Layout, x: f32, y: f32) -> bool {
        self.device = None;
        if let Some((top, h)) = self.flyout()
            && (layout.child..layout.child + layout.width).contains(&x)
            && (top..top + h).contains(&y)
        {
            if (top + 5. ..top + h - 5.).contains(&y) {
                let i = self.first + ((y - top - 5.) / ROW) as usize;
                self.device = (i < self.count()).then_some(i);
            }
            return true;
        }
        if !(layout.main..layout.main + WIDTH).contains(&x) || !(0. ..self.height).contains(&y) {
            self.current = None;
            self.expanded = false;
            return false;
        }
        let next = self
            .rows
            .iter()
            .position(|row| (row.top..row.top + ROW).contains(&y));
        if next != self.current {
            self.first = 0;
        }
        self.current = next;
        self.expanded = self.children().is_some();
        true
    }
}

struct Layout {
    main: f32,
    child: f32,
    width: f32,
    scale: f32,
    origin: POINT,
    size: SIZE,
}
impl Layout {
    fn at(menu: &Menu, cursor: POINT, work: RECT, dpi: f32) -> Self {
        let width = menu
            .hidden
            .iter()
            .map(|s| crate::desktop::menu::text_width(s) + 54.)
            .fold(200., f32::max)
            .min(380.);
        let total = WIDTH + width;
        let scale = dpi
            .min((work.bottom - work.top) as f32 / menu.height)
            .min((work.right - work.left) as f32 / total);
        let size = SIZE {
            cx: (total * scale).round() as i32,
            cy: (menu.height * scale).round() as i32,
        };
        let left = cursor.x >= (work.left + work.right) / 2;
        let x = if left { cursor.x - size.cx } else { cursor.x };
        let y = if cursor.y + size.cy <= work.bottom {
            cursor.y
        } else {
            cursor.y - size.cy
        };
        Self {
            main: if left { width } else { 0. },
            child: if left { 0. } else { WIDTH },
            width,
            scale,
            size,
            origin: POINT {
                x: x.clamp(work.left, work.right - size.cx),
                y: y.clamp(work.top, work.bottom - size.cy),
            },
        }
    }
}

fn surface(c: &Canvas, r: Rect) {
    ui::outlined(c, r, t().card_radius, t().card, t().outline);
}
fn highlight(c: &Canvas, x: f32, y: f32, w: f32) {
    c.fill(rect(x + 5., y, w - 10., ROW), t().control_radius, t().hover);
}
fn paint(c: &Canvas, m: &Menu, l: &Layout) {
    let x = l.main;
    surface(c, rect(x, 0., WIDTH, m.height));
    c.symbol("Brand", rect(x + 15., 14., 16., 16.), t().primary);
    c.text(
        "OneBox",
        rect(x + 39., 10., 102., 24.),
        Brand,
        Left,
        t().text,
    );
    c.text(
        concat!("v", env!("CARGO_PKG_VERSION")),
        rect(x + 141., 10., 84., 24.),
        Small,
        Right,
        t().soft,
    );
    if !m.status.is_empty() {
        c.text(
            &m.status,
            rect(x + 39., 33., 186., 18.),
            Small,
            Left,
            t().soft,
        );
    }
    for top in &m.rules {
        ui::divider(c, x + 11., *top + 0.5, WIDTH - 22.);
    }
    for (i, item) in m.rows.iter().enumerate() {
        let y = item.top;
        if Some(i) == m.current {
            highlight(c, x, y, WIDTH);
        }
        let (tint, hint) = match item.command {
            Command::Show => (t().soft, "左键"),
            Command::Clean => (t().primary, m.memory_hint.as_str()),
            Command::Exit => (t().danger, ""),
            Command::Themes => (t().soft, theme::CHOICES[m.theme].1),
            _ => (t().soft, ""),
        };
        if let Some(on) = item.checked {
            ui::switch(c, x + WIDTH - 51., y + 16., on);
        } else {
            c.symbol(item.icon, rect(x + 15., y + 9., 14., 14.), tint);
        }
        c.text(
            item.label,
            rect(x + 39., y, 155., ROW),
            Label,
            Left,
            if tint == t().danger {
                t().danger
            } else {
                t().text
            },
        );
        let flyout = matches!(item.command, Command::Hidden | Command::Themes);
        if !hint.is_empty() {
            let w = if flyout { 82. } else { 100. };
            c.text(hint, rect(x + 125., y, w, ROW), Small, Right, t().faint);
        }
        if flyout {
            let a = x + WIDTH - 24.;
            c.line((a, y + 11.), (a + 5., y + 16.), 1.7, t().soft);
            c.line((a + 5., y + 16.), (a, y + 21.), 1.7, t().soft);
        }
    }
    if let Some((y, h)) = m.flyout()
        && let Some(rows) = m.children()
    {
        let x = l.child;
        surface(c, rect(x, y, l.width, h));
        if rows.is_empty() {
            c.text(
                "没有已隐藏的设备",
                rect(x + 39., y + 5., l.width - 54., ROW),
                Label,
                Left,
                t().faint,
            );
        }
        let themes = m
            .current
            .is_some_and(|i| matches!(m.rows[i].command, Command::Themes));
        for (idx, name) in rows.iter().enumerate().skip(m.first).take(m.capacity()) {
            let top = y + 5. + (idx - m.first) as f32 * ROW;
            if Some(idx) == m.device {
                highlight(c, x, top, l.width);
            }
            let checked = themes && idx == m.theme;
            if checked {
                ui::check(c, x + 16., top + 16., 11., t().accent_text);
            }
            c.text(
                name,
                rect(x + 39., top, l.width - 54., ROW),
                Label,
                Left,
                if checked { t().accent_text } else { t().text },
            );
        }
        ui::scrollbar(
            c,
            rect(x + l.width - 5., y + 5., 3., h - 10.),
            m.first as f32 * ROW,
            rows.len() as f32 * ROW,
        );
    }
}

pub(super) fn open(app: &App) -> Result<()> {
    let view = &app.view;
    let plan = view
        .plans
        .iter()
        .find(|p| view.power && p.active)
        .map_or("", |p| p.name.as_str());
    let memory = if view.mem {
        machine::memory().ok().or(view.memory).map(|m| m.percent)
    } else {
        None
    };
    let devices = view.audio.then(|| {
        app.outputs
            .iter()
            .filter(|d| prefs::hidden(&d.name))
            .map(|d| d.name.clone())
            .collect()
    });
    let mut m = Menu::build(
        plan,
        memory,
        view.mem,
        view.studio.is_some(),
        devices,
        [prefs::starts(), app.panel.topmost, app.panel.locked],
    );
    m.theme = super::theme_choice();
    let owner = app.hwnd;
    let tx = app.sender.clone();
    show(m, move |command| {
        let _ = tx.send(Event::Tray(command));
        unsafe {
            let _ = PostMessageW(Some(owner), WM_TIMER, WPARAM(1), LPARAM(0));
        }
    })
}

fn show(menu: Menu, run: impl Fn(Command) + 'static) -> Result<()> {
    let mut cursor = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dx, mut dy) = (96, 96);
    unsafe {
        GetCursorPos(&mut cursor)?;
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    let layout = Layout::at(&menu, cursor, info.rcWork, dx.max(96) as f32 / 96.);
    let hwnd = create_window(menu, layout, run)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        SetCapture(hwnd);
    }
    Ok(())
}

fn create_window(mut menu: Menu, layout: Layout, run: impl Fn(Command) + 'static) -> Result<HWND> {
    let mut canvas = Canvas::new(layout.size)?;
    let hwnd = windows_ui::create(
        "OneBox · 托盘菜单",
        WS_EX_TOPMOST,
        move |hwnd, msg, wp, lp| unsafe {
            let mut activate = false;
            let mut close = false;
            match msg {
                WM_APP => {}
                WM_KILLFOCUS | WM_CAPTURECHANGED | WM_CANCELMODE | WM_CLOSE => close = true,
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP => {
                    let p = windows_ui::coordinates(lp);
                    let prev = (menu.current, menu.device, menu.expanded);
                    let inside = menu.hover(
                        &layout,
                        p.x as f32 / layout.scale,
                        p.y as f32 / layout.scale,
                    );
                    if msg == WM_MOUSEMOVE && prev == (menu.current, menu.device, menu.expanded) {
                        return Some(LRESULT(0));
                    }
                    close = !inside && msg != WM_MOUSEMOVE;
                    activate = inside && matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP);
                }
                WM_MOUSEWHEEL if menu.expanded => {
                    let limit = menu.count().saturating_sub(menu.capacity());
                    if wp.0 >> 16 & 0x8000 != 0 {
                        menu.first = (menu.first + 1).min(limit);
                    } else {
                        menu.first = menu.first.saturating_sub(1);
                    }
                    menu.device = None;
                }
                WM_SETCURSOR => {
                    let _ = SetCursor(LoadCursorW(None, IDC_HAND).ok());
                    return Some(LRESULT(1));
                }
                WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                    VK_ESCAPE | VK_LEFT if menu.expanded => {
                        menu.expanded = false;
                        menu.device = None;
                    }
                    VK_ESCAPE => close = true,
                    VK_RIGHT => menu.open_flyout(),
                    VK_RETURN | VK_SPACE => activate = true,
                    key => menu.move_selection(key),
                },
                _ => return None,
            }
            if activate {
                if let Some(command) = menu.selected() {
                    windows_ui::close(hwnd);
                    run(command);
                    return Some(LRESULT(0));
                }
                if msg == WM_KEYDOWN {
                    menu.open_flyout();
                }
            }
            if close
                || canvas
                    .begin(layout.size, layout.scale)
                    .and_then(|_| {
                        paint(&canvas, &menu, &layout);
                        canvas.present(hwnd, layout.origin)
                    })
                    .is_err()
            {
                windows_ui::close(hwnd);
            }
            Some(LRESULT(0))
        },
    )?;
    unsafe {
        SendMessageW(hwnd, WM_APP, None, None);
        IsWindow(Some(hwnd)).ok()?;
    }
    Ok(hwnd)
}

fn example() -> Menu {
    Menu::build(
        "平衡",
        Some(38),
        true,
        true,
        Some(vec![
            "扬声器 (USB Audio)".into(),
            "耳机 (Realtek Audio)".into(),
        ]),
        [true, true, false],
    )
}
pub(crate) fn preview(dir: &std::path::Path) -> Result<()> {
    let mut menu = example();
    let mut layout = Layout::at(
        &menu,
        POINT { x: 1920, y: 1080 },
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        1.,
    );
    let mut canvas = Canvas::new(layout.size)?;
    menu.current = menu
        .rows
        .iter()
        .position(|r| matches!(r.command, Command::Hidden));
    menu.open_flyout();
    canvas.begin(layout.size, 1.)?;
    paint(&canvas, &menu, &layout);
    canvas.finish_bmp(&dir.join("tray-devices.bmp"))?;
    menu.expanded = false;
    menu.current = menu
        .rows
        .iter()
        .position(|r| matches!(r.command, Command::Settings(_)));
    layout.main = 0.;
    layout.size.cx = WIDTH as i32;
    canvas.begin(layout.size, 1.)?;
    paint(&canvas, &menu, &layout);
    canvas.finish_bmp(&dir.join("tray-menu.bmp"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Creates an offscreen Win32 tray menu on a Windows desktop"]
    fn tray_window_routes_input_without_changing_preferences() {
        let create = || {
            let m = example();
            let area = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            let l = Layout::at(&m, POINT { x: 1900, y: 1070 }, area, 1.5);
            let (sender, receiver) = std::sync::mpsc::channel();
            let hwnd = create_window(m, l, move |cmd| sender.send(cmd).unwrap()).unwrap();
            (hwnd, receiver)
        };
        unsafe {
            let (hwnd, rx) = create();
            for key in [VK_HOME, VK_DOWN, VK_DOWN, VK_RETURN] {
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(key.0 as usize)), None);
            }
            assert!(!IsWindow(Some(hwnd)).as_bool());
            assert!(matches!(rx.try_recv(), Ok(Command::Startup)));

            let (hwnd, rx) = create();
            let pointer = |msg, x: isize, y: isize| {
                let lp = LPARAM(((y * 3 / 2) << 16) | (x * 3 / 2));
                SendMessageW(hwnd, msg, None, Some(lp));
            };
            pointer(WM_MOUSEMOVE, 280, 245);
            pointer(WM_LBUTTONDOWN, 100, 280);
            pointer(WM_LBUTTONUP, 100, 280);
            assert!(!IsWindow(Some(hwnd)).as_bool());
            assert!(
                matches!(rx.try_recv(),Ok(Command::HideDevice(name,false)) if name=="耳机 (Realtek Audio)")
            );

            let (hwnd, rx) = create();
            SendMessageW(hwnd, WM_CANCELMODE, None, None);
            assert!(rx.try_recv().is_err());
            assert!(!IsWindow(Some(hwnd)).as_bool());
        }
    }
    #[test]
    fn matches_original_order_and_module_visibility() {
        let m = example();
        assert_eq!(m.status, "内存 38% · 平衡");
        assert_eq!(
            m.rows.iter().map(|row| row.label).collect::<Vec<_>>(),
            [
                "显示窗口",
                "OneMic…",
                "开机自启",
                "窗口置顶",
                "锁定位置",
                "显示已隐藏设备",
                "内存清理",
                "主题",
                "设置…",
                "检查更新…",
                "退出 OneBox"
            ]
        );
        let m = Menu::build("", None, false, false, None, [false; 3]);
        assert!(m.status.is_empty());
        assert_eq!(m.rows.len(), 8);
        assert_eq!(
            m.rows.iter().filter_map(|r| r.checked).collect::<Vec<_>>(),
            [false; 3]
        );
    }

    #[test]
    fn submenu_restores_the_hovered_device_and_disables_empty_rows() {
        let mut m = example();
        let l = Layout::at(
            &m,
            POINT { x: -20, y: 1080 },
            RECT {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1040,
            },
            1.5,
        );
        assert_eq!(l.origin.y + l.size.cy, 1040);
        assert_eq!(l.origin.x + l.size.cx, -20);
        assert!(m.hover(&l, l.main + 30., m.rows[5].top + 12.));
        let (y, _) = m.flyout().unwrap();
        assert!(m.hover(&l, l.child + 30., y + ROW + 12.));
        assert!(
            matches!(m.selected(),Some(Command::HideDevice(name,false)) if name=="耳机 (Realtek Audio)")
        );
        m.hidden.clear();
        assert!(m.hover(&l, l.child + 30., y + 12.));
        assert!(m.selected().is_none());
    }

    #[test]
    fn theme_flyout_lists_every_choice() {
        let mut m = example();
        m.current = m
            .rows
            .iter()
            .position(|r| matches!(r.command, Command::Themes));
        // The row itself only opens the flyout.
        assert!(m.selected().is_none());
        m.open_flyout();
        assert_eq!(m.count(), theme::CHOICES.len());
        m.move_selection(VK_END);
        assert!(matches!(m.selected(), Some(Command::Theme("apple-dark"))));
        let (y, h) = m.flyout().unwrap();
        assert!(y >= 0. && y + h <= m.height);
    }

    #[test]
    fn keyboard_wrap_and_scroll() {
        let mut m = example();
        m.move_selection(VK_UP);
        assert!(matches!(m.selected(), Some(Command::Exit)));
        m.move_selection(VK_DOWN);
        assert!(matches!(m.selected(), Some(Command::Show)));
        m.hidden = (0..36).map(|i| i.to_string()).collect();
        m.current = Some(5);
        m.open_flyout();
        m.move_selection(VK_END);
        assert!(matches!(m.selected(),Some(Command::HideDevice(name,false)) if name=="35"));
        assert_eq!(m.first + m.capacity(), 36);
    }
}
