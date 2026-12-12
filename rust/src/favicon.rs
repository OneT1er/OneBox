//! Fetch only the site root, never the saved page's path, query or fragment.
use crate::{http, images, storage};
use std::{
    collections::HashMap,
    io::Read,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::{Foundation::Uri, Win32::System::Com::*, core::HSTRING};

const MAX: usize = 512 * 1024;
fn bounded(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= MAX).then_some(data)
}
pub fn shortcut(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("url"))
}
fn address(path: &str) -> Option<String> {
    if path.contains("://") {
        return Some(path.to_owned());
    }
    let bytes = bounded(Path::new(path))?;
    let ini = if let Some(wide) = bytes.strip_prefix(&[255, 254]) {
        String::from_utf16_lossy(
            &wide
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    ini.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("url")
            .then(|| value.trim().to_owned())
    })
}
fn site(path: &str) -> Option<(Uri, String)> {
    let uri = http::web_uri(path)?;
    let host = uri.Host().ok()?.to_string().to_lowercase();
    if host.is_empty()
        || host.len() > 240
        || !host
            .chars()
            .all(|c| c.is_alphanumeric() || ".-_:[]".contains(c))
        || host.starts_with('.')
        || host.ends_with('.')
    {
        return None;
    }
    let root = uri.CombineUri(&HSTRING::from("/")).ok()?;
    let port = uri.Port().ok()?;
    let secure = uri.SchemeName().ok()? == "https";
    let name = host.replace(':', "_");
    let file = if (secure && port == 443) || (!secure && port == 80) || port == 0 {
        format!("{name}.ico")
    } else {
        format!("{name}_{port}.ico")
    };
    Some((root, file))
}

// Consume one HTML attribute. A quoted '>' does not terminate a link tag.
fn attr<'a>(tag: &mut &'a str) -> Option<(&'a str, &'a str)> {
    *tag = tag.trim_start();
    let end = tag
        .find(|c: char| c.is_ascii_whitespace() || "=/>".contains(c))
        .unwrap_or(tag.len());
    if end == 0 {
        return None;
    }
    let key = &tag[..end];
    *tag = tag[end..].trim_start();
    let Some(rest) = tag.strip_prefix('=') else {
        return Some((key, ""));
    };
    let rest = rest.trim_start();
    let value = if let Some(q @ ('\'' | '"')) = rest.chars().next() {
        let (value, tail) = rest[1..].split_once(q)?;
        *tag = tail;
        value
    } else {
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(rest.len());
        *tag = &rest[end..];
        &rest[..end]
    };
    Some((key, value))
}
fn links(html: &str) -> Vec<String> {
    let mut icons = vec![];
    for mut tag in html.split('<').skip(1) {
        if !tag.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("link"))
            || !tag.as_bytes().get(4).is_some_and(u8::is_ascii_whitespace)
        {
            continue;
        }
        tag = &tag[4..];
        let (mut rel, mut href) = ("", "");
        while let Some((k, v)) = attr(&mut tag) {
            if k.eq_ignore_ascii_case("rel") {
                rel = v;
            }
            if k.eq_ignore_ascii_case("href") {
                href = v;
            }
        }
        let href = href.trim();
        if !href.is_empty()
            && href.len() <= 8192
            && !href.starts_with('#')
            && rel.split_ascii_whitespace().any(|s| {
                s.eq_ignore_ascii_case("icon") || s.eq_ignore_ascii_case("apple-touch-icon")
            })
        {
            let link = href.replace("&amp;", "&");
            if !icons.contains(&link) {
                icons.push(link);
            }
            if icons.len() == 12 {
                break;
            }
        }
    }
    icons
}

