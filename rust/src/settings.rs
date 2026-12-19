//! Each page saves its own fields on OK. Metric list and pin commands take
//! effect immediately, just like the original SettingsDialog.
mod pages;
mod performance;
mod picker;
use crate::drawing::Rect;
use crate::{
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, rect},
    input, launcher, machine, prefs, service, translate,
    windows_ui::{self, Content, Frame},
    wire::Snapshot,
};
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
const TABS: [&str; 9] = [
    "常规",
    "板块",
    "内存",
    "翻译",
    "截图",
    "剪贴板",
    "性能",
    "OneMic",
    "关于",
];
const CORNERS: [&str; 4] = ["右下角", "左下角", "右上角", "左上角"];
const TEXT: u32 = 0xf2f1fa;
const SOFT: u32 = 0xa9a6c4;
const CARD: u32 = 0x211e2c;
const PRIMARY: u32 = 0x8e8cd8;
const STUDIO: &str = "AudioStudio.Settings";
pub enum Notification {
    Apply(Vec<String>),
    ClearHistory,
    CheckUpdate,
}
const METRICS: &str = "Monitor.Metrics";

#[derive(Clone, Copy)]
enum Kind {
    CheckUpdate,
    ReadOnly,
    Caption,
    Toggle,
    Integer(u32, u32, &'static str),
    Scale,
    Text,
    Secret,
    Path,
    Shortcut,
    Corner,
    ClearHistory,
    PreviewToast,
    Link(&'static str),
}
use Kind::*;
struct Row {
    label: String,
    key: String,
    kind: Kind,
    default: String,
}
impl Row {
    fn new(name: &str, key: &str, kind: Kind, default: impl ToString) -> Self {
        Self {
            label: name.into(),
            key: key.into(),
            kind,
            default: default.to_string(),
        }
    }
}
fn caption(name: &str) -> Row {
    Row::new(name, "", Caption, "")
}
fn toggle(name: &str, key: &str, default: bool) -> Row {
    Row::new(name, key, Toggle, default as u8)
}
fn shortcut(name: &str, key: &str) -> Row {
    Row::new(name, key, Shortcut, 0)
}
fn number(name: &str, key: &str, range: (u32, u32), suffix: &'static str, default: u32) -> Row {
    Row::new(name, key, Integer(range.0, range.1, suffix), default)
}
fn page(index: usize) -> Vec<Row> {
    match index {
        0 => vec![
            caption("外观"),
            Row::new("界面字体", "App.FontFamily", Text, "Microsoft YaHei UI"),
            Row::new("界面缩放", "WindowScale.Factor", Scale, "0"),
            caption("窗口"),
            toggle("窗口置顶", "Topmost", false),
            toggle("锁定位置", "LockPosition", false),
            caption("自动折叠"),
            toggle("启用自动折叠", "AutoCollapse", true),
            number("鼠标离开后折叠", "AutoCollapseDelay", (0, 86400), "秒", 8),
            toggle("手动折叠后仍允许悬停展开", "AutoExpandAfterManual", false),
            caption("启动"),
            toggle("开机自启", "AutoStart.Enabled", prefs::starts()),
        ],
        1 => {
            let mut rows = vec![caption("悬浮窗显示的板块")];
            for (name, k) in [
                ("性能趋势", "Temp"),
                ("电源计划", "Power"),
                ("音频输出", "Audio"),
                ("OneMic", "OneMic"),
                ("内存清理", "Mem"),
                ("翻译", "Translate"),
                ("快捷启动", "Launcher"),
                ("剪贴板历史", "Clipboard"),
                ("截图文件夹", "Gallery"),
            ] {
                rows.push(toggle(name, &format!("UI.Show{k}"), true));
            }
            rows.extend([
                caption("快捷键"),
                shortcut("循环切换音频输出", "Audio.CycleHotkey"),
                shortcut("循环切换电源计划", "Power.CycleHotkey"),
            ]);
            rows
        }
        2 => {
            let mut rows = vec![
                caption("自动清理"),
                toggle("启用自动清理", "AutoCleanEnabled", false),
                toggle("按内存占用率清理", "AutoCleanByThreshold", true),
                number("占用率达到", "AutoCleanThreshold", (1, 100), "%", 80),
                toggle("定时清理", "AutoCleanByTime", true),
                number("清理间隔", "AutoCleanMinutes", (1, 525600), "分钟", 30),
                toggle("自动清理时允许危险项", "AutoCleanAllowFreezes", false),
                caption("要清理的内存区域"),
            ];
            for (key, name, flag) in machine::CLEAN_AREAS {
                rows.push(toggle(name, key, flag & machine::DISRUPTIVE == 0));
            }
            rows
        }
        3 => vec![
            caption("百度大模型翻译 API"),
            Row::new("API Key", "Translate.Key", Secret, ""),
            Row::new("APPID（可选）", "Translate.AppId", Text, ""),
            Row::new("翻译指令（可选）", "Translate.Instruction", Text, ""),
            caption("快捷键"),
            Row::new("翻译剪贴板文本", "", ReadOnly, "Ctrl+Shift+T"),
            shortcut("框选图片翻译", "Screenshot.ImageTranslateHotkey"),
        ],
        4 => vec![
            caption("基本"),
            shortcut("截图快捷键", "Screenshot.Hotkey"),
            Row::new("保存位置", "Screenshot.RootDir", Path, ""),
            caption("截图通知"),
            Row::new("弹出位置", "Screenshot.ToastPosition", Corner, 0),
            number(
                "显示时间",
                "Screenshot.ToastDurationSeconds",
                (1, 30),
                "秒",
                5,
            ),
            toggle("缩略版通知", "Screenshot.ToastCompact", false),
            toggle(
                "避免通知被再次截图截入",
                "Screenshot.ToastExcludeFromCapture",
                true,
            ),
            Row::new("", "", PreviewToast, "预览通知"),
            caption("游戏截图"),
            toggle("启用 Game Bar 截图回退", "Screenshot.GameBarEnabled", false),
            Row::new("截图读取位置", "Screenshot.GameBarDir", Path, ""),
            shortcut("Game Bar 截图快捷键", "Screenshot.GameBarHotkey"),
            toggle(
                "启用外部截图接管",
                "Screenshot.ExternalTakeoverEnabled",
                false,
            ),
            Row::new(
                "官方截图保存目录",
                "Screenshot.ExternalTakeoverDir",
                Path,
                "",
            ),
        ],
        5 => vec![
            shortcut("打开剪贴板历史", "Clipboard.Hotkey"),
            Row::new("保留最近 20 条", "", ClearHistory, "清空历史"),
        ],
        6 => vec![
            number("刷新间隔", "Temp.IntervalMs", (500, 60000), "ms", 1000),
            number("高温警告", "Temp.WarnC", (1, i32::MAX as u32), "°C", 80),
            number("超高温", "Temp.CriticalC", (1, i32::MAX as u32), "°C", 95),
        ],
        7 => vec![
            toggle("OneBox 启动后自动共享", STUDIO, false),
            caption("全局快捷键"),
            shortcut("切换降噪", "AudioStudio.Hotkey.Denoise"),
            shortcut("切换均衡器", "AudioStudio.Hotkey.Eq"),
            shortcut("切换 BGM", "AudioStudio.Hotkey.Music"),
            shortcut("炸麦音效", "AudioStudio.Hotkey.Explode"),
            shortcut("切换监听", "AudioStudio.Hotkey.Monitor"),
        ],
        _ => vec![
            Row::new("", "", CheckUpdate, "检查更新"),
            Row::new(
                "",
                "",
                Link("https://github.com/OneT1er/OneBox"),
                "GitHub 主页",
            ),
        ],
    }
}

const PINNED: &str = "Metrics.Pinned";
const TOP: f32 = 44.;
const BOTTOM: f32 = 640.;
const WIDTH: f32 = 386.;
const LEFT: f32 = 156.;
const RAISED: u32 = 0x2b2839;
const BG: u32 = 0x17151f;
const BORDER: u32 = 0x39354b;
const DISABLED: u32 = 0x827e9b;
const WARN: u32 = 0xffb875;
const DANGER: u32 = 0xff818c;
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
    Expand(usize),
    Corner(usize),
    Auto,
    Slider,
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
    rows: Vec<Row>,
    current: BTreeMap<String, String>,
    changes: BTreeMap<String, String>,
    scroll: f32,
    live: Live,
    groups: performance::Groups,
    hits: Vec<(Rect, Op)>,
    extent: f32,
    reveal: bool,
    expanded: [bool; 2],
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
        Integer(min, max, _) => {
            let Ok(n) = value.trim().parse::<u32>() else {
                return Err(invalid("请输入整数"));
            };
            if !(min..=max).contains(&n) {
                return Err(invalid(&format!("请输入 {min} 到 {max} 之间的整数")));
            }
            Ok(n.to_string())
        }
        Secret => {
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
impl Settings {
    fn new(tab: usize, saved: impl Fn(Notification) + 'static) -> Self {
        let mut s = Self {
            tab,
            rows: vec![],
            current: BTreeMap::new(),
            changes: BTreeMap::new(),
            scroll: 0.,
            live: Default::default(),
            groups: Default::default(),
            hits: vec![],
            extent: 0.,
            reveal: false,
            expanded: [false; 2],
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
        self.changes
            .get(key)
            .or_else(|| self.current.get(key))
            .map_or("", String::as_str)
    }
    fn put(&mut self, key: &str, value: String) {
        if self.current.get(key) == Some(&value) {
            self.changes.remove(key);
        } else {
            self.changes.insert(key.into(), value);
        }
    }
    fn switch(&mut self, tab: usize) {
        self.tab = tab;
        self.scroll = 0.;
        self.scroll_grab = None;
        self.rows = page(tab);
        self.reveal = false;
        self.extent = 0.;
        self.hits.clear();
        self.live = Default::default();
        for row in &self.rows {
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
                    && matches!(row.kind, Secret | Path | Text)
                    && row.key != "App.FontFamily"
                {
                    return String::new();
                }
                if matches!(row.kind, Path) {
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
            for r in page(tab) {
                if !matches!(r.kind, Shortcut)
                    || r.key == key
                    || r.key == "Screenshot.GameBarHotkey"
                {
                    continue;
                }
                let used = (self.tab == tab)
                    .then(|| self.changes.get(&r.key).cloned())
                    .flatten()
                    .or_else(|| prefs::get(&r.key))
                    .and_then(|s| s.parse().ok());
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
    fn change(&mut self, f: Frame, i: usize, area: Rect) -> Result<()> {
        let row = &self.rows[i];
        let key = row.key.clone();
        let old = self.read(&key);
        let next = match row.kind {
            Toggle => {
                if !confirm_clean_option(f.hwnd, &key, old != "1") {
                    return Ok(());
                }
                Some(if old == "1" { "0".into() } else { "1".into() })
            }
            Text if key == "App.FontFamily" => pages::fonts(f.hwnd, old)?,
            Text | Secret | Path | Integer(..) => {
                let secret = matches!(row.kind, Secret);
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
                    key == "Translate.Instruction",
                )? && v != initial
                {
                    Some(draft_input(row.kind, &v)?)
                } else {
                    None
                }
            }
            Shortcut => {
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

            Link(url) => return desktop::open(url),
            ClearHistory => {
                if confirm(
                    f.hwnd,
                    "清空剪贴板历史？\n已保存的文本和图片记录会被删除，且无法恢复。",
                ) {
                    (self.notify)(Notification::ClearHistory);
                }
                None
            }
            PreviewToast => {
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
            CheckUpdate => {
                (self.notify)(Notification::CheckUpdate);
                None
            }
            _ => None,
        };
        if let Some(value) = next {
            self.put(&key, value);
        }
        Ok(())
    }
    fn set_pct(&mut self, x: f32) {
        self.pct = 80 + 5 * (((x - 316.) / 110.).clamp(0., 1.) * 24.).round() as u32;
        self.put("WindowScale.Factor", (self.pct as f32 / 100.).to_string());
    }

    fn apply(&self) -> Result<()> {
        if self.preview {
            return Ok(());
        }
        let changes: BTreeMap<_, _> = self
            .rows
            .iter()
            .filter_map(|r| self.changes.get(&r.key).map(|v| (r.key.clone(), v)))
            .collect();
        if self.tab == 4 && self.read("Screenshot.ExternalTakeoverEnabled") == "1" {
            let dir = std::path::Path::new(self.read("Screenshot.ExternalTakeoverDir"));
            if !dir.is_dir() {
                return Err(invalid("外部截图接管目录不存在，请选择实际的截图目录。"));
            }
            let root = std::path::Path::new(self.read("Screenshot.RootDir"));
            if let Ok(target) = root.canonicalize()
                && dir.canonicalize()?.starts_with(target)
            {
                return Err(invalid("外部截图目录不能位于 OneBox 截图保存目录内"));
            }
        }
        for (key, value) in &changes {
            if key.contains("Hotkey") && key != "Screenshot.GameBarHotkey" {
                self.check_key(key, value.parse().unwrap_or(0))?;
            }
        }
        for (key, value) in &changes {
            match key.as_str() {
                "AutoStart.Enabled" => prefs::startup(value.as_str() == "1")?,
                STUDIO => {
                    let mut studio = studio_json()?;
                    studio["AutoStartAudio"] = serde_json::Value::Bool(value.as_str() == "1");
                    prefs::set(STUDIO, studio)?;
                }
                _ => prefs::set(key, value)?,
            }
        }
        (self.notify)(Notification::Apply(changes.into_keys().collect()));
        Ok(())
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
fn nav_y(i: usize) -> f32 {
    if i == 8 { 651. } else { 45. + i as f32 * 38. }
}
fn over(f: Frame, r: Rect) -> bool {
    f.over(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
fn field(c: &Canvas, f: Frame, r: Rect, s: &str) {
    c.fill(r, 6., if over(f, r) { PRIMARY } else { BORDER });
    c.fill(
        rect(
            r.left + 1.,
            r.top + 1.,
            r.right - r.left - 2.,
            r.bottom - r.top - 2.,
        ),
        5.,
        BG,
    );
    let multi = r.bottom - r.top > 40.;
    c.text(
        s,
        rect(
            r.left + 8.,
            r.top + if multi { 5. } else { 0. },
            r.right - r.left - 16.,
            r.bottom - r.top - if multi { 10. } else { 0. },
        ),
        if multi { Paragraph } else { Label },
        Left,
        TEXT,
    );
}
impl Content for Settings {
    fn refresh_ms(&self) -> u32 {
        500
    }
    fn refresh(&mut self) {
        self.live.borrow_mut().refresh();
    }
    fn scroll(&mut self, f: Frame, dir: f32, _: bool, _: bool) {
        if f.x >= 148. {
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
        self.dragging = false;
        self.scroll_grab = None;
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.over(374., 652., 80., 32.) && self.tab != 8 {
            self.apply()?;
            self.accepted.set(self.tab == 3);
            windows_ui::close(f.hwnd);
        } else if f.over(462., 652., 80., 32.) {
            windows_ui::close(f.hwnd);
        } else if f.over(544., TOP, 13., BOTTOM - TOP) && self.limit() > 0. {
            let ratio = (BOTTOM - TOP) / self.extent;
            let delta = f.y - TOP - self.scroll * ratio;
            let h = (BOTTOM - TOP) * ratio;
            self.scroll_grab = Some(if (0.0..=h).contains(&delta) {
                delta
            } else {
                h / 2.
            });
            self.drag(f);
        } else if f.x < 148. {
            for i in 0..TABS.len() {
                if i != self.tab && f.over(8., nav_y(i), 140., 36.) {
                    self.switch(i);
                    break;
                }
            }
        } else if (TOP..BOTTOM).contains(&f.y)
            && let Some((area, action)) = self.hits.iter().rev().copied().find(|(r, _)| over(f, *r))
        {
            match action {
                Op::Field(i) => {
                    if matches!(self.rows[i].kind, Text | Secret | Integer(..) | Path)
                        && (area.top < TOP || area.bottom > BOTTOM)
                    {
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
                        self.put(&self.rows[i].key.clone(), s);
                    }
                }
                Op::Clear(i) => self.put(
                    &self.rows[i].key.clone(),
                    if matches!(self.rows[i].kind, Shortcut) {
                        "0".into()
                    } else {
                        String::new()
                    },
                ),
                Op::Reveal => {
                    if !self.reveal {
                        translate::unprotect(self.read("Translate.Key"))?;
                    }
                    self.reveal = !self.reveal;
                }
                Op::Corner(n) => self.put("Screenshot.ToastPosition", n.to_string()),
                Op::Expand(n) => self.expanded[n] = !self.expanded[n],
                Op::Auto => {
                    let n = if self.read("WindowScale.Factor").parse().unwrap_or(0f32) > 0. {
                        0.
                    } else {
                        self.pct as f32 / 100.
                    };
                    self.put("WindowScale.Factor", n.to_string());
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
        f.header(c, "Settings", "OneBox 设置");
        for (i, label) in TABS.iter().enumerate() {
            let y = nav_y(i);
            let r = rect(8., y, 140., 36.);
            if i == self.tab {
                c.fill(r, 8., RAISED);
                c.fill(rect(18., y + 15., 6., 6.), 3., PRIMARY);
            } else if over(f, r) {
                c.fill(r, 8., CARD);
            }
            c.text(
                label,
                rect(32., y, 110., 36.),
                if i == self.tab { Heading } else { Label },
                Left,
                if i == self.tab { TEXT } else { SOFT },
            );
        }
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
        if self.limit() > 0. {
            let ratio = (BOTTOM - TOP) / self.extent;
            c.fill(
                rect(548., TOP + self.scroll * ratio, 4., (BOTTOM - TOP) * ratio),
                2.,
                0x6f6b8c,
            );
        }
        c.line((LEFT, BOTTOM), (542., BOTTOM), 1., 0x2e2a3e);
        if self.tab != 8 {
            f.button(c, rect(374., 652., 80., 32.), "确定", true);
        }
        f.button(
            c,
            rect(462., 652., 80., 32.),
            if self.tab == 8 { "关闭" } else { "取消" },
            false,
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
    windows_ui::open(owner, "OneBox 设置", 560., 700., dialog(tab)?)?;
    Ok(())
}
pub fn translation(owner: HWND) -> Result<bool> {
    let settings = dialog(3)?;
    let accepted = settings.accepted.clone();
    windows_ui::modal(owner, "OneBox 设置", 560., 700., settings)?;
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
    for field in &ui.rows {
        ui.current.insert(field.key.clone(), field.default.clone());
    }
    windows_ui::preview(&dir.join("performance.bmp"), 560, 700, ui)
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
        windows_ui::preview(&dir.join(format!("{name}.bmp")), 560, 700, ui)?;
        if matches!(i, 2 | 4 | 6) {
            let mut other = Settings::new(0, |_| {});
            other.preview = true;
            other.switch(i);
            other.scroll = 10000.;
            let file = match i {
                2 => "settings-memory-areas",
                4 => {
                    other.expanded = [true, true];
                    "settings-game"
                }
                _ => {
                    other.live.borrow_mut().snapshot = snapshot.clone();
                    other.metric_action(Frame::default(), Op::Filter(2))?;
                    "settings-fans"
                }
            };
            windows_ui::preview(&dir.join(format!("{file}.bmp")), 560, 700, other)?;
        }
    }
    input::preview_key(dir)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_disruptive_areas_need_confirmation_when_enabled() {
        let rows = page(2);
        let areas = &rows[8..];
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
        let kind = Integer(500, 60000, "ms");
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
        for (x, pct) in [
            (260., 80),
            (316., 80),
            (371., 140),
            (426., 200),
            (472., 200),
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
        let size = SIZE { cx: 560, cy: 700 };
        let mut canvas = Canvas::new(size).unwrap();
        let frame = Frame {
            width: 560.,
            height: 700.,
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
        click(&mut ui, Op::Expand(0));
        ui.key(frame, 0x23);
        render(&mut ui);
        assert!(ui.expanded[0]);
        ui.switch(5);
        ui.put("Clipboard.Hotkey", (2 << 16 | 39).to_string());
        render(&mut ui);
        click(&mut ui, Op::Clear(0));
        assert_eq!(ui.read("Clipboard.Hotkey"), "0");
    }
    #[test]
    fn changes_remain_staged_across_tabs() {
        let mut ui = Settings::new(1, |_| panic!("unexpected persistence"));
        let original = ui.read("UI.ShowPower").to_owned();
        let opposite = if original == "1" { "0" } else { "1" };
        ui.put("UI.ShowPower", opposite.into());
        ui.switch(2);
        ui.switch(1);
        assert_eq!(ui.read("UI.ShowPower"), opposite);
        ui.put("UI.ShowPower", original);
        assert!(ui.changes.is_empty());
    }
}
