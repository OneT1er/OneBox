use crate::{
    desktop::{self, Popup},
    input::{self, Field},
    prefs,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{ID2D1Bitmap, ID2D1DCRenderTarget},
            Imaging::*,
        },
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Result},
};

pub const SLOTS: usize = 8;
const PREF: &str = "Launcher.Paths";

#[derive(Default)]
pub struct Launcher {
    pub paths: Vec<String>,
    pub web: crate::favicon::Icons,
}

fn split(saved: &str) -> Vec<String> {
    saved
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(SLOTS)
        .map(str::to_owned)
        .collect()
}

fn url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.contains(['|', '\\'])
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let normalized = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    let (prefix, tail) = normalized.split_once("://")?;
    let host = tail.split(['/', '?', '#']).next()?;
    if !(prefix.eq_ignore_ascii_case("http") || prefix.eq_ignore_ascii_case("https"))
        || host.is_empty()
        || host.starts_with(':')
        || host.contains('@')
    {
        return None;
    }
    Some(normalized)
}

pub fn choose(owner: HWND, folder: bool) -> Result<Option<String>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut flags = dialog.GetOptions()?
            | FOS_FORCEFILESYSTEM
            | FOS_DONTADDTORECENT
            | FOS_NODEREFERENCELINKS;
        if folder {
            flags |= FOS_PICKFOLDERS
        }
        dialog.SetOptions(flags)?;
        if let Err(err) = dialog.Show(Some(owner)) {
            if err.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(err);
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let value = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(value)
    }
}

enum Choice {
    File,
    Folder,
    Url,
    Remove,
    Left,
    Right,
    Open,
}

impl Launcher {
    pub fn load() -> Self {
        Self {
            paths: split(&prefs::get(PREF).unwrap_or_default()),
            web: Default::default(),
        }
    }
    fn save(&mut self, paths: Vec<String>) -> Result<()> {
        prefs::set(PREF, paths.join("|"))?;
        self.paths = paths;
        Ok(())
    }
    pub fn menu(&mut self, owner: HWND, slot: usize) -> Result<()> {
        let mut menu = Popup::new()?;
        let mut paths = self.paths.clone();
        if let Some(path) = paths.get(slot) {
            menu.item(path, false, Choice::Open)?;
            menu.separator()?;
            if slot > 0 {
                menu.item("左移", false, Choice::Left)?;
            }
            if slot + 1 < paths.len() {
                menu.item("右移", false, Choice::Right)?;
            }
            menu.item("移除快捷方式", false, Choice::Remove)?;
        } else {
            menu.item("添加程序或文件…", false, Choice::File)?;
            menu.item("添加文件夹…", false, Choice::Folder)?;
            menu.item("添加网址…", false, Choice::Url)?;
        }
        match menu.pick(owner) {
            Some(Choice::Open) => return desktop::open(&paths[slot]),
            Some(Choice::Left) => paths.swap(slot - 1, slot),
            Some(Choice::Right) => paths.swap(slot + 1, slot),
            Some(Choice::Remove) => {
                paths.remove(slot);
            }
            Some(choice) => {
                let path = match choice {
                    Choice::Url => {
                        let Some(form) = input::ask(
                            owner,
                            "快捷启动",
                            &[Field::text("网站地址", "https://")],
                            "添加",
                        )?
                        else {
                            return Ok(());
                        };
                        Some(url(&form[0]).ok_or_else(|| {
                            Error::new(E_INVALIDARG, "请输入有效的 HTTP 或 HTTPS 地址")
                        })?)
                    }
                    _ => choose(owner, matches!(choice, Choice::Folder))?,
                };
                if let Some(path) = path {
                    paths.push(path)
                } else {
                    return Ok(());
                }
            }
            None => return Ok(()),
        }
        self.save(paths)
    }
    pub fn drop_files(&mut self, wp: WPARAM) -> Result<u32> {
        let mut paths = self.paths.clone();
        let mut rejected = 0;
        unsafe {
            let handle = HDROP(wp.0 as *mut _);
            let count = DragQueryFileW(handle, u32::MAX, None);
            for index in 0..count {
                if paths.len() == SLOTS {
                    rejected = count - index;
                    break;
                }
                let len = DragQueryFileW(handle, index, None);
                let mut buf = vec![0u16; len as usize + 1];
                let copied = DragQueryFileW(handle, index, Some(&mut buf));
                if copied > 0 {
                    paths.push(String::from_utf16_lossy(&buf[..copied as usize]));
                }
            }
            DragFinish(handle);
        }
        if paths != self.paths {
            self.save(paths)?;
        }
        Ok(rejected)
    }
}

pub fn load_icon(target: &ID2D1DCRenderTarget, path: &str) -> Result<ID2D1Bitmap> {
    if path.contains("://") {
        return Err(Error::from(E_INVALIDARG));
    }
    let mut info = SHFILEINFOW::default();
    unsafe {
        if SHGetFileInfoW(
            &HSTRING::from(path),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        ) == 0
        {
            return Err(Error::from(E_FAIL));
        }
        let icon = info.hIcon;
        let converted = (|| {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmapFromHICON(icon)?;
            let pixels = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap)?;
            target.CreateBitmapFromWicBitmap(&pixels, None)
        })();
        let _ = DestroyIcon(icon);
        converted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_slots_are_capped_in_order() {
        let saved = "file.lnk|| D:\\中文 |3|4|5|6|7|8|9";
        let paths = split(saved);
        assert_eq!(paths.len(), 8);
        assert_eq!(paths[1], "D:\\中文");
        assert_eq!(paths[7], "8");
    }
    #[test]
    fn normalize_url_without_allowing_other_protocols_or_separator() {
        assert_eq!(
            url(" example.org/中文 ").unwrap(),
            "https://example.org/中文"
        );
        for invalid in ["file:///tmp", "a|b", "https://", "foo bar", "http://@host"] {
            assert!(url(invalid).is_none());
        }
    }
}
