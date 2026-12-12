//! Keep native menu tracking, keyboard navigation and dismissal. Owner-draw
//! messages are dispatched inside TrackPopupMenu's nested message loop.
use super::*;
use crate::drawing::{Align::Left, Canvas, Font::*, rect};
use std::cell::RefCell;
use windows::Win32::UI::{Controls::*, HiDpi::GetDpiForWindow};

const BASE: u32 = 0x17151f;
const SOFT: u32 = 0xa9a6c4;
const TEXT: u32 = 0xf2f1fa;
const ACCENT: u32 = 0xaaa9ff;
const BORDER: u32 = 0x363249;
const HEADER: u32 = u32::MAX - 1;
struct Paint {
    canvas: Canvas,
    labels: Vec<String>,
    hwnd: HWND,
    menu: HMENU,
    scale: f32,
    width: f32,
}
thread_local! {static ACTIVE:RefCell<Option<Paint>>=const{ RefCell::new(None) };}

pub(super) fn text_width(label: &str) -> f32 {
    label
        .chars()
        .take(120)
        .map(|c| if c.is_ascii() { 7. } else { 13. })
        .sum()
}
fn height(id: u32) -> f32 {
    match id {
        0 => 9.,
        HEADER => 44.,
        _ => 32.,
    }
}
fn row(c: &Canvas, id: u32, label: &str, y: f32, width: f32, selected: bool, checked: bool) {
    let h = height(id);
    c.fill(rect(0., y, width, h), 0., BASE);
    if id == 0 {
        c.line((10., y + 4.), (width - 10., y + 4.), 1., BORDER);
    } else if id == HEADER {
        c.fill(rect(13., y + 13., 18., 18.), 5., 0x8e8cd8);
        c.fill(rect(17., y + 17., 10., 10.), 3., BASE);
        c.fill(rect(22., y + 22., 5., 5.), 1.5, 0xd3d1ff);
        c.text("OneBox", rect(39., y, 62., h), Brand, Left, TEXT);
        c.text(
            concat!("v", env!("CARGO_PKG_VERSION")),
            rect(101., y, width - 115., h),
            Small,
            Left,
            SOFT,
        );
        c.line((10., y + h - 1.), (width - 10., y + h - 1.), 1., BORDER);
    } else {
        if selected {
            c.fill(rect(4., y + 1., width - 8., h - 2.), 6., 0x36324f);
        }
        if checked {
            c.line((13., y + 16.), (17., y + 20.), 1.7, ACCENT);
            c.line((17., y + 20.), (24., y + 12.), 1.7, ACCENT);
        }
        c.text(
            label,
            rect(33., y, width - 46., h),
            Label,
            Left,
            if checked { ACCENT } else { TEXT },
        );
    }
}
pub struct Theme(HBRUSH);
impl Theme {
    pub fn install(hwnd: HWND, menu: HMENU, labels: Vec<String>, header: bool) -> Option<Self> {
        if ACTIVE.with(|a| a.borrow().is_some()) {
            return None;
        }
        let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.;
        let width = labels
            .iter()
            .map(|s| text_width(s) + 48.)
            .fold(if header { 240f32 } else { 200. }, f32::max)
            .min(420.);
        let canvas = Canvas::new(SIZE {
            cx: (width * scale) as i32,
            cy: (32. * scale) as i32,
        })
        .ok()?;
        unsafe {
            let brush = CreateSolidBrush(COLORREF(0x1f1517));
            if brush.is_invalid() {
                return None;
            }
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_STYLE,
                dwStyle: MNS_NOCHECK,
                hbrBack: brush,
                ..Default::default()
            };
            if SetMenuInfo(menu, &info).is_err() {
                let _ = DeleteObject(brush.into());
                return None;
            }
            if header {
                let _ = InsertMenuW(
                    menu,
                    0,
                    MF_BYPOSITION | MF_DISABLED | MF_OWNERDRAW,
                    HEADER as usize,
                    None,
                );
            }
            for pos in 0..GetMenuItemCount(Some(menu)) {
                let id = GetMenuItemID(menu, pos);
                if id == HEADER {
                    continue;
                }
                let mut flags = MFT_OWNERDRAW;
                if id == 0 {
                    flags |= MFT_SEPARATOR;
                }
                let item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE,
                    fType: flags,
                    ..Default::default()
                };
                let _ = SetMenuItemInfoW(menu, pos as u32, true, &item);
            }
            ACTIVE.with(|a| {
                a.replace(Some(Paint {
                    canvas,
                    hwnd,
                    menu,
                    scale,
                    width,
                    labels,
                }))
            });
            Some(Self(brush))
        }
    }
}
impl Drop for Theme {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.take());
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
pub fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if wp.0 != 0 || lp.0 == 0 || !matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
        return None;
    }
    ACTIVE.with(|active| {
        let mut active = active.try_borrow_mut().ok()?;
        let paint = active.as_mut()?;
        if hwnd != paint.hwnd {
            return None;
        }
        let scale = paint.scale;
        if msg == WM_MEASUREITEM {
            let m = unsafe { &mut *(lp.0 as *mut MEASUREITEMSTRUCT) };
            if m.CtlType != ODT_MENU {
                return None;
            }
            m.itemWidth = (paint.width * scale).round() as u32;
            m.itemHeight = (height(m.itemID) * scale).round() as u32;
        } else {
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            if d.CtlType != ODT_MENU || d.hwndItem.0 != paint.menu.0 {
                return None;
            }
            let r = d.rcItem;
            let size = SIZE {
                cx: r.right - r.left,
                cy: r.bottom - r.top,
            };
            if size.cx <= 0 || size.cy <= 0 {
                return None;
            }
            paint.canvas.begin(size, scale).ok()?;
            let label = paint
                .labels
                .get(d.itemID.wrapping_sub(1) as usize)
                .map_or("", String::as_str);
            row(
                &paint.canvas,
                d.itemID,
                label,
                0.,
                size.cx as f32 / scale,
                d.itemState.0 & ODS_SELECTED.0 != 0,
                d.itemState.0 & ODS_CHECKED.0 != 0,
            );
            paint.canvas.blit_at(d.hDC, r.left, r.top).ok()?;
        }
        Some(LRESULT(1))
    })
}

