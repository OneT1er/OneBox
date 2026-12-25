#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod chart;
mod clipboard;
mod drawing;
mod favicon;
mod history;
mod http;
mod images;
mod input;
mod launcher;
mod machine;
mod modules;
mod panel;
mod prefs;
mod screenshot;
mod service;
mod settings;
mod storage;
mod studio;
mod symbols;
mod text_window;
mod theme;
mod timestamp;
mod toast;
mod translate;
mod translated_image;
mod ui;
mod updates;
use onebox::wire;

mod app;
mod capture;
mod denoise;
mod desktop;
mod view;
mod windows_ui;

use app::App;
use std::{cell::RefCell, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize},
            Threading::*,
        },
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

thread_local! {static WINDOW:RefCell<Option<App>>=const {RefCell::new(None)};}
const CLASS: PCWSTR = w!("OneBox.NativePanel");
const ACTIVATE: PCWSTR = w!("Local\\OneBox-Activate");

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(result) = desktop::menu::handle(hwnd, msg, wp, lp) {
        return result;
    }
    // Win32 can synchronously re-enter this callback while a menu is open or
    // a layered window is resizing. Do not alias the active mutable state.
    let response = WINDOW.with(|cell| {
        let mut state = cell.try_borrow_mut().ok()?;
        let app = state.as_mut()?;
        match app.dispatch(msg, wp, lp) {
            Ok(result) => result,
            Err(e) => {
                app.error(e);
                Some(LRESULT(0))
            }
        }
    });
    response.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wp, lp) })
}

fn run(smoke: Option<PathBuf>, with_service: bool, normal_launch: bool) -> Result<i32> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let name = if smoke.is_some() {
            w!("OneBox.SmokePanel")
        } else {
            CLASS
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: name,
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_thread());
        }
        let mut style = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        if smoke.is_some() {
            style |= WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        }
        let hwnd = CreateWindowExW(
            style,
            name,
            w!("OneBox"),
            WS_POPUP,
            0,
            0,
            280,
            40,
            None,
            None,
            Some(instance),
            None,
        )?;
        theme::reload();
        let mut app = App::new(hwnd, smoke, with_service);
        app.init()?;
        if normal_launch {
            app.ensure_service();
        }
        WINDOW.with(|cell| cell.replace(Some(app)));
        let mut msg = MSG::default();
        let result = loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => break Err(Error::from_thread()),
                0 => break Ok(msg.wParam.0 as i32),
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        };
        windows_ui::close_all();
        WINDOW.with(|cell| cell.take());
        let _ = DestroyWindow(hwnd);
        result
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if matches!(args.as_slice(), [flag] if flag=="--local-probe") {
        if let Err(err) = service::local_probe() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }
    if matches!(args.as_slice(), [flag] if flag == "--audio-test") {
        if let Err(err) = studio::test_models() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }
    if matches!(args.as_slice(), [flag] if flag == "--audio-denoise-worker") {
        let code = denoise::worker().unwrap_or_else(|err| {
            eprintln!("{err}");
            1
        });
        std::process::exit(i32::from(code));
    }
    if matches!(args.as_slice(),[flag] if flag=="--prepare-update"||flag=="--resume-after-update") {
        std::process::exit(updates::helper(args[0] == "--resume-after-update"));
    }
    if !matches!(args.as_slice(),[flag,_] if flag=="--smoke"||flag=="--smoke-service") {
        updates::startup();
    }
    let smoke = match args.as_slice() {
        [] => None,
        [flag] if flag == "--software-only" || flag == "--renderer-default" => None,
        [flag, dir] if flag == "--smoke" || flag == "--smoke-service" => Some(PathBuf::from(dir)),
        _ => std::process::exit(2),
    };
    let diagnostic = smoke.is_some();
    let result: Result<i32> = (|| unsafe {
        let mutex = if diagnostic {
            None
        } else {
            let m = CreateMutexW(None, false, w!("Local\\OneBox-SingleInstance"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, ACTIVATE) {
                    let _ = SetEvent(ev);
                    let _ = CloseHandle(ev);
                } else if let Ok(window) = FindWindowW(CLASS, None) {
                    let _ = PostMessageW(Some(window), desktop::SHOW_MESSAGE, WPARAM(0), LPARAM(0));
                }
                let _ = CloseHandle(m);
                return Ok(0);
            }
            Some(m)
        };
        OleInitialize(None)?;
        let result = run(
            smoke,
            !diagnostic || args[0] == "--smoke-service",
            args.is_empty(),
        );
        OleUninitialize();
        if let Some(m) = mutex {
            let _ = CloseHandle(m);
        }
        result
    })();
    let code = result.unwrap_or_else(|e| {
        if !diagnostic {
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(e.to_string()),
                    w!("OneBox"),
                    MB_ICONERROR,
                );
            }
        }
        eprintln!("{e}");
        1
    });
    std::process::exit(code)
}
