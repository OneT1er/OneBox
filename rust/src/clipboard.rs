use crate::{
    desktop::Popup,
    images,
    input::{self, Field},
    storage,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::*,
            DataExchange::*,
            Memory::*,
            Ole::{CF_BITMAP, CF_DIB, CF_UNICODETEXT},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Error, Result, w},
};

const ENTROPY: &[u8] = b"OneBox.Clipboard.v1";
const MAX: usize = 20;

struct Clipboard;
impl Clipboard {
    fn open(owner: Option<HWND>) -> Result<Self> {
        unsafe {
            OpenClipboard(owner)?;
        }
        Ok(Self)
    }
    fn bytes(&self, format: u32) -> Result<Vec<u8>> {
        let handle = unsafe { GetClipboardData(format)? };
        images::copy_global(HGLOBAL(handle.0))
    }
    fn text(&self) -> Result<String> {
        let bytes = self.bytes(CF_UNICODETEXT.0 as u32)?;
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|n| u16::from_le_bytes(*n))
            .take_while(|v| *v != 0)
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }
    fn publish(&self, format: u32, data: &[u8]) -> Result<()> {
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
            let p = GlobalLock(mem);
            if p.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err(Error::from(E_OUTOFMEMORY));
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
            let _ = GlobalUnlock(mem);
            if let Err(err) = SetClipboardData(format, Some(HANDLE(mem.0))) {
                let _ = GlobalFree(Some(mem));
                return Err(err);
            }
            // SetClipboardData transfers ownership to the system.
        }
        Ok(())
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn read_text() -> Result<String> {
    Clipboard::open(None)?.text()
}
pub fn read_image() -> Result<Vec<u8>> {
    match capture()? {
        Some(Content::Image(bytes)) => Ok(bytes),
        _ => Err(Error::from(E_INVALIDARG)),
    }
}
pub fn write_text(owner: HWND, value: &str) -> Result<()> {
    let bytes: Vec<u8> = value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let clip = Clipboard::open(Some(owner))?;
    unsafe {
        EmptyClipboard()?;
    }
    clip.publish(CF_UNICODETEXT.0 as u32, &bytes)
}
pub fn write_png(owner: HWND, data: &[u8]) -> Result<()> {
    let dib = images::dib_from_image(data)?;
    let clip = Clipboard::open(Some(owner))?;
    unsafe {
        EmptyClipboard()?;
    }
    clip.publish(CF_DIB.0 as u32, &dib)?;
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if png != 0 {
        let _ = clip.publish(png, data);
    }
    Ok(())
}

enum Content {
    Text(String),
    Image(Vec<u8>),
}

