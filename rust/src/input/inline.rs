//! A native EDIT overlay lets the layered settings window use IME, selection,
//! paste and password masking without opening another form.
use super::*;
use crate::theme::{self, t};
use crate::{desktop::bounds, drawing::Rect};
use windows::{
    Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETSEL},
    core::w,
};

struct Overlay(HWND, HFONT);
impl Drop for Overlay {
    fn drop(&mut self) {
        windows_ui::close(self.0);
        if !self.1.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.1.into());
            }
        }
    }
}
pub fn edit(
    f: Frame,
    area: Rect,
    initial: &str,
    secret: bool,
    multiline: bool,
) -> Result<Option<String>> {
    run(f, area, initial, secret, multiline, None)
}
pub fn search(
    f: Frame,
    area: Rect,
    initial: &str,
    mut changed: impl FnMut(&str),
) -> Result<Option<String>> {
    run(f, area, initial, false, false, Some(&mut changed))
}
fn run(
    f: Frame,
    area: Rect,
    initial: &str,
    secret: bool,
    multiline: bool,
    mut changed: Option<&mut dyn FnMut(&str)>,
) -> Result<Option<String>> {
    let dirty = Rc::new(Cell::new(false));
    let notify = dirty.clone();
    let owner = bounds(f.hwnd);
    let scale = (owner.right - owner.left) as f32 / f.width;
    let px = |n: f32| (n * scale).round() as i32;
    let (w, h) = (px(area.right - area.left), px(area.bottom - area.top));
    let done = Rc::new(Cell::new(false));
    let exit = done.clone();
    let host = windows_ui::native(
        "OneBox.Edit",
        WS_EX_TOOLWINDOW,
        WS_POPUP,
        move |hwnd, msg, wp, _| unsafe {
            match msg {
                WM_COMMAND if wp.0 >> 16 == EN_CHANGE as usize => {
                    notify.set(true);
                    None
                }
                WM_ACTIVATE if wp.0 as u16 == 0 => {
                    exit.set(true);
                    None
                }
                WM_ERASEBKGND => {
                    let dc = HDC(wp.0 as *mut _);
                    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                    let area = RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    };
                    SetDCBrushColor(dc, COLORREF(theme::bgr(t().primary)));
                    FillRect(dc, &area, brush);
                    SetDCBrushColor(dc, COLORREF(theme::bgr(t().well)));
                    FillRect(
                        dc,
                        &RECT {
                            left: 1,
                            top: 1,
                            right: w - 1,
                            bottom: h - 1,
                        },
                        brush,
                    );
                    Some(LRESULT(1))
                }
                WM_CTLCOLOREDIT => {
                    let dc = HDC(wp.0 as *mut _);
                    SetTextColor(dc, COLORREF(theme::bgr(t().text)));
                    SetBkColor(dc, COLORREF(theme::bgr(t().well)));
                    SetDCBrushColor(dc, COLORREF(theme::bgr(t().well)));
                    Some(LRESULT(GetStockObject(DC_BRUSH).0 as isize))
                }
                // `redraw_all` sends this after a theme change.
                WM_TIMER => {
                    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
                    let _ = RedrawWindow(Some(hwnd), None, None, flags);
                    Some(LRESULT(0))
                }
                WM_CLOSE => {
                    exit.set(true);
                    Some(LRESULT(0))
                }
                _ => None,
            }
        },
    )?;
    unsafe {
        let mut overlay = Overlay(host, HFONT::default());
        SetWindowLongPtrW(host, GWLP_HWNDPARENT, f.hwnd.0 as isize);
        SetWindowPos(
            host,
            Some(HWND_TOP),
            owner.left + px(area.left),
            owner.top + px(area.top),
            w,
            h,
            SWP_NOACTIVATE,
        )?;
        let style = if multiline {
            ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL
        } else {
            ES_AUTOHSCROLL
        } | if secret { ES_PASSWORD } else { 0 };
        let child = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            &HSTRING::from(initial),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32),
            px(6.),
            px(5.),
            w - px(12.),
            h - px(8.),
            Some(host),
            None,
            None,
            None,
        )?;
        let family =
            crate::prefs::get("App.FontFamily").unwrap_or_else(|| "Microsoft YaHei UI".into());
        overlay.1 = CreateFontW(
            -px(12.),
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
            &HSTRING::from(family),
        );
        SendMessageW(
            child,
            WM_SETFONT,
            Some(WPARAM(overlay.1.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(child, EM_SETLIMITTEXT, Some(WPARAM(65535)), None);
        SendMessageW(child, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        let _ = ShowWindow(host, SW_SHOW);
        // A null previous focus is valid when the popup has just been shown.
        let _ = SetFocus(Some(child));
        let text = || {
            let mut buf = vec![0u16; GetWindowTextLengthW(child) as usize + 1];
            let count = GetWindowTextW(child, &mut buf);
            String::from_utf16_lossy(&buf[..count as usize])
        };
        let mut msg = MSG::default();
        while !done.get() && IsWindow(Some(child)).as_bool() {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => {
                    PostQuitMessage(msg.wParam.0 as i32);
                    return Ok(None);
                }
                _ => {}
            }
            if msg.hwnd == child && msg.message == WM_KEYDOWN {
                match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE => return Ok(None),
                    VK_TAB => break,
                    VK_RETURN if !multiline || GetKeyState(VK_CONTROL.0 as i32) < 0 => break,
                    _ => {}
                }
            }
            if msg.hwnd == f.hwnd
                && matches!(
                    msg.message,
                    WM_LBUTTONDOWN | WM_NCLBUTTONDOWN | WM_MOUSEWHEEL
                )
            {
                let _ = PostMessageW(Some(f.hwnd), msg.message, msg.wParam, msg.lParam);
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if dirty.replace(false)
                && let Some(on_change) = changed.as_mut()
            {
                on_change(&text());
            }
        }
        if !IsWindow(Some(child)).as_bool() {
            return Ok(None);
        }
        Ok(Some(text()))
    }
}
