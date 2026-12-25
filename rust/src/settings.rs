//! The settings window. `content.rs` lists the options, `render.rs` draws them
//! and this file validates and stores them. Every change applies at once.
use crate::theme::{self, t};
mod content;
mod pages;
mod performance;
mod picker;
mod render;
mod schema;
use crate::drawing::Rect;
use crate::{
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, rect},
    input, launcher, machine, modules, prefs, service, translate, ui,
    windows_ui::{self, Content, Frame},
    wire::Snapshot,
};
use schema::{Kind, PAGES, Row, Section};
use std::collections::{BTreeMap, HashSet};
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::Foundation::*,
    core::{Error, Result},
};
use windows::{
    Win32::UI::WindowsAndMessaging::*,
    core::{HSTRING, w},
};
const CORNERS: [&str; 4] = ["右下角", "左下角", "右上角", "左上角"];
const STUDIO: &str = "AudioStudio.Settings";
pub enum Notification {
    Apply(Vec<String>),
    ClearHistory,
    CheckUpdate,
}
const METRICS: &str = "Monitor.Metrics";

const PINNED: &str = "Metrics.Pinned";
const SIZE: (f32, f32) = (780., 640.);
const SIDE: f32 = 196.;
const TOP: f32 = 48.;
const BOTTOM: f32 = SIZE.1 - 8.;
const LEFT: f32 = 220.;
const WIDTH: f32 = 536.;
#[derive(Copy, Clone, PartialEq, Eq)]
enum Op {
    Field(usize),
    Browse(usize),
    Clear(usize),
    Reveal,
    Filter(usize),
    Group(usize),
    Pin(usize),
    More(usize),
    Add,
    Corner(usize),
    Auto,
    Slider,
    Theme(usize),
    /// Move the card at this position; true moves it down.
    Move(usize, bool),
}
#[derive(Default)]
struct Catalog {
    stream: Option<service::Subscription>,
    snapshot: Option<Snapshot>,
    loading: bool,
}
impl Catalog {
    fn refresh(&mut self) {
        while let Some(update) = self
            .stream
            .as_ref()
            .and_then(|stream| stream.try_recv().ok())
        {
            if update.as_ref().is_some_and(|s| !s.ready) {
                continue;
            }
            self.snapshot = update;
            self.loading = false;
        }
    }
}
type Live = Rc<RefCell<Catalog>>;
struct Settings {
    owner: HWND,
    tab: usize,
    sections: Vec<Section>,
    current: BTreeMap<String, String>,
    scroll: f32,
    live: Live,
    groups: performance::Groups,
    hits: Vec<(Rect, Op)>,
    extent: f32,
    reveal: bool,
    dragging: bool,
    scroll_grab: Option<f32>,
    pct: u32,
    preview: bool,
    installed: bool,
    notify: Box<dyn Fn(Notification)>,
    accepted: Rc<std::cell::Cell<bool>>,
}
fn invalid(msg: &str) -> Error {
    Error::new(E_INVALIDARG, msg)
}
fn studio_json() -> Result<serde_json::Value> {
    let s = prefs::get(STUDIO).unwrap_or_else(|| "{}".into());
    serde_json::from_str(&s)
        .ok()
        .filter(serde_json::Value::is_object)
        .ok_or_else(|| invalid("无法读取 OneMic 设置，原值已保留"))
}
fn present_metric(key: &str) -> &str {
    key.split('|')
        .nth(3)
        .filter(|v| !v.is_empty())
        .or_else(|| key.split('|').nth(2))
        .unwrap_or(key)
}
fn metrics(s: &str) -> Vec<String> {
    s.split(';')
        .filter(|k| !k.is_empty())
        .map(str::to_owned)
        .collect()
}
fn draft_input(kind: Kind, value: &str) -> Result<String> {
    match kind {
        Kind::Integer(min, max, _) => {
            let Ok(n) = value.trim().parse::<u32>() else {
                return Err(invalid("请输入整数"));
            };
            if !(min..=max).contains(&n) {
                return Err(invalid(&format!("请输入 {min} 到 {max} 之间的整数")));
            }
            Ok(n.to_string())
        }
        Kind::Secret => {
            if value.is_empty() {
                return Ok(String::new());
            }
            if !translate::key_valid(value) {
                return Err(invalid("API Key 格式错误"));
            }
            translate::protect(value)
        }
        _ => Ok(value.trim().to_owned()),
    }
}
fn scale_text(pct: u32) -> String {
    (pct as f32 / 100.).to_string()
}
impl Settings {
    fn new(tab: usize, saved: impl Fn(Notification) + 'static) -> Self {
        let mut s = Self {
            tab,
            sections: vec![],
            current: BTreeMap::new(),
            scroll: 0.,
            live: Default::default(),
            groups: Default::default(),
            hits: vec![],
            extent: 0.,
            reveal: false,
            dragging: false,
            scroll_grab: None,
            pct: 100,
            preview: false,
            installed: prefs::installed(),
            notify: Box::new(saved),
            accepted: Default::default(),
            owner: HWND::default(),
        };
        s.switch(tab);
        s
    }
    fn read(&self, key: &str) -> &str {
        self.current.get(key).map_or("", String::as_str)
    }
    fn rows(&self) -> impl Iterator<Item = &Row> {
        self.sections.iter().flat_map(|s| &s.rows)
    }
    fn row(&self, i: usize) -> &Row {
        self.rows().nth(i).expect("a hit names a row of this page")
    }
    fn order(&self) -> Vec<&'static str> {
        modules::parse(self.current.get(modules::ORDER_PREF).map(String::as_str))
    }
    /// Validate, store and announce one value. Nothing changes on an error.
    fn commit(&mut self, key: &str, value: String) -> Result<()> {
        if self.current.get(key) == Some(&value) {
            return Ok(());
        }
        if self.preview {
            self.current.insert(key.into(), value);
            return Ok(());
        }
        if key.contains("Hotkey") && key != "Screenshot.GameBarHotkey" {
            self.check_key(key, value.parse().unwrap_or(0))?;
        }
        if key.starts_with("Screenshot.") {
            self.check_takeover(key, &value)?;
        }
        match key {
            "AutoStart.Enabled" => prefs::startup(value == "1")?,
            STUDIO => {
                let mut studio = studio_json()?;
                studio["AutoStartAudio"] = serde_json::Value::Bool(value == "1");
                prefs::set(STUDIO, studio)?;
            }
            _ => prefs::set(key, &value)?,
        }
        self.current.insert(key.into(), value);
        if key == theme::PREF && theme::reload() {
            windows_ui::redraw_all();
        }
        if key.starts_with("Translate.") {
            self.accepted.set(true);
        }
        (self.notify)(Notification::Apply(vec![key.to_owned()]));
        Ok(())
    }
    /// Watching a folder inside our own archive would import files forever.
    fn check_takeover(&self, key: &str, value: &str) -> Result<()> {
        let next = |name: &str| if name == key { value } else { self.read(name) }.to_owned();
        if next("Screenshot.ExternalTakeoverEnabled") != "1"
            || !matches!(
                key,
                "Screenshot.ExternalTakeoverEnabled"
                    | "Screenshot.ExternalTakeoverDir"
                    | "Screenshot.RootDir"
            )
        {
            return Ok(());
        }
        let dir = std::path::PathBuf::from(next("Screenshot.ExternalTakeoverDir"));
        if !dir.is_dir() {
            return Err(invalid("外部截图接管目录不存在，请选择实际的截图目录。"));
        }
        if let Ok(target) = std::path::Path::new(&next("Screenshot.RootDir")).canonicalize()
            && dir.canonicalize()?.starts_with(target)
        {
            return Err(invalid("外部截图目录不能位于 OneBox 截图保存目录内"));
        }
        Ok(())
    }
    fn rebuild(&mut self) {
        self.sections = content::page(self.tab, &self.order());
    }
    fn switch(&mut self, tab: usize) {
        self.tab = tab;
        self.scroll = 0.;
        self.scroll_grab = None;
        if !self.preview {
            // The tray and the main window can change the same options.
            self.current.clear();
        }
        if tab == 1 && !self.preview {
            let saved = modules::format_order(&modules::order());
            self.current.insert(modules::ORDER_PREF.into(), saved);
        }
        self.rebuild();
        self.reveal = false;
        self.extent = 0.;
        self.hits.clear();
        self.live = Default::default();
        for row in self.sections.iter().flat_map(|s| &s.rows) {
            if row.key.is_empty() {
                continue;
            }
            self.current.entry(row.key.clone()).or_insert_with(|| {
                if row.key == STUDIO {
                    return (studio_json()
                        .ok()
                        .is_some_and(|v| v["AutoStartAudio"] == true)
                        as u8)
                        .to_string();
                }
                if self.preview
                    && matches!(
                        row.kind,
                        Kind::Secret | Kind::Path | Kind::Text | Kind::Paragraph
                    )
                {
                    return String::new();
                }
                if row.kind == Kind::Path {
                    let path = match row.key.as_str() {
                        "Screenshot.RootDir" => crate::capture::root(),
                        "Screenshot.ExternalTakeoverDir" => crate::screenshot::external_folder(),
                        _ => crate::screenshot::game_folder(),
                    };
                    if let Ok(path) = path {
                        return path.to_string_lossy().into_owned();
                    }
                }
                prefs::get(&row.key).unwrap_or_else(|| row.default.clone())
            });
        }
        if tab == 6 {
            self.current
                .entry(METRICS.into())
                .or_insert_with(|| prefs::get(METRICS).unwrap_or_default());
            let defaults = self
                .read(METRICS)
                .split(';')
                .filter(|s| !s.is_empty())
                .take(3)
                .collect::<Vec<_>>()
                .join(",");
            self.current
                .entry("Metrics.Pinned".into())
                .or_insert_with(|| prefs::get("Metrics.Pinned").unwrap_or(defaults));
            self.groups = Default::default();
            if !self.preview {
                self.live = Rc::new(RefCell::new(Catalog {
                    stream: Some(service::preview()),
                    snapshot: None,
                    loading: true,
                }));
            }
        } else if tab == 0
            && let Ok(v) = self.read("WindowScale.Factor").parse::<f32>()
            && (0.8..=2.).contains(&v)
        {
            self.pct = (v * 100.).round() as u32;
        }
    }
    fn check_key(&self, key: &str, value: u32) -> Result<()> {
        if value == 0 {
            return Ok(());
        }
        if value == desktop::keys::TRANSLATE_KEY || value == crate::studio::config::STOP {
            return Err(invalid("该组合已用于翻译或停止音效"));
        }
        for tab in [1, 3, 4, 5, 7] {
            for r in content::page(tab, &modules::parse(None))
                .into_iter()
                .flat_map(|s| s.rows)
            {
                if r.kind != Kind::Shortcut || r.key == key || r.key == "Screenshot.GameBarHotkey" {
                    continue;
                }
                let used = prefs::get(&r.key).and_then(|s| s.parse().ok());
                if used == Some(value) {
                    return Err(invalid(&format!("快捷键已用于「{}」", r.label)));
                }
            }
        }
        if prefs::device_bindings().iter().any(|(_, k)| *k == value) {
            return Err(invalid("该快捷键已用于切换音频设备"));
        }
        if crate::studio::config::Config::load()
            .sound_effects
            .iter()
            .any(|s| s.hotkey == value)
        {
            return Err(invalid("该快捷键已用于音效板"));
        }
        Ok(())
    }
    fn value(&self, key: &str) -> String {
        if key == "Translate.Key" {
            if self.reveal {
                return translate::unprotect(self.read(key)).unwrap_or_default();
            }
            return if self.read(key).is_empty() {
                String::new()
            } else {
                "••••••••".into()
            };
        }
        self.read(key).to_owned()
    }
    fn detail(&self, row: &Row) -> String {
        match row.key.as_str() {
            "WindowScale.Factor" => {
                let m = desktop::monitor(self.owner).rcMonitor;
                let scale = crate::panel::scale(96, m.right - m.left, m.bottom - m.top, None);
                format!("自动时为 {:.0}%", scale * 100.)
            }
            "AutoStart.Enabled" if self.installed => "登录后在托盘中运行 · OneBoxSvc 已安装".into(),
            "AutoStart.Enabled" => "登录后在托盘中运行 · OneBoxSvc 未安装，将使用注册表启动".into(),
            _ => row.detail.into(),
        }
    }
    fn change(&mut self, f: Frame, i: usize, area: Rect) -> Result<()> {
        let (key, kind) = (self.row(i).key.clone(), self.row(i).kind);
        let old = self.read(&key);
        let next = match kind {
            Kind::Toggle | Kind::Module(..) => {
                if !confirm_clean_option(f.hwnd, &key, old != "1") {
                    return Ok(());
                }
                Some(if old == "1" { "0".into() } else { "1".into() })
            }
            Kind::Font => pages::fonts(f.hwnd, old)?,
            Kind::Text | Kind::Paragraph | Kind::Secret | Kind::Path | Kind::Integer(..) => {
                let secret = kind == Kind::Secret;
                let initial = if secret {
                    translate::unprotect(old)?
                } else {
                    old.to_string()
                };
                if let Some(v) = input::edit(
                    f,
                    area,
                    &initial,
                    secret && !self.reveal,
                    kind == Kind::Paragraph,
                )? && v != initial
                {
                    Some(draft_input(kind, &v)?)
                } else {
                    None
                }
            }
            Kind::Shortcut => {
                let mode = if key == "Screenshot.GameBarHotkey" {
                    input::Shortcut::GameBar
                } else {
                    input::Shortcut::Global
                };
                let Some(code) = input::shortcut(f.hwnd, old.parse().unwrap_or(0), mode)? else {
                    return Ok(());
                };
                if mode != input::Shortcut::GameBar && Some(code) != old.parse().ok() {
                    self.check_key(&key, code)?;
                }
                Some(code.to_string())
            }
            Kind::Link(url) => return desktop::open(url),
            Kind::ClearHistory => {
                if confirm(
                    f.hwnd,
                    "清空剪贴板历史？\n已保存的文本和图片记录会被删除，且无法恢复。",
                ) {
                    (self.notify)(Notification::ClearHistory);
                }
                None
            }
            Kind::PreviewToast => {
                crate::toast::example(
                    f.hwnd,
                    self.read("Screenshot.ToastCompact") == "1",
                    self.read("Screenshot.ToastDurationSeconds")
                        .parse()
                        .unwrap_or(5),
                    self.read("Screenshot.ToastPosition").parse().unwrap_or(0),
                )?;
                None
            }
            Kind::CheckUpdate => {
                (self.notify)(Notification::CheckUpdate);
                None
            }
            _ => None,
        };
        if let Some(value) = next {
            self.commit(&key, value)?;
        }
        Ok(())
    }
    fn set_pct(&mut self, x: f32) {
        let ratio = ui::slider_ratio(render::scale_track(0.), x);
        self.pct = 80 + 5 * (ratio * 24.).round() as u32;
    }

    fn limit(&self) -> f32 {
        (self.extent - (BOTTOM - TOP)).max(0.)
    }
}
pub(crate) fn confirm_clean_option(hwnd: HWND, key: &str, enable: bool) -> bool {
    !enable
        || !machine::disruptive_option(key)
        || confirm(
            hwnd,
            "清理此区域可能导致系统短暂卡顿。启用后，手动清理时不再询问。确定启用？",
        )
}
fn confirm(hwnd: HWND, body: &str) -> bool {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(body),
            w!("OneBox 设置"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}
fn over(f: Frame, r: Rect) -> bool {
    f.over(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
impl Content for Settings {
    fn refresh_ms(&self) -> u32 {
        500
    }
    fn refresh(&mut self) {
        self.live.borrow_mut().refresh();
    }
    fn scroll(&mut self, f: Frame, dir: f32, _: bool, _: bool) {
        if f.x > SIDE {
            self.scroll = (self.scroll - dir * 55.).clamp(0., self.limit());
        }
    }
    fn key(&mut self, _: Frame, key: u32) -> bool {
        let page = BOTTOM - TOP - 40.;
        let limit = self.limit();
        self.scroll = match key {
            0x21 => self.scroll - page,
            0x22 => self.scroll + page,
            0x24 => 0.,
            0x23 => limit,
            0x26 => self.scroll - 36.,
            0x28 => self.scroll + 36.,
            _ => return false,
        }
        .clamp(0., limit);
        true
    }
    fn dragging(&self) -> bool {
        self.dragging || self.scroll_grab.is_some()
    }
    fn drag(&mut self, f: Frame) {
        if let Some(grab) = self.scroll_grab {
            self.scroll =
                ((f.y - TOP - grab) * self.extent / (BOTTOM - TOP)).clamp(0., self.limit());
        } else if self.dragging {
            self.set_pct(f.x);
        }
    }
    fn end_drag(&mut self) {
        self.scroll_grab = None;
        // Resizing the main window on every step would flicker.
        if std::mem::take(&mut self.dragging)
            && let Err(e) = self.commit("WindowScale.Factor", scale_text(self.pct))
        {
            warn(self.owner, &e.message());
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        let view = BOTTOM - TOP;
        if f.over(SIZE.0 - 18., TOP, 18., view) && self.limit() > 0. {
            let ratio = view / self.extent;
            let delta = f.y - TOP - self.scroll * ratio;
            let h = view * ratio;
            self.scroll_grab = Some(if (0.0..=h).contains(&delta) {
                delta
            } else {
                h / 2.
            });
            self.drag(f);
        } else if f.x <= SIDE {
            let hit = (0..PAGES.len()).find(|&i| i != self.tab && over(f, render::nav(i)));
            if let Some(tab) = hit {
                self.switch(tab);
            }
        } else if (TOP..BOTTOM).contains(&f.y)
            && let Some((area, action)) = self.hits.iter().rev().copied().find(|(r, _)| over(f, *r))
        {
            match action {
                Op::Field(i) => {
                    let native = matches!(
                        self.row(i).kind,
                        Kind::Text
                            | Kind::Paragraph
                            | Kind::Secret
                            | Kind::Integer(..)
                            | Kind::Path
                    );
                    if native && (area.top < TOP || area.bottom > BOTTOM) {
                        self.scroll = (self.scroll
                            + (area.top - TOP - 8.).min(0.)
                            + (area.bottom - BOTTOM + 8.).max(0.))
                        .clamp(0., self.limit());
                    } else {
                        self.change(f, i, area)?;
                    }
                }
                Op::Browse(i) => {
                    if let Some(s) = launcher::choose(f.hwnd, true)? {
                        let key = self.row(i).key.clone();
                        self.commit(&key, s)?;
                    }
                }
                Op::Clear(i) => {
                    let key = self.row(i).key.clone();
                    self.commit(&key, "0".into())?;
                }
                Op::Reveal => {
                    if !self.reveal {
                        translate::unprotect(self.read("Translate.Key"))?;
                    }
                    self.reveal = !self.reveal;
                }
                Op::Corner(n) => self.commit("Screenshot.ToastPosition", n.to_string())?,
                Op::Theme(n) => self.commit(theme::PREF, theme::CHOICES[n].0.into())?,
                Op::Move(from, down) => {
                    let to = if down {
                        from + 1
                    } else {
                        from.saturating_sub(1)
                    };
                    let next = modules::moved(&self.order(), from, to);
                    self.commit(modules::ORDER_PREF, modules::format_order(&next))?;
                    self.rebuild();
                }
                Op::Auto => {
                    let auto = self.read("WindowScale.Factor").parse().unwrap_or(0f32) == 0.;
                    let next = if auto {
                        scale_text(self.pct)
                    } else {
                        "0".into()
                    };
                    self.commit("WindowScale.Factor", next)?;
                }
                Op::Slider => {
                    self.dragging = true;
                    self.set_pct(f.x);
                }
                _ => self.metric_action(f, action)?,
            }
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        self.draw_sidebar(c, f);
        let mut hits = Vec::new();
        let mut height = 0.;
        c.clip(rect(LEFT - 1., TOP, WIDTH + 2., BOTTOM - TOP), || {
            height = self.draw_page(c, f, &mut hits);
        });
        self.hits = hits;
        self.extent = height;
        if self.scroll > self.limit() {
            self.scroll = self.limit();
            self.draw(c, f);
            return;
        }
        let track = rect(SIZE.0 - 11., TOP + 2., 4., BOTTOM - TOP - 4.);
        ui::scrollbar(c, track, self.scroll, self.extent);
    }
}
fn warn(hwnd: HWND, body: &str) {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(body),
            w!("OneBox 设置"),
            MB_OK | MB_ICONWARNING,
        );
    }
}
// The editor, tray and main window all open the same tabs. Delivery goes
// back to the main STA even when a translation prompt has a different owner.
#[derive(Clone)]
struct Host {
    main: HWND,
    notify: Rc<dyn Fn(Notification)>,
}
thread_local! {static HOST:RefCell<Option<Host>>=const{RefCell::new(None)};}
pub fn attach(main: HWND, notify: impl Fn(Notification) + 'static) {
    HOST.replace(Some(Host {
        main,
        notify: Rc::new(notify),
    }));
}
fn dialog(tab: usize) -> Result<Settings> {
    let host = HOST
        .with_borrow(Clone::clone)
        .ok_or_else(|| Error::from(E_FAIL))?;
    let mut settings = Settings::new(tab, move |keys| (host.notify)(keys));
    settings.owner = host.main;
    Ok(settings)
}
pub fn open(owner: HWND, tab: usize) -> Result<()> {
    windows_ui::open(owner, "OneBox 设置", SIZE.0, SIZE.1, dialog(tab)?)?;
    Ok(())
}
pub fn translation(owner: HWND) -> Result<bool> {
    let settings = dialog(3)?;
    let accepted = settings.accepted.clone();
    windows_ui::modal(owner, "OneBox 设置", SIZE.0, SIZE.1, settings)?;
    Ok(accepted.get())
}
#[cfg(test)]
pub(crate) fn screenshot(
    dir: &std::path::Path,
    snapshot: Snapshot,
    metrics: &[&str],
) -> Result<()> {
    let mut ui = Settings::new(0, |_| panic!("screenshots must not persist settings"));
    ui.preview = true;
    ui.switch(6);
    ui.live.borrow_mut().snapshot = Some(snapshot);
    ui.current.insert(METRICS.into(), metrics.join(";"));
    ui.current.insert(PINNED.into(), metrics[..3].join(","));
    let defaults: Vec<_> = ui
        .rows()
        .map(|r| (r.key.clone(), r.default.clone()))
        .collect();
    ui.current.extend(defaults);
    windows_ui::preview(
        &dir.join("performance.bmp"),
        SIZE.0 as i32,
        SIZE.1 as i32,
        ui,
    )
}
pub fn preview(dir: &std::path::Path, snapshot: Option<Snapshot>) -> Result<()> {
    for (i, name) in [
        "settings",
        "settings-modules",
        "settings-memory",
        "settings-translate",
        "settings-screenshot",
        "settings-clipboard",
        "settings-performance",
        "settings-studio",
        "settings-about",
    ]
    .iter()
    .enumerate()
    {
        let mut ui = Settings::new(0, |_| {});
        ui.preview = true;
        ui.switch(i);
        if i == 6 {
            ui.live.borrow_mut().snapshot = snapshot.clone();
            picker::preview(dir, &ui)?;
        }
        windows_ui::preview(
            &dir.join(format!("{name}.bmp")),
            SIZE.0 as i32,
            SIZE.1 as i32,
            ui,
        )?;
        if matches!(i, 2 | 4 | 6) {
            let mut other = Settings::new(0, |_| {});
            other.preview = true;
            other.switch(i);
            other.scroll = 10000.;
            let file = match i {
                2 => "settings-memory-areas",
                4 => "settings-game",
                _ => {
                    other.live.borrow_mut().snapshot = snapshot.clone();
                    other.metric_action(Frame::default(), Op::Filter(2))?;
                    "settings-fans"
                }
            };
            windows_ui::preview(
                &dir.join(format!("{file}.bmp")),
                SIZE.0 as i32,
                SIZE.1 as i32,
                other,
            )?;
        }
    }
    input::preview_key(dir)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_disruptive_areas_need_confirmation_when_enabled() {
        let page = content::page(2, &modules::parse(None));
        let areas = &page[1].rows;
        assert_eq!(areas.len(), 7);
        assert_eq!(
            areas.iter().filter(|r| r.label == "已修改页列表").count(),
            1
        );
        for row in areas {
            let risky = matches!(
                row.key.as_str(),
                "Clean.StandbyList" | prefs::FLUSH_MODIFIED
            );
            assert_eq!(machine::disruptive_option(&row.key), risky);
            assert_eq!(row.default == "0", risky);
            assert!(confirm_clean_option(HWND::default(), &row.key, false));
        }
    }
    #[test]
    fn validate_bounds_and_preserve_selector() {
        let kind = Kind::Integer(500, 60000, "ms");
        assert!(draft_input(kind, "499").is_err());
        assert!(draft_input(kind, "60001").is_err());
        assert!(draft_input(kind, "1e3").is_err());
        assert_eq!(draft_input(kind, " 500 ").unwrap(), "500");
        assert_eq!(present_metric("Fan|A|sensor|转速|fan"), "转速");
        assert_eq!(present_metric("Fan|A|sensor"), "sensor");
        assert_eq!(metrics("a;b;;").len(), 2);
    }
    #[test]
    fn scale_steps_and_reserved_shortcuts_match_the_original() {
        let mut ui = Settings::new(0, |_| panic!());
        let r = render::scale_track(0.);
        for (x, pct) in [
            (r.left - 50., 80),
            (r.left, 80),
            ((r.left + r.right) / 2., 140),
            (r.right, 200),
            (r.right + 50., 200),
        ] {
            ui.set_pct(x);
            assert_eq!(ui.pct, pct);
        }
        assert!(
            ui.check_key("Clipboard.Hotkey", desktop::keys::TRANSLATE_KEY)
                .is_err()
        );
        assert!(
            ui.check_key("Clipboard.Hotkey", crate::studio::config::STOP)
                .is_err()
        );
        assert!(ui.check_key("Clipboard.Hotkey", 0).is_ok());
    }
    #[test]
    fn sections_and_pins_can_be_operated_without_changing_user_preferences() {
        let mut ui = Settings::new(0, |_| panic!());
        ui.preview = true;
        ui.switch(6);
        let cpu = "Temperature|Ryzen|Package|CPU|cpu";
        let fan = "Fan|Nuvoton|Fan 1|CFan|fan";
        ui.current.insert(METRICS.into(), format!("{cpu};{fan}"));
        ui.current.insert(PINNED.into(), cpu.into());
        let size = windows::Win32::Foundation::SIZE { cx: 780, cy: 640 };
        let mut canvas = Canvas::new(size).unwrap();
        let frame = Frame {
            width: SIZE.0,
            height: SIZE.1,
            x: -1.,
            y: -1.,
            ..Default::default()
        };
        let mut render = |ui: &mut Settings| {
            canvas.begin(size, 1.).unwrap();
            ui.draw(&canvas, frame);
            canvas.blit(canvas.dc()).unwrap();
        };
        let click = |ui: &mut Settings, op: Op| {
            let (r, _) = ui.hits.iter().find(|(_, o)| *o == op).unwrap();
            let (x, y) = ((r.left + r.right) / 2., (r.top + r.bottom) / 2.);
            assert!((TOP..BOTTOM).contains(&y));
            ui.click(Frame { x, y, ..frame }).unwrap();
        };
        render(&mut ui);
        click(&mut ui, Op::Pin(1));
        assert_eq!(ui.read(PINNED), format!("{cpu},{fan}"));
        click(&mut ui, Op::Filter(2));
        render(&mut ui);
        assert!(!ui.hits.iter().any(|(_, o)| *o == Op::Pin(0)));
        click(&mut ui, Op::Group(5));
        render(&mut ui);
        assert!(!ui.hits.iter().any(|(_, o)| *o == Op::More(1)));
        ui.switch(4);
        render(&mut ui);
        click(&mut ui, Op::Corner(3));
        assert_eq!(ui.read("Screenshot.ToastPosition"), "3");
        ui.switch(5);
        ui.commit("Clipboard.Hotkey", (2 << 16 | 39).to_string())
            .unwrap();
        render(&mut ui);
        click(&mut ui, Op::Clear(0));
        assert_eq!(ui.read("Clipboard.Hotkey"), "0");
    }
    #[test]
    fn a_change_is_kept_across_tabs_and_an_unchanged_value_is_not_applied() {
        let mut ui = Settings::new(1, |_| panic!("unexpected persistence"));
        let original = ui.read("UI.ShowPower").to_owned();
        ui.commit("UI.ShowPower", original.clone()).unwrap();
        ui.preview = true;
        let opposite = if original == "1" { "0" } else { "1" };
        ui.commit("UI.ShowPower", opposite.into()).unwrap();
        ui.switch(2);
        ui.switch(1);
        assert_eq!(ui.read("UI.ShowPower"), opposite);
    }
    #[test]
    fn cards_move_one_step_and_every_key_appears_once() {
        let mut ui = Settings::new(0, |_| panic!());
        ui.preview = true;
        ui.current.insert(
            modules::ORDER_PREF.into(),
            modules::format_order(&modules::parse(None)),
        );
        ui.switch(1);
        let before = ui.order();
        let next = modules::moved(&before, 0, 1);
        ui.commit(modules::ORDER_PREF, modules::format_order(&next))
            .unwrap();
        ui.rebuild();
        assert_eq!(ui.order()[..2], [before[1], before[0]]);
        assert_eq!(ui.row(0).key, modules::pref(before[1]));
        let mut seen = HashSet::new();
        for tab in 0..PAGES.len() {
            for row in content::page(tab, &before).iter().flat_map(|s| &s.rows) {
                assert!(
                    row.key.is_empty() || seen.insert(row.key.clone()),
                    "{}",
                    row.key
                );
            }
        }
    }
}