fn capture() -> Result<Option<Content>> {
    let clip = Clipboard::open(None)?;
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        if png != 0
            && IsClipboardFormatAvailable(png).is_ok()
            && let Ok(bytes) = clip.bytes(png)
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Ok(Some(Content::Image(bytes)));
        }
        if IsClipboardFormatAvailable(CF_BITMAP.0 as u32).is_ok() {
            let bitmap = HBITMAP(GetClipboardData(CF_BITMAP.0 as u32)?.0);
            // Copy the borrowed handle while the clipboard is open, but keep
            // the expensive PNG encoding outside that critical section.
            let owned = CopyImage(HANDLE(bitmap.0), IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION)?;
            drop(clip);
            let data = images::png_from_bitmap(HBITMAP(owned.0));
            let _ = DeleteObject(HGDIOBJ(owned.0));
            return data.map(|v| Some(Content::Image(v)));
        }
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            let value = clip.text()?;
            if !value.is_empty() {
                return Ok(Some(Content::Text(value)));
            }
        }
    }
    Ok(None)
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Entry {
    Text(String),
    Image(PathBuf),
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn index_text(items: &[Entry]) -> String {
    let mut out = String::new();
    for entry in items {
        match entry {
            Entry::Text(s) => out.push_str(&escape(s)),
            Entry::Image(path) => {
                out.push_str("IMG:");
                out.push_str(&escape(&path.to_string_lossy()));
            }
        }
        out.push_str("\r\n");
    }
    out
}

struct History {
    dir: PathBuf,
    items: Vec<Entry>,
}
impl History {
    fn load(dir: PathBuf) -> Result<Self> {
        let index = dir.join("clipboard.txt");
        let mut items = Vec::new();
        if index.try_exists()? {
            let raw = fs::read(index)?;
            // Accept legacy UTF-8 only. Never overwrite a corrupt DPAPI blob.
            let plain = storage::unprotect(&raw, ENTROPY).unwrap_or(raw);
            let text = std::str::from_utf8(&plain).map_err(|_| Error::from(E_INVALIDARG))?;
            if text.contains('\0') {
                return Err(Error::from(E_INVALIDARG));
            }
            for line in text.lines().filter(|v| !v.is_empty()).take(MAX) {
                if let Some(value) = line.strip_prefix("IMG:") {
                    let path = PathBuf::from(unescape(value));
                    if path.parent() == Some(dir.join("clip_images").as_path()) {
                        if path.is_file() {
                            items.push(Entry::Image(path));
                        }
                        continue;
                    }
                }
                items.push(Entry::Text(unescape(line)));
            }
        }
        Ok(Self { dir, items })
    }
    fn replace(&mut self, next: Vec<Entry>) -> Result<()> {
        let data = storage::protect(index_text(&next).as_bytes(), ENTROPY)?;
        storage::atomic_write(&self.dir.join("clipboard.txt"), &data)?;
        for old in &self.items {
            if let Entry::Image(path) = old
                && !next.contains(old)
                && path.parent() == Some(self.dir.join("clip_images").as_path())
                && path
                    .file_name()
                    .is_some_and(|f| f.to_string_lossy().starts_with("clip_"))
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("bin" | "png")
                )
            {
                let _ = fs::remove_file(path);
            }
        }
        self.items = next;
        Ok(())
    }
    fn image(path: &Path) -> Result<Vec<u8>> {
        let data = fs::read(path)?;
        if path.extension().is_some_and(|s| s == "png") {
            return Ok(data);
        }
        storage::unprotect(&data, ENTROPY)
    }
    fn push(&mut self, new: Content) -> Result<()> {
        let entry = match new {
            Content::Text(s) => Entry::Text(s),
            Content::Image(bytes) => {
                if let Some(Entry::Image(last)) = self.items.first()
                    && Self::image(last).is_ok_and(|data| data == bytes)
                {
                    return Ok(());
                }
                let guid = unsafe { CoCreateGuid()? };
                let path = self
                    .dir
                    .join("clip_images")
                    .join(format!("clip_{guid:?}.bin"));
                storage::atomic_write(&path, &storage::protect(&bytes, ENTROPY)?)?;
                Entry::Image(path)
            }
        };
        if self.items.first() == Some(&entry) {
            return Ok(());
        }
        let mut next = self.items.clone();
        next.retain(|item| item != &entry);
        next.insert(0, entry);
        next.truncate(MAX);
        self.replace(next)
    }
}

