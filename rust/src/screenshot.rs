//! Foreground client capture and archival of Game Bar PNG / HDR pairs.
use crate::{capture, desktop, prefs, storage};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dxgi::{Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, *},
            Gdi::*,
        },
        Storage::FileSystem::*,
        System::{Com::*, SystemInformation::GetLocalTime, Threading::WaitForSingleObject},
        UI::{Input::KeyboardAndMouse::*, Shell::FOLDERID_Videos, WindowsAndMessaging::*},
    },
    core::{Error, HSTRING, Interface, Result},
};
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub app: String,
    pub source: &'static str,
}
pub type Report = std::result::Result<Saved, String>;

fn folder(key: &str) -> Option<PathBuf> {
    prefs::get(key)
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
}
pub fn external_folder() -> Result<PathBuf> {
    if let Some(path) = folder("Screenshot.ExternalTakeoverDir") {
        return Ok(path);
    }
    game_folder()
}
pub fn game_folder() -> Result<PathBuf> {
    if let Some(dir) = folder("Screenshot.GameBarDir") {
        return Ok(dir);
    }
    Ok(storage::known_folder(&FOLDERID_Videos)?.join("Captures"))
}
fn sanitize(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let value = clean.trim_end_matches([' ', '.']);
    if value.is_empty() {
        "Unknown".into()
    } else {
        value.to_owned()
    }
}
fn app_for(hwnd: HWND) -> String {
    desktop::exe_name(hwnd).map_or_else(|| "Unknown".to_owned(), |(_, s)| sanitize(&s))
}
fn stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
fn supported(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "jxr" | "bmp"
    )
}
fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            (supported(&path) && e.file_type().is_ok_and(|f| f.is_file())).then_some(path)
        })
        .collect())
}
fn archive(dir: &Path, name: &str, extension: &str, mut input: impl io::Read) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let tag = if extension == "jxr" { "_hdr" } else { "" };
    for i in 0..1000 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!("_{i}")
        };
        let path = dir.join(format!("{name}{suffix}{tag}.{extension}"));
        let mut out = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let written = io::copy(&mut input, &mut out).and_then(|n| {
            if n > 0 {
                out.sync_all()
            } else {
                Err(io::Error::other("空白文件"))
            }
        });
        drop(out);
        if let Err(e) = written {
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
        return Ok(path);
    }
    Err(Error::new(E_FAIL, "截图文件名冲突"))
}
fn stable(path: &Path) -> Result<fs::File> {
    let mut last = None;
    for _ in 0..54 {
        if let Ok(info) = path.symlink_metadata()
            && info.is_file()
            && info.len() > 0
        {
            if last == Some(info.len())
                && let Ok(f) = OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
                    .open(path)
            {
                return Ok(f);
            }
            last = Some(info.len());
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(Error::new(E_FAIL, "截图文件仍在写入"))
}
fn import(
    root: &Path,
    app: String,
    source: &'static str,
    mut paths: Vec<PathBuf>,
) -> Result<Saved> {
    paths.sort_by_key(|p| match ext(p).as_str() {
        "png" => 0,
        "jxr" => 2,
        _ => 1,
    });
    let dir = root.join(&app);
    let name = stamp();
    let mut preview = None;
    for path in paths {
        let file = stable(&path)?;
        let dest = archive(&dir, &name, &ext(&path), file)?;
        preview.get_or_insert(dest);
    }
    Ok(Saved {
        path: preview.ok_or_else(|| Error::from(E_FAIL))?,
        app,
        source,
    })
}
fn hdr(hwnd: HWND) -> Result<bool> {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0..64 {
            let Ok(adapter) = factory.EnumAdapters1(i) else {
                break;
            };
            for j in 0..64 {
                let Ok(output) = adapter.EnumOutputs(j) else {
                    break;
                };
                if let Ok(v6) = output.cast::<IDXGIOutput6>()
                    && let Ok(info) = v6.GetDesc1()
                    && info.Monitor == monitor
                {
                    return Ok(info.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                }
            }
        }
        Ok(false)
    }
}
fn unreadable(bgra: &[u8]) -> bool {
    let pixels = bgra.as_chunks::<4>().0;
    let mut dark = 0;
    let mut count = 0;
    for p in pixels.iter().step_by((pixels.len() / 4096).max(1)) {
        if p[0] as u16 + p[1] as u16 + (p[2] as u16) < 24 {
            dark += 1
        }
        count += 1;
    }
    count > 0 && dark * 100 >= count * 99
}
fn trigger(key: u32) -> Result<()> {
    let mut down = Vec::new();
    for (bit, vk) in [(2, VK_CONTROL), (1, VK_MENU), (4, VK_SHIFT), (8, VK_LWIN)] {
        if key >> 16 & bit != 0 && unsafe { GetAsyncKeyState(vk.0 as i32) } >= 0 {
            down.push(vk);
        }
    }
    let main = VIRTUAL_KEY(key as u16);
    if main.0 == 0 || main.0 > 254 {
        return Err(Error::new(E_INVALIDARG, "请检查 Game Bar 快捷键"));
    }
    down.push(main);
    let mut inputs = Vec::new();
    for (&vk, flags) in down
        .iter()
        .map(|v| (v, KEYBD_EVENT_FLAGS::default()))
        .chain(down.iter().rev().map(|v| (v, KEYEVENTF_KEYUP)))
    {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
    }
    if unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize != inputs.len() {
        return Err(Error::new(E_FAIL, "无法触发 Game Bar"));
    }
    Ok(())
}
fn fresh(
    before: &HashSet<PathBuf>,
    trigger: SystemTime,
    candidates: impl IntoIterator<Item = (PathBuf, SystemTime)>,
) -> Vec<PathBuf> {
    let mut current: Vec<_> = candidates
        .into_iter()
        .filter(|(p, t)| {
            !before.contains(p)
                && matches!(ext(p).as_str(), "png" | "jxr")
                && trigger.duration_since(*t).unwrap_or_default() <= Duration::from_secs(1)
        })
        .collect();
    current.sort_by_key(|v| v.1);
    let Some(anchor) = current.first().map(|v| stem(&v.0)) else {
        return vec![];
    };
    current
        .into_iter()
        .filter_map(|(p, _)| (stem(&p) == anchor).then_some(p))
        .collect()
}
fn game_bar(hwnd: HWND, app: String) -> Result<Saved> {
    let dir = game_folder()?;
    let before: HashSet<_> = files(&dir)?.into_iter().collect();
    let key = prefs::number("Screenshot.GameBarHotkey")
        .filter(|n| *n != 0)
        .unwrap_or((9 << 16) | VK_SNAPSHOT.0 as u32);
    let time = SystemTime::now();
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err(Error::new(E_FAIL, "前台窗口已切换"));
    }
    trigger(key)?;
    let start = Instant::now();
    let mut first = None;
    loop {
        thread::sleep(Duration::from_millis(250));
        let new = files(&dir)?
            .into_iter()
            .filter(|p| !before.contains(p))
            .filter_map(|p| {
                let modified = p.metadata().ok()?.modified().ok()?;
                Some((p, modified))
            });
        let paths = fresh(&before, time, new);
        if !paths.is_empty()
            && (paths.len() >= 2
                || first.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(2)
                || start.elapsed() >= Duration::from_secs(25))
        {
            return import(&capture::root()?, app, "Game Bar", paths);
        }
        if start.elapsed() >= Duration::from_secs(25) {
            return Err(Error::new(
                E_FAIL,
                "Game Bar 未生成截图，请检查捕获目录和快捷键",
            ));
        }
    }
}
fn foreground() -> Result<Saved> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Err(Error::new(E_FAIL, "当前没有前台窗口"));
    }
    let app = app_for(hwnd);
    let mut area = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        GetClientRect(hwnd, &mut area)?;
        ClientToScreen(hwnd, &mut origin).ok()?;
        OffsetRect(&mut area, origin.x, origin.y).ok()?;
    }
    let allow = prefs::enabled("Screenshot.GameBarEnabled", false);
    if allow && hdr(hwnd).unwrap_or(false) {
        return game_bar(hwnd, app);
    }
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err(Error::new(E_FAIL, "前台窗口已切换"));
    }
    let image = capture::grab(area)?;
    if allow && unreadable(image.pixels()) {
        drop(image);
        return game_bar(hwnd, app);
    }
    let png = image.png()?;
    let path = archive(
        &capture::root()?.join(&app),
        &stamp(),
        "png",
        png.as_slice(),
    )?;
    Ok(Saved {
        path,
        app,
        source: "窗口截图",
    })
}
pub fn take() -> Report {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.message())?;
    }
    let result = foreground();
    unsafe {
        CoUninitialize();
    }
    result.map_err(|e| e.message())
}
fn external_app() -> String {
    let mut hwnd = unsafe { GetForegroundWindow() };
    for _ in 0..128 {
        if hwnd.is_invalid() {
            break;
        }
        if let Some((id, name)) = desktop::exe_name(hwnd)
            && id != std::process::id()
        {
            return sanitize(&name);
        }
        unsafe {
            loop {
                let Ok(next) = GetWindow(hwnd, GW_HWNDNEXT) else {
                    return "ExternalCapture".into();
                };
                hwnd = next;
                if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                    break;
                }
            }
        }
    }
    "ExternalCapture".into()
}
struct Notification(HANDLE);
impl Drop for Notification {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}
pub struct Watch(Arc<AtomicBool>);
impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
impl Watch {
    pub fn start(
        active: Arc<AtomicBool>,
        send: impl Fn(Report) + Send + 'static,
    ) -> Result<Option<Self>> {
        if !prefs::enabled("Screenshot.ExternalTakeoverEnabled", false) {
            return Ok(None);
        }
        let game = game_folder()?;
        let dir = folder("Screenshot.ExternalTakeoverDir")
            .unwrap_or_else(|| game.clone())
            .canonicalize()?;
        let root = capture::root()?;
        let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
        if dir.starts_with(&canonical) {
            return Err(Error::new(E_INVALIDARG, "外部截图目录不能位于保存目录内"));
        }
        let same = game.canonicalize().ok().as_ref() == Some(&dir);
        let stop = Arc::new(AtomicBool::new(false));
        let watch = Self(stop.clone());
        thread::spawn(move || {
            let handle = unsafe {
                FindFirstChangeNotificationW(
                    &HSTRING::from(dir.as_os_str()),
                    false,
                    FILE_NOTIFY_CHANGE_FILE_NAME,
                )
            };
            let signal = match handle {
                Ok(h) => Notification(h),
                Err(e) => {
                    send(Err(e.message()));
                    return;
                }
            };
            let Ok(initial) = files(&dir) else { return };
            let mut old: HashSet<_> = initial.into_iter().collect();
            let mut pending: HashMap<String, (Instant, String, Vec<PathBuf>)> = HashMap::new();
            while !stop.load(Ordering::Acquire) {
                let wait = unsafe {
                    WaitForSingleObject(signal.0, if pending.is_empty() { 1000 } else { 150 })
                };
                if wait == WAIT_OBJECT_0 {
                    if unsafe { FindNextChangeNotification(signal.0) }.is_err() {
                        break;
                    }
                    let Ok(list) = files(&dir) else { continue };
                    let current: HashSet<_> = list.into_iter().collect();
                    if !(same && active.load(Ordering::Acquire)) {
                        for path in current.difference(&old) {
                            let entry = pending
                                .entry(stem(path))
                                .or_insert_with(|| (Instant::now(), external_app(), vec![]));
                            entry.0 = Instant::now();
                            if !entry.2.contains(path) {
                                entry.2.push(path.clone());
                            }
                        }
                    }
                    old = current;
                } else if wait != WAIT_TIMEOUT {
                    break;
                }
                let ready: Vec<_> = pending
                    .extract_if(|_, (time, _, _)| time.elapsed() >= Duration::from_millis(1200))
                    .collect();
                for (_, (.., app, mut paths)) in ready {
                    paths.retain(|p| p.is_file());
                    if !paths.is_empty() && !stop.load(Ordering::Acquire) {
                        send(import(&root, app, "外部截图接管", paths).map_err(|e| e.message()));
                    }
                }
            }
        });
        Ok(Some(watch))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn black_frames_and_path_safety() {
        assert!(unreadable(&[0; 400]));
        assert!(!unreadable(&[255; 400]));
        assert_eq!(sanitize(".."), "Unknown");
        assert_eq!(sanitize("游戏|测试"), "游戏_测试");
    }
    #[test]
    fn game_bar_pairs_only_fresh_matching_stems() {
        let now = SystemTime::now();
        let before = HashSet::from([PathBuf::from("old.png")]);
        let found = fresh(
            &before,
            now,
            [
                ("old.png".into(), now),
                ("delayed.png".into(), now - Duration::from_secs(5)),
                ("test.PNG".into(), now),
                ("noise.png".into(), now + Duration::from_millis(3)),
                ("Test.jxr".into(), now + Duration::from_millis(500)),
                ("wrong.jpg".into(), now),
            ],
        );
        assert_eq!(
            found,
            vec![PathBuf::from("test.PNG"), PathBuf::from("Test.jxr")]
        );
    }
    #[test]
    fn import_preserves_original_and_existing_shots() {
        let root = std::env::temp_dir().join(format!("OneBox-capture-{:?}", unsafe {
            CoCreateGuid().unwrap()
        }));
        let src = root.join("外部");
        let a = archive(&src, "capture", "png", &b"png"[..]).unwrap();
        let b = archive(&src, "capture", "jxr", &b"hdr"[..]).unwrap();
        let c = archive(&src, "capture", "png", &b"new"[..]).unwrap();
        assert_ne!(a, c);
        let saved = import(&root, "测试".into(), "Game Bar", vec![b.clone(), a.clone()]).unwrap();
        assert_eq!(fs::read(&saved.path).unwrap(), b"png");
        let list = files(saved.path.parent().unwrap()).unwrap();
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .any(|p| p.ends_with(format!("{}_hdr.jxr", stem(&saved.path))))
        );
        assert_eq!(fs::read(a).unwrap(), b"png");
        assert_eq!(fs::read(b).unwrap(), b"hdr");
        for dir in [src, root.join("测试")] {
            for path in files(&dir).unwrap() {
                fs::remove_file(path).unwrap();
            }
            fs::remove_dir(dir).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
