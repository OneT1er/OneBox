//! OLE drag data is client-owned. Read only during Drop, release every
//! successful GetData and forward the result outside the COM callback.
use super::{SLOTS, url};
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::*,
    },
    core::{Ref, Result, implement, w},
};

pub struct Registration(HWND);
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.0);
        }
    }
}
#[derive(Clone, Copy)]
enum Format {
    Files,
    Wide,
    Narrow,
}
impl Registration {
    pub fn new(hwnd: HWND, send: impl Fn(Vec<String>) -> bool + 'static) -> Result<Self> {
        let formats = unsafe {
            [
                (CF_HDROP.0, Format::Files),
                (
                    RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16,
                    Format::Wide,
                ),
                (
                    RegisterClipboardFormatW(w!("text/x-moz-url")) as u16,
                    Format::Wide,
                ),
                (
                    RegisterClipboardFormatW(w!("UniformResourceLocator")) as u16,
                    Format::Narrow,
                ),
                (CF_UNICODETEXT.0, Format::Wide),
                (CF_TEXT.0, Format::Narrow),
            ]
        };
        let target: IDropTarget = Target {
            formats,
            accept: Cell::new(false),
            send: Box::new(send),
        }
        .into();
        unsafe {
            RegisterDragDrop(hwnd, &target)?;
        }
        Ok(Self(hwnd))
    }
}
#[implement(IDropTarget)]
struct Target {
    formats: [(u16, Format); 6],
    accept: Cell<bool>,
    send: Box<dyn Fn(Vec<String>) -> bool>,
}

fn request(id: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
fn effect(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.contains(DROPEFFECT_COPY) {
        DROPEFFECT_COPY
    } else if allowed.contains(DROPEFFECT_LINK) {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        obj: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accept.set(obj.as_ref().is_some_and(|o| {
            self.formats
                .iter()
                .any(|&(id, _)| id != 0 && unsafe { o.QueryGetData(&request(id)).is_ok() })
        }));
        self.DragOver(keys, point, out)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        if let Some(out) = unsafe { out.as_mut() } {
            *out = if self.accept.get() {
                effect(*out)
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.accept.set(false);
        Ok(())
    }
    fn Drop(
        &self,
        obj: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        out: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accept.set(false);
        let Some(out) = (unsafe { out.as_mut() }) else {
            return Ok(());
        };
        let allowed = effect(*out);
        *out = DROPEFFECT_NONE;
        if allowed == DROPEFFECT_NONE {
            return Ok(());
        }
        if let Some(obj) = obj.as_ref() {
            for (id, kind) in self.formats {
                if id == 0 {
                    continue;
                }
                if let Some(paths) = extract(obj, id, kind) {
                    if (self.send)(paths) {
                        *out = allowed;
                    }
                    break;
                }
            }
        }
        Ok(())
    }
}
struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}
fn extract(obj: &IDataObject, id: u16, kind: Format) -> Option<Vec<String>> {
    unsafe {
        let m = Medium(obj.GetData(&request(id)).ok()?);
        if m.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        let h = m.0.u.hGlobal;
        if h.is_invalid() {
            return None;
        }
        if matches!(kind, Format::Files) {
            let (files, _) = files(HDROP(h.0));
            return (!files.is_empty()).then_some(files);
        }
        let len = GlobalSize(h);
        if !(1..=128 * 1024).contains(&len) {
            return None;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(p.cast::<u8>(), len).to_vec();
        let _ = GlobalUnlock(h);
        link(&data, matches!(kind, Format::Wide)).map(|address| vec![address])
    }
}
fn link(bytes: &[u8], wide: bool) -> Option<String> {
    let s = if wide {
        String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|&v| v != 0)
                .collect::<Vec<_>>(),
        )
        .ok()?
    } else {
        std::str::from_utf8(bytes.split(|&c| c == 0).next()?)
            .ok()?
            .to_owned()
    };
    let value = s.trim_start_matches('\u{feff}').lines().next()?.trim();
    if !value.contains("://") || value.len() > 8192 {
        return None;
    }
    url(value)
}

pub(super) fn files(h: HDROP) -> (Vec<String>, u32) {
    let mut items = Vec::new();
    unsafe {
        let count = DragQueryFileW(h, u32::MAX, None);
        for i in 0..count.min(SLOTS as u32) {
            let len = DragQueryFileW(h, i, None);
            if !(1..=32767).contains(&len) {
                continue;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = DragQueryFileW(h, i, Some(&mut buf)) as usize;
            if n > 0 && n <= len as usize {
                let path = String::from_utf16_lossy(&buf[..n]);
                if !path.contains('|') && std::path::Path::new(&path).is_absolute() {
                    items.push(path);
                }
            }
        }
        let skipped = count.saturating_sub(items.len() as u32);
        (items, skipped)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ole_browser_data_is_read_without_touching_the_clipboard() {
        unsafe {
            OleInitialize(None).unwrap();
            let obj: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            let url = "https://example.org/文档?foo=abc#bar";
            let bytes: Vec<u8> = format!("{url}\nTitle\0")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            let data = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            let buffer = GlobalLock(data).cast::<u8>();
            assert!(!buffer.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len());
            let _ = GlobalUnlock(data);
            let m = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: data },
                ..Default::default()
            };
            obj.SetData(&request(CF_UNICODETEXT.0), &m, true).unwrap();
            assert_eq!(
                extract(&obj, CF_UNICODETEXT.0, Format::Wide).unwrap(),
                [url]
            );
            drop(obj);
            OleUninitialize();
        }
    }
    #[test]
    fn browser_title_and_nul_padding_are_not_saved() {
        let addr = "https://example.org/中文?q=1#read";
        let input = format!("{addr}\r\nPage title\0\0");
        let bytes: Vec<_> = input.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(link(&bytes, true).as_deref(), Some(addr));
        assert_eq!(
            link(b"https://example.org/\0extra", false).as_deref(),
            Some("https://example.org/")
        );
    }
    #[test]
    fn drops_never_move_files_or_run_arbitrary_text() {
        assert_eq!(effect(DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(effect(DROPEFFECT_LINK | DROPEFFECT_MOVE), DROPEFFECT_LINK);
        for text in [
            "cmd.exe",
            "file:///C:/Temp/a",
            "ftp://example.org",
            "https://x|app",
            "text without an address",
            "javascript:alert(1)",
        ] {
            assert!(link(text.as_bytes(), false).is_none());
        }
    }
}