pub struct HistoryWorker {
    history: Arc<Mutex<History>>,
    sender: SyncSender<()>,
}
impl HistoryWorker {
    pub fn start() -> Result<Self> {
        let dir = storage::local_data()?.join("OneBox");
        let history = Arc::new(Mutex::new(History::load(dir)?));
        let store = history.clone();
        let (sender, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return;
            }
            let mut previous = None;
            while rx.recv().is_ok() {
                let sequence = unsafe { GetClipboardSequenceNumber() };
                if sequence != 0 && previous == Some(sequence) {
                    continue;
                }
                let Ok(data) = capture() else { continue };
                if sequence != 0 && unsafe { GetClipboardSequenceNumber() } != sequence {
                    continue;
                }
                if let Some(content) = data
                    && store.lock().unwrap().push(content).is_err()
                {
                    continue;
                }
                previous = Some(sequence);
            }
            unsafe {
                CoUninitialize();
            }
        });
        Ok(Self { history, sender })
    }
    pub fn poll(&self) {
        let _ = self.sender.try_send(());
    }
    pub fn show(&self, owner: HWND) -> Result<()> {
        enum Pick {
            Item(Entry),
            Search,
            DeleteMode,
            Clear,
        }
        let mut filter = String::new();
        let mut deleting = false;
        loop {
            let items = self.history.lock().unwrap().items.clone();
            let mut menu = Popup::new()?;
            menu.item(
                if filter.is_empty() {
                    "搜索剪贴板…"
                } else {
                    "修改搜索条件…"
                },
                false,
                Pick::Search,
            )?;
            menu.item("删除所选条目", deleting, Pick::DeleteMode)?;
            menu.separator()?;
            for item in items {
                let label = match &item {
                    Entry::Text(s) if s.to_lowercase().contains(&filter) => s
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(64)
                        .collect::<String>(),
                    Entry::Image(p) if filter.is_empty() => format!(
                        "图片 · {}",
                        p.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .chars()
                            .take(14)
                            .collect::<String>()
                    ),
                    _ => continue,
                };
                menu.item(&label, false, Pick::Item(item))?;
            }
            menu.separator()?;
            menu.item("清空历史记录…", false, Pick::Clear)?;
            match menu.pick(owner) {
                None => return Ok(()),
                Some(Pick::Search) => {
                    if let Some(values) = input::ask(
                        owner,
                        "剪贴板历史",
                        &[Field::text("关键词", &filter)],
                        "搜索",
                    )? {
                        filter = values[0].to_lowercase();
                    }
                }
                Some(Pick::DeleteMode) => deleting = !deleting,
                Some(Pick::Clear) => {
                    if unsafe {
                        MessageBoxW(
                            Some(owner),
                            w!("确定清空全部剪贴板历史？"),
                            w!("OneBox"),
                            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
                        )
                    } == IDYES
                    {
                        self.history.lock().unwrap().replace(Vec::new())?;
                        return Ok(());
                    }
                }
                Some(Pick::Item(item)) if deleting => {
                    let mut store = self.history.lock().unwrap();
                    let mut next = store.items.clone();
                    next.retain(|e| e != &item);
                    store.replace(next)?;
                }
                Some(Pick::Item(Entry::Text(text))) => return write_text(owner, &text),
                Some(Pick::Item(Entry::Image(path))) => {
                    return write_png(owner, &History::image(&path)?);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaping_is_reversible() {
        for value in ["hello\r\n中文", r"C:\new\room\hello", "\\", "☀️\n\\n"] {
            assert_eq!(unescape(&escape(value)), value)
        }
    }
    #[test]
    fn encrypted_history_migrates_and_evicts() {
        let root = std::env::temp_dir().join(format!("onebox-clip-{:?}", unsafe {
            CoCreateGuid().unwrap()
        }));
        fs::create_dir(&root).unwrap();
        let file = root.join("clipboard.txt");
        fs::write(&file, b"old\\nvalue\r\n").unwrap();
        let mut history = History::load(root.clone()).unwrap();
        assert_eq!(history.items[0], Entry::Text("old\nvalue".into()));
        history.push(Content::Image(vec![5, 6, 7])).unwrap();
        history.push(Content::Image(vec![5, 6, 7])).unwrap();
        assert_eq!(history.items.len(), 2);
        let Entry::Image(path) = history.items[0].clone() else {
            panic!()
        };
        assert_eq!(History::image(&path).unwrap(), vec![5, 6, 7]);
        let blob = fs::read(&file).unwrap();
        assert!(storage::unprotect(&blob, b"different").is_err());
        assert_eq!(History::load(root.clone()).unwrap().items, history.items);
        for i in 0..25 {
            history.push(Content::Text(format!("text-{i}"))).unwrap();
        }
        history.push(Content::Text("text-12".into())).unwrap();
        assert_eq!(history.items.len(), 20);
        assert!(!path.exists());
        assert_eq!(history.items[0], Entry::Text("text-12".into()));
        fs::remove_dir_all(root).unwrap();
    }
}
