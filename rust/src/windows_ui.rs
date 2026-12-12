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
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | extra,
            CLASS,
            &HSTRING::from(title),
            WS_POPUP,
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