pub fn preview(dir: &std::path::Path) -> Result<()> {
    // Exercise the same owner-draw path, including the native menu metadata.
    // No real TrackPopupMenu or desktop capture in a smoke run.
    let mut menu = super::Popup::new()?;
    menu.item("显示窗口", false, ())?;
    menu.item("开机自启", true, ())?;
    menu.separator()?;
    menu.item("设置…", false, ())?;
    menu.item("退出", false, ())?;
    let hwnd = HWND::default();
    menu.theme = Some(
        Theme::install(hwnd, menu.menu, std::mem::take(&mut menu.labels), true)
            .ok_or_else(|| Error::from(E_FAIL))?,
    );
    let size = SIZE { cx: 240, cy: 181 };
    let canvas = Canvas::new(size)?;
    let mut y = 0;
    for index in 0..6 {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE,
            ..Default::default()
        };
        unsafe {
            GetMenuItemInfoW(menu.menu, index, true, &mut info)?;
        }
        if !info.fType.contains(MFT_OWNERDRAW) {
            return Err(Error::new(E_FAIL, "菜单样式未生效"));
        }
        let mut m = MEASUREITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: info.wID,
            ..Default::default()
        };
        handle(
            hwnd,
            WM_MEASUREITEM,
            WPARAM(0),
            LPARAM((&mut m as *mut MEASUREITEMSTRUCT) as isize),
        )
        .ok_or_else(|| Error::from(E_FAIL))?;
        let state = if info.fState.contains(MFS_CHECKED) {
            ODS_CHECKED
        } else if index == 4 {
            ODS_SELECTED
        } else {
            ODS_FLAGS(0)
        };
        let d = DRAWITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: info.wID,
            hwndItem: HWND(menu.menu.0),
            hDC: canvas.dc(),
            itemState: state,
            rcItem: RECT {
                top: y,
                left: 0,
                bottom: y + m.itemHeight as i32,
                right: size.cx,
            },
            ..Default::default()
        };
        handle(
            hwnd,
            WM_DRAWITEM,
            WPARAM(0),
            LPARAM((&d as *const DRAWITEMSTRUCT) as isize),
        )
        .ok_or_else(|| Error::from(E_FAIL))?;
        y += m.itemHeight as i32;
    }
    if y != size.cy {
        return Err(Error::new(E_FAIL, "菜单高度不匹配"));
    }
    unsafe {
        GdiFlush().ok()?;
    }
    canvas.save_bmp(&dir.join("menu.bmp"))?;
    Ok(())
}
