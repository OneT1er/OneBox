//! The font menu.
use super::*;
use std::collections::BTreeSet;
use windows::Win32::Graphics::Gdi::*;

pub(super) fn fonts(hwnd: HWND, old: &str) -> Result<Option<String>> {
    unsafe extern "system" fn collect(
        font: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        param: LPARAM,
    ) -> i32 {
        let face = unsafe { &(*font).lfFaceName };
        let name = String::from_utf16_lossy(
            &face[..face.iter().position(|&c| c == 0).unwrap_or(face.len())],
        );
        if !name.is_empty() && !name.starts_with('@') {
            unsafe { &mut *(param.0 as *mut BTreeSet<String>) }.insert(name);
        }
        1
    }
    let mut names = BTreeSet::<String>::new();
    let font = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(Some(hwnd));
        EnumFontFamiliesExW(
            dc,
            &font,
            Some(collect),
            LPARAM(&mut names as *mut _ as isize),
            0,
        );
        ReleaseDC(Some(hwnd), dc);
    }
    let mut menu = Popup::new()?;
    for name in names {
        menu.item(&name, name == old, name.clone())?;
    }
    Ok(menu.pick(hwnd))
}
