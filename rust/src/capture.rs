use crate::{drawing::Surface, windows_ui as aux};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, Result},
};

pub fn root() -> Result<std::path::PathBuf> {
    if let Some(path) = crate::prefs::get("Screenshot.RootDir").filter(|v| !v.trim().is_empty()) {
        return Ok(path.into());
    }
    Ok(
        crate::storage::known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)?
            .join("OneBoxScreenshots"),
    )
}
pub fn gallery() -> Result<()> {
    let path = root()?;
    std::fs::create_dir_all(&path)?;
    crate::desktop::open(&path.to_string_lossy())
}
pub fn grab(area: RECT) -> Result<Surface> {
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let image = Surface::copy(dc, area);
        ReleaseDC(None, dc);
        image
    }
}
fn selection(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}
fn virtual_area() -> RECT {
    unsafe {
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        RECT {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}
fn punch(hwnd: HWND, area: RECT, hole: RECT) {
    unsafe {
        let full = CreateRectRgn(0, 0, area.right - area.left, area.bottom - area.top);
        let inner = CreateRectRgn(hole.left, hole.top, hole.right, hole.bottom);
        if full.is_invalid()
            || inner.is_invalid()
            || CombineRgn(Some(full), Some(full), Some(inner), RGN_DIFF) == RGN_ERROR
            || SetWindowRgn(hwnd, Some(full), true) == 0
        {
            let _ = DeleteObject(full.into());
        }
        let _ = DeleteObject(inner.into());
    }
}
// The selected pixels are a real hole in the dark overlay. After release we
// wait for the compositor before reading only the selected part of the screen.
pub fn select(done: impl FnOnce(Option<RECT>) + 'static) -> Result<()> {
    let area = virtual_area();
    let mut origin = None;
    let mut finish = Some(done);
    let hwnd = aux::create(
        "OneBox · 框选翻译",
        WS_EX_TOPMOST,
        move |hwnd, msg, wp, lp| {
            let p = aux::coordinates(lp);
            unsafe {
                match msg {
                    WM_PAINT => {
                        let mut ps = PAINTSTRUCT::default();
                        let dc = BeginPaint(hwnd, &mut ps);
                        FillRect(dc, &ps.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                        let _ = EndPaint(hwnd, &ps);
                    }
                    WM_SETCURSOR => {
                        if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
                            SetCursor(Some(cursor));
                        }
                        return Some(LRESULT(1));
                    }
                    WM_LBUTTONDOWN => {
                        origin = Some(p);
                        SetCapture(hwnd);
                    }
                    WM_MOUSEMOVE => {
                        if let Some(start) = origin {
                            punch(hwnd, area, selection(start, p))
                        }
                    }
                    WM_LBUTTONUP => {
                        let start = origin.take()?;
                        let mut r = selection(start, p);
                        let ok = r.right - r.left > 1 && r.bottom - r.top > 1;
                        let _ = OffsetRect(&mut r, area.left, area.top);
                        let _ = ReleaseCapture();
                        aux::close(hwnd);
                        let _ = DwmFlush();
                        if let Some(done) = finish.take() {
                            done(ok.then_some(r));
                        }
                    }
                    WM_KEYDOWN if wp.0 != VK_ESCAPE.0 as usize => return None,
                    WM_ACTIVATE if wp.0 as u16 != WA_INACTIVE as u16 => return None,
                    WM_CAPTURECHANGED if origin.is_none() => return None,
                    WM_CLOSE | WM_RBUTTONDOWN | WM_KEYDOWN | WM_ACTIVATE | WM_CAPTURECHANGED
                    | WM_CANCELMODE => {
                        aux::close(hwnd);
                        if let Some(done) = finish.take() {
                            done(None);
                        }
                    }
                    _ => return None,
                }
            }
            Some(LRESULT(0))
        },
    )?;
    let result = unsafe {
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 94, LWA_ALPHA).and_then(|_| {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_SHOWWINDOW,
            )
        })
    };
    if let Err(e) = result {
        aux::close(hwnd);
        return Err(e);
    }
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_drag_in_negative_coordinates() {
        let r = selection(POINT { x: -34, y: 4 }, POINT { x: -400, y: -24 });
        assert_eq!((r.left, r.top, r.right, r.bottom), (-400, -24, -34, 4));
    }
}