fn valid(bytes: &[u8]) -> bool {
    bytes.len() <= MAX && images::site_icon(bytes).is_ok()
}
fn download(root: &Uri, mut get: impl FnMut(&Uri) -> Option<(Uri, Vec<u8>)>) -> Option<Vec<u8>> {
    let standard = root.CombineUri(&HSTRING::from("/favicon.ico")).ok()?;
    if let Some((_, data)) = get(&standard)
        && valid(&data)
    {
        return Some(data);
    }
    let (base, html) = get(root)?;
    let mut tries = 0;
    for link in links(&String::from_utf8_lossy(&html)) {
        let Some(url) = base
            .CombineUri(&HSTRING::from(link))
            .ok()
            .and_then(|u| http::web_uri(&u.AbsoluteUri().ok()?.to_string()))
        else {
            continue;
        };
        if url.AbsoluteUri().ok()? == standard.AbsoluteUri().ok()?
            || (base.SchemeName().ok()? == "https" && url.SchemeName().ok()? != "https")
        {
            continue;
        }
        if let Some((_, data)) = get(&url)
            && valid(&data)
        {
            return Some(data);
        }
        tries += 1;
        if tries >= 3 {
            break;
        }
    }
    None
}
fn load(path: &str, online: bool, cache: &Path) -> Option<Vec<u8>> {
    let (root, file) = site(&address(path)?)?;
    let cache = cache.join(file);
    if let Some(bytes) = bounded(&cache).filter(|b| valid(b)) {
        return Some(bytes);
    }
    if !online {
        return None;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let bytes = download(&root, |u| http::get(u, MAX, deadline).ok())?;
    let _ = storage::atomic_write(&cache, &bytes);
    Some(bytes)
}
enum State {
    Loading(Receiver<Option<Vec<u8>>>),
    Loaded(Vec<u8>),
    Failed(Instant),
}
#[derive(Default)]
pub struct Icons(HashMap<String, State>);
impl Icons {
    pub fn update(&mut self, paths: &[String], online: bool) -> bool {
        self.0.retain(|key, _| paths.contains(key));
        let mut redraw = false;
        for path in paths.iter().filter(|p| p.contains("://") || shortcut(p)) {
            match self.0.get_mut(path) {
                Some(State::Loading(rx)) => match rx.try_recv() {
                    Ok(Some(bytes)) => {
                        self.0.insert(path.clone(), State::Loaded(bytes));
                        redraw = true;
                    }
                    Ok(None) | Err(TryRecvError::Disconnected) => {
                        self.0.insert(path.clone(), State::Failed(Instant::now()));
                    }
                    Err(TryRecvError::Empty) => {}
                },
                Some(State::Loaded(_)) => {}
                Some(State::Failed(t)) if t.elapsed() < Duration::from_secs(300) => {}
                _ => {
                    let (tx, rx) = mpsc::channel();
                    self.0.insert(path.clone(), State::Loading(rx));
                    let key = path.clone();
                    let _ =
                        std::thread::Builder::new()
                            .name("favicon".into())
                            .spawn(move || unsafe {
                                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                                    return;
                                }
                                let data = load(
                                    &key,
                                    online,
                                    &std::env::temp_dir().join("OneBoxFavicons"),
                                );
                                CoUninitialize();
                                let _ = tx.send(data);
                            });
                }
            }
        }
        redraw
    }
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        if let Some(State::Loaded(bytes)) = self.0.get(path) {
            Some(bytes)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn com(f: impl FnOnce()) {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            f();
            CoUninitialize();
        }
    }
    #[test]
    fn handles_html_conventions() {
        assert_eq!(
            links(
                r#"<link rel=stylesheet href=/other>
            <LINK sizes='32x32' href = "../brand?a=3&amp;b=4" REL="shortcut ICON" />
            <link rel=apple-touch-icon href=/touch.png>"#
            ),
            ["../brand?a=3&b=4", "/touch.png"]
        );
    }
    #[test]
    fn use_legacy_cache_without_page_parameters() {
        com(|| {
            let (root, file) = site("https://Example.org/path?q=secret#bookmark").unwrap();
            assert_eq!(root.AbsoluteUri().unwrap(), "https://example.org/");
            assert_eq!(file, "example.org.ico");
            assert_eq!(
                site("http://localhost:8123/page").unwrap().1,
                "localhost_8123.ico"
            );
            for invalid in [
                "file:///x",
                "https://user:password@host",
                "javascript:bad",
                "https://../x",
            ] {
                assert!(site(invalid).is_none(), "{invalid}");
            }
            let dir = std::env::temp_dir().join(format!("onebox-icons-{:?}", unsafe {
                CoCreateGuid().unwrap()
            }));
            let icon = include_bytes!("../../src/app.ico");
            storage::atomic_write(&dir.join(&file), icon).unwrap();
            let url = dir.join("test.url");
            storage::atomic_write(
                &url,
                b"[InternetShortcut]\r\nURL=https://example.org/other\r\n",
            )
            .unwrap();
            assert_eq!(load(url.to_str().unwrap(), false, &dir).unwrap(), icon);
            storage::atomic_write(&dir.join(&file), b"<html>no</html>").unwrap();
            assert!(load("https://example.org/", false, &dir).is_none());
            std::fs::remove_file(url).unwrap();
            std::fs::remove_file(dir.join(file)).unwrap();
            std::fs::remove_dir(dir).unwrap();
        });
    }
    #[test]
    fn reject_bad_ico_and_resolve_relative_to_final_url() {
        com(|| {
            let (root, _) = site("https://example.org/unknown").unwrap();
            let png = include_bytes!("../../src/app.png");
            let logo = download(&root, |uri| {
                let url = uri.AbsoluteUri().unwrap().to_string();
                match url.as_str() {
                    "https://example.org/favicon.ico" => Some((uri.clone(), vec![0; 256])),
                    "https://example.org/" => Some((
                        http::web_uri("https://www.example.org/home/").unwrap(),
                        br#"<link rel=icon href='file:///no'><link href='logo.png' rel=icon>"#
                            .to_vec(),
                    )),
                    "https://www.example.org/home/logo.png" => Some((uri.clone(), png.to_vec())),
                    _ => panic!("Unexpected URL {url}"),
                }
            });
            assert_eq!(logo.as_deref().map(<[u8]>::len), Some(png.len()));
        });
    }
    #[test]
    fn removed_slot_cannot_receive_a_delayed_logo() {
        let mut icons = Icons::default();
        let (tx, rx) = mpsc::channel();
        icons
            .0
            .insert("https://old.example/".to_owned(), State::Loading(rx));
        icons.update(&["C:\\new.lnk".to_owned()], false);
        assert!(tx.send(Some(vec![1])).is_err());
        assert!(icons.0.is_empty());
    }
}
