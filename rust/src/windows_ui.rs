//! Additional windows share the main STA pump. A callback may open a dialog,
//! create another window or destroy itself while Win32 is still dispatching.
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use windows::{
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
    core::{Error, HSTRING, PCWSTR, Result, w},
};

type Handler = Rc<RefCell<dyn FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>>>;
thread_local! {static WINDOWS:RefCell<HashMap<*mut std::ffi::c_void,Handler>>=RefCell::new(HashMap::new());}
const CLASS: PCWSTR = w!("OneBox.Auxiliary");
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(result) = desktop::menu::handle(hwnd, msg, wp, lp) {
        return result;
    }
    let callback = WINDOWS.with(|map| {
        if msg == WM_NCDESTROY {
            map.borrow_mut().remove(&hwnd.0)
        } else {
            map.borrow().get(&hwnd.0).cloned()
        }
    });
    if let Some(callback) = callback
        && let Ok(mut handler) = callback.try_borrow_mut()
        && let Some(result) = handler(hwnd, msg, wp, lp)
    {
        return result;
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
pub fn create(
    title: &str,
    extra: WINDOW_EX_STYLE,
    handler: impl FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT> + 'static,
) -> Result<HWND> {
    native(
        title,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | extra,
        WS_POPUP,
        handler,
    )
}
pub fn native(
    title: &str,
    ex: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    handler: impl FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT> + 'static,
) -> Result<HWND> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(proc),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            ex,
            CLASS,
            &HSTRING::from(title),
            style,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        WINDOWS.with(|map| {
            map.borrow_mut()
                .insert(hwnd.0, Rc::new(RefCell::new(handler)))
        });
        Ok(hwnd)
    }
}
pub fn close(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
pub fn close_all() {
    let handles = WINDOWS.with(|map| map.borrow().keys().copied().collect::<Vec<_>>());
    for hwnd in handles {
        close(HWND(hwnd))
    }
}
pub fn coordinates(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

use crate::{
    desktop,
    drawing::{Align, Canvas, Font, rect},
};
use windows::Win32::UI::{
    Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
};

#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub hwnd: HWND,
    pub width: f32,
    pub height: f32,
    pub x: f32,
    pub y: f32,
}
impl Frame {
    pub fn button(&self, c: &Canvas, r: crate::drawing::Rect, label: &str, primary: bool) {
        let hover = self.over(r.left, r.top, r.right - r.left, r.bottom - r.top);
        c.fill(
            r,
            6.,
            match (primary, hover) {
                (true, true) => 0xb0adf0,
                (true, false) => 0x8e8cd8,
                (false, true) => 0x322e44,
                _ => 0x3a3650,
            },
        );
        if !primary && !hover {
            c.fill(
                rect(
                    r.left + 1.,
                    r.top + 1.,
                    r.right - r.left - 2.,
                    r.bottom - r.top - 2.,
                ),
                5.,
                0x211e2c,
            );
        }
        c.text(
            label,
            r,
            if primary { Font::Heading } else { Font::Label },
            Align::Center,
            if primary { 0x17151f } else { 0xf2f1fa },
        );
    }
    pub fn over(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.x >= x && self.x < x + w && self.y >= y && self.y < y + h
    }
    pub fn header(&self, c: &Canvas, symbol: &str, title: &str) {
        c.fill(rect(0., 0., self.width, self.height), 12., 0x2e2a3e);
        c.fill(
            rect(1., 1., self.width - 2., self.height - 2.),
            11.,
            0x17151f,
        );
        c.symbol(symbol, rect(14., 12., 16., 16.), 0x8e8cd8);
        c.text(
            title,
            rect(38., 0., self.width - 95., 40.),
            Font::Brand,
            Align::Left,
            0xf2f1fa,
        );
        if self.over(self.width - 36., 4., 32., 32.) {
            c.fill(rect(self.width - 36., 4., 32., 32.), 6., 0x322e44);
        }
        c.symbol("Close", rect(self.width - 28., 12., 16., 16.), 0xa9a6c4);
    }
}
pub trait Content {
    fn draw(&mut self, c: &Canvas, frame: Frame);
    fn click(&mut self, frame: Frame) -> Result<()>;
    fn key(&mut self, _frame: Frame, _key: u32) -> bool {
        false
    }
    fn refresh(&mut self) {}
    fn draggable_title(&self, _frame: Frame) -> bool {
        true
    }
    fn dragging(&self) -> bool {
        false
    }
    fn drag(&mut self, _frame: Frame) {}
    fn end_drag(&mut self) {}
    fn refresh_ms(&self) -> u32 {
        1000
    }
    fn scroll(&mut self, _frame: Frame, _dir: f32, _ctrl: bool, _shift: bool) {}
}
pub fn preview(
    path: &std::path::Path,
    width: i32,
    height: i32,
    mut content: impl Content,
) -> Result<()> {
    let size = SIZE {
        cx: width,
        cy: height,
    };
    let mut canvas = Canvas::new(size)?;
    canvas.begin(size, 1.)?;
    content.refresh();
    content.draw(
        &canvas,
        Frame {
            width: width as f32,
            height: height as f32,
            x: -1.,
            y: -1.,
            ..Default::default()
        },
    );
    canvas.finish_bmp(path)
}
pub fn open(
    owner: HWND,
    title: &str,
    width: f32,
    height: f32,
    mut content: impl Content + 'static,
) -> Result<HWND> {
    let area = desktop::monitor(owner).rcWork;
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.;
    let scale = dpi
        .min((area.right - area.left) as f32 / width)
        .min((area.bottom - area.top) as f32 / height)
        .max(0.5);
    let size = SIZE {
        cx: (width * scale).round() as i32,
        cy: (height * scale).round() as i32,
    };
    let origin = POINT {
        x: (area.left + area.right - size.cx) / 2,
        y: (area.top + area.bottom - size.cy) / 2,
    };
    let mut canvas = Canvas::new(size)?;
    let mut frame = Frame {
        width,
        height,
        x: -1.,
        y: -1.,
        ..Default::default()
    };
    let interval = content.refresh_ms();
    let hwnd = create(
        title,
        WINDOW_EX_STYLE::default(),
        move |hwnd, msg, wp, lp| {
            frame.hwnd = hwnd;
            let mut pos = desktop::bounds(hwnd);
            unsafe {
                match msg {
                    WM_APP => {
                        pos.left = origin.x;
                        pos.top = origin.y;
                        content.refresh();
                    }
                    WM_KEYDOWN | WM_SYSKEYDOWN if content.key(frame, wp.0 as u32) => {
                        if !IsWindow(Some(hwnd)).as_bool() {
                            return Some(LRESULT(0));
                        }
                    }
                    WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
                        close(hwnd);
                        return Some(LRESULT(0));
                    }
                    WM_MOUSELEAVE => {
                        frame.x = -1.;
                        frame.y = -1.;
                    }
                    WM_MOUSEMOVE | WM_LBUTTONDOWN => {
                        let p = coordinates(lp);
                        if frame.x < 0. {
                            let mut track = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                hwndTrack: hwnd,
                                dwFlags: TME_LEAVE,
                                ..Default::default()
                            };
                            let _ = TrackMouseEvent(&mut track);
                        }
                        frame.x = p.x as f32 / scale;
                        frame.y = p.y as f32 / scale;
                        if msg == WM_LBUTTONDOWN {
                            if frame.over(width - 36., 4., 32., 32.) {
                                close(hwnd);
                                return Some(LRESULT(0));
                            }
                            if frame.y < 40. && content.draggable_title(frame) {
                                let _ = ReleaseCapture();
                                SendMessageW(
                                    hwnd,
                                    WM_NCLBUTTONDOWN,
                                    Some(WPARAM(HTCAPTION as usize)),
                                    Some(LPARAM(0)),
                                );
                                return Some(LRESULT(0));
                            }
                            if let Err(e) = content.click(frame) {
                                MessageBoxW(
                                    Some(hwnd),
                                    &HSTRING::from(e.message()),
                                    w!("OneBox"),
                                    MB_ICONWARNING,
                                );
                            }
                            if !IsWindow(Some(hwnd)).as_bool() {
                                return Some(LRESULT(0));
                            }
                            if content.dragging() {
                                SetCapture(hwnd);
                            }
                        } else if content.dragging() {
                            content.drag(frame);
                        }
                    }
                    WM_LBUTTONUP | WM_CAPTURECHANGED if content.dragging() => {
                        content.end_drag();
                        if msg == WM_LBUTTONUP {
                            let _ = ReleaseCapture();
                        }
                    }
                    WM_MOUSEWHEEL => {
                        let mut p = coordinates(lp);
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p);
                        frame.x = p.x as f32 / scale;
                        frame.y = p.y as f32 / scale;
                        let delta = (wp.0 >> 16) as i16 as f32 / 120.;
                        content.scroll(frame, delta, wp.0 & 8 != 0, wp.0 & 4 != 0);
                    }
                    WM_TIMER => content.refresh(),
                    _ => return None,
                }
            }
            let result = canvas.begin(size, scale).and_then(|_| {
                content.draw(&canvas, frame);
                canvas.present(
                    hwnd,
                    POINT {
                        x: pos.left,
                        y: pos.top,
                    },
                )
            });
            if result.is_err() {
                close(hwnd);
            }
            Some(LRESULT(0))
        },
    )?;
    unsafe {
        SendMessageW(hwnd, WM_APP, None, None);
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(Error::from(E_FAIL));
        }
        SetTimer(Some(hwnd), 1, interval, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(hwnd)
}

pub fn modal(
    owner: HWND,
    title: &str,
    w: f32,
    h: f32,
    content: impl Content + 'static,
) -> Result<()> {
    let child = open(owner, title, w, h, content)?;
    unsafe {
        let _ = EnableWindow(owner, false);
        SetWindowLongPtrW(child, GWLP_HWNDPARENT, owner.0 as isize);
        let _ = SetForegroundWindow(child);
        let mut message = MSG::default();
        let result = loop {
            if !IsWindow(Some(child)).as_bool() {
                break Ok(());
            }
            match GetMessageW(&mut message, None, 0, 0).0 {
                -1 => break Err(Error::from_thread()),
                0 => {
                    PostQuitMessage(message.wParam.0 as i32);
                    break Ok(());
                }
                _ => {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        };
        if IsWindow(Some(child)).as_bool() {
            close(child);
        }
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        result
    }
}
