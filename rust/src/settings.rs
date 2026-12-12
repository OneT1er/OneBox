//! Settings tabs follow SettingsDialog's navigation order. Draft preferences
//! are committed only on OK. Cancel and close never apply the draft.
use crate::{
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, rect},
    input::{self, Field},
    launcher, machine, prefs, service, translate,
    windows_ui::{self, Content, Frame},
    wire::Snapshot,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::mpsc::{self, Receiver},
    thread,
};
use windows::{
    Win32::Foundation::*,
    core::{Error, Result},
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
pub const UPDATE_MESSAGE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 14;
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
    Add,
    Metric(usize),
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
    fn height(&self) -> f32 {
        if matches!(self.kind, Caption) {
            30.
        } else {
            44.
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
                toggle(
                    "自动清理时允许可能卡顿的项目",
                    "AutoCleanAllowFreezes",
                    false,
                ),
                caption("要清理的内存区域"),
            ];
            for (i, (key, name)) in machine::CLEAN_KEYS.iter().enumerate() {
                let safe = machine::DISRUPTIVE & (1 << i) == 0;
                let label = if safe {
                    name.to_string()
                } else {
                    format!("{name}（可能卡顿）")
                };
                rows.push(toggle(&label, &format!("Clean.{key}"), safe));
            }
            rows
        }
        3 => vec![
            caption("百度翻译"),
            Row::new("App ID", "Translate.AppId", Text, ""),
            Row::new("API Key", "Translate.Key", Secret, ""),
            Row::new("翻译指令", "Translate.Instruction", Text, ""),
            caption("图片翻译"),
            shortcut("框选图片翻译", "Screenshot.ImageTranslateHotkey"),
            caption("文本翻译"),
            Row::new("翻译剪贴板文本", "", ReadOnly, "Ctrl+Shift+T"),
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
            caption("剪贴板历史"),
            shortcut("打开剪贴板历史", "Clipboard.Hotkey"),
        ],
        6 => vec![
            caption("刷新和温度阈值"),
            number("刷新间隔", "Temp.IntervalMs", (500, 60000), "ms", 1000),
            number("高温警告", "Temp.WarnC", (1, 300), "°C", 80),
            number("超高温", "Temp.CriticalC", (1, 300), "°C", 95),
            toggle("显示性能趋势入口", "Perf.ShowChart", true),
            caption("监控指标"),
            Row::new("添加传感器", "", Add, "＋ 添加"),
        ],
        7 => vec![
            caption("启动"),
            toggle("OneBox 启动后自动共享", STUDIO, false),
            caption("全局快捷键"),
            shortcut("切换降噪", "AudioStudio.Hotkey.Denoise"),
            shortcut("切换均衡器", "AudioStudio.Hotkey.Eq"),
            shortcut("切换 BGM", "AudioStudio.Hotkey.Music"),
            shortcut("炸麦音效", "AudioStudio.Hotkey.Explode"),
            shortcut("切换监听", "AudioStudio.Hotkey.Monitor"),
        ],
        _ => vec![
            caption("OneBox"),
            Row::new(
                "版本",
                "",
                ReadOnly,
                concat!("v", env!("CARGO_PKG_VERSION"), " · Rust 开发版"),
            ),
            Row::new("作者", "", ReadOnly, "OneT1er"),
            Row::new("软件更新", "", CheckUpdate, "检查更新"),
            Row::new(
                "项目主页",
                "",
                Link("https://github.com/OneT1er/OneBox"),
                "GitHub ↗",
            ),
            Row::new(
                "更新日志",
                "",
                Link("https://github.com/OneT1er/OneBox/releases"),
                "查看发布记录 ↗",
            ),
            Row::new(
                "问题反馈",
                "",
                Link("https://github.com/OneT1er/OneBox/issues"),
                "提交反馈 ↗",
            ),
        ],
    }
}

struct Settings {
    owner: HWND,
    tab: usize,
    rows: Vec<Row>,
    current: BTreeMap<String, String>,
    changes: BTreeMap<String, String>,
    scroll: f32,
    catalog: Option<Receiver<Option<Snapshot>>>,
    snapshot: Option<Snapshot>,
    loading: bool,
    saved: Box<dyn Fn(Vec<String>)>,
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
    fn new(tab: usize, saved: impl Fn(Vec<String>) + 'static) -> Self {
        let mut s = Self {
            tab,
            rows: vec![],
            current: BTreeMap::new(),
            changes: BTreeMap::new(),
            scroll: 0.,
            catalog: None,
            snapshot: None,
            loading: false,
            saved: Box::new(saved),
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
        self.rows = page(tab);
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
                if matches!(row.kind, Secret) {
                    return if prefs::get(&row.key).is_some_and(|v| !v.is_empty()) {
                        "••••••••"
                    } else {
                        ""
                    }
                    .into();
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
            self.sync_rows();
            if self.catalog.is_none() && self.snapshot.is_none() {
                let (tx, rx) = mpsc::channel();
                self.catalog = Some(rx);
                self.loading = true;
                thread::spawn(move || {
                    let _ = tx.send(service::catalog().ok());
                });
            }
        }
    }
    fn sync_rows(&mut self) {
        self.rows.retain(|row| !matches!(row.kind, Metric(_)));
        for (i, key) in metrics(self.read(METRICS)).iter().enumerate() {
            let pinned = self.read("Metrics.Pinned").split(',').any(|s| s == key);
            let prefix = if pinned { "●  " } else { "" };
            let name = format!("{prefix}{}", present_metric(key));
            let value = self
                .snapshot
                .as_ref()
                .and_then(|s| {
                    s.metrics
                        .iter()
                        .find(|m| crate::history::matches(key, &m.key))
                })
                .and_then(|m| m.value.map(|v| format!("{v:.0} {}   ···", m.unit)))
                .unwrap_or_else(|| "···".into());
            self.rows.push(Row::new(&name, "", Metric(i), value));
        }
        self.scroll = self.scroll.min(self.limit());
    }
    fn add(&mut self, hwnd: HWND) -> Result<()> {
        let Some(snapshot) = &self.snapshot else {
            return Err(invalid(if self.loading {
                "正在读取传感器目录"
            } else {
                "传感器目录不可用，请检查 OneBox 服务"
            }));
        };
        let mut selected = metrics(self.read(METRICS));
        let mut groups = std::collections::BTreeSet::new();
        for s in &snapshot.sensors {
            groups.insert((&s.hardware_name, &s.sensor_type));
        }
        let mut menu = Popup::new()?;
        for (hw, kind) in groups {
            let name = match kind.as_str() {
                "Temperature" => "温度",
                "Fan" => "风扇",
                "Control" => "控制",
                _ => kind,
            };
            menu.item(&format!("{hw} · {name}"), false, (hw, kind))?;
        }
        let Some((hw, kind)) = menu.pick(hwnd) else {
            return Ok(());
        };
        let mut menu = Popup::new()?;
        for s in snapshot
            .sensors
            .iter()
            .filter(|s| &s.hardware_name == hw && &s.sensor_type == kind)
        {
            let id = format!("{kind}|{hw}|{}", s.sensor_name);
            let on = selected.iter().any(|v| crate::history::matches(v, &id));
            let key = snapshot
                .metrics
                .iter()
                .find(|m| crate::history::matches(&m.key, &id))
                .map(|m| m.key.clone())
                .unwrap_or_else(|| format!("{id}|{}|def", s.sensor_name));
            menu.item(&s.sensor_name, on, key)?;
        }
        if let Some(key) = menu.pick(hwnd)
            && !selected.iter().any(|s| crate::history::matches(&key, s))
        {
            selected.push(key);
            self.put(METRICS, selected.join(";"));
            self.sync_rows();
        }
        Ok(())
    }
    fn edit_metric(&mut self, hwnd: HWND, i: usize) -> Result<()> {
        let mut selected = metrics(self.read(METRICS));
        let old = selected[i].clone();
        let mut pins: Vec<_> = self
            .read("Metrics.Pinned")
            .split(',')
            .filter(|k| !k.is_empty())
            .map(str::to_owned)
            .collect();
        let pinned = pins.contains(&old);
        let mut menu = Popup::new()?;
        menu.item("精简态显示", pinned, 0)?;
        menu.item("编辑名称和图标…", false, 1)?;
        if i > 0 {
            menu.item("上移", false, 2)?
        }
        if i + 1 < selected.len() {
            menu.item("下移", false, 3)?
        }
        menu.item("移除", false, 4)?;
        match menu.pick(hwnd) {
            Some(0) => {
                if pinned {
                    pins.retain(|s| s != &old)
                } else {
                    pins.push(old.clone())
                }
            }
            Some(1) => {
                let mut parts: Vec<_> = old.split('|').map(str::to_owned).collect();
                parts.resize(5, String::new());
                let Some(v) = input::ask(
                    hwnd,
                    "编辑监控指标",
                    &[
                        Field::text("显示名称", present_metric(&old)),
                        Field::text("图标名称", &parts[4]),
                    ],
                    "确定",
                )?
                else {
                    return Ok(());
                };
                if v[0].trim().is_empty()
                    || v.iter().any(|s| s.contains(['|', ';', ',', '\n', '\r']))
                {
                    return Err(invalid("名称或图标包含无效字符"));
                }
                parts[3] = v[0].clone();
                parts[4] = v[1].clone();
                selected[i] = parts.join("|");
                for p in &mut pins {
                    if p == &old {
                        p.clone_from(&selected[i]);
                    }
                }
            }
            Some(2) => selected.swap(i, i - 1),
            Some(3) => selected.swap(i, i + 1),
            Some(4) => {
                selected.remove(i);
                pins.retain(|s| s != &old);
            }
            _ => return Ok(()),
        }
        self.put("Metrics.Pinned", pins.join(","));
        self.put(METRICS, selected.join(";"));
        self.sync_rows();
        Ok(())
    }
    fn change(&mut self, hwnd: HWND, i: usize) -> Result<()> {
        let row = &self.rows[i];
        let key = row.key.clone();
        let old = self.read(&key);
        let value = match row.kind {
            Toggle => Some(if old == "1" { "0" } else { "1" }.into()),
            Corner => {
                let mut menu = Popup::new()?;
                for (n, name) in CORNERS.iter().enumerate() {
                    menu.item(name, old == n.to_string(), n.to_string())?;
                }
                menu.pick(hwnd)
            }
            Scale => {
                let mut menu = Popup::new()?;
                for n in [
                    0, 80, 90, 100, 110, 120, 125, 130, 140, 150, 160, 175, 180, 200,
                ] {
                    let v = n as f32 / 100.;
                    let label = if n == 0 {
                        "自动".to_owned()
                    } else {
                        format!("{n}%")
                    };
                    menu.item(
                        &label,
                        old.parse::<f32>().unwrap_or_default() == v,
                        v.to_string(),
                    )?;
                }
                menu.pick(hwnd)
            }
            Shortcut => input::shortcut(
                hwnd,
                old.parse().unwrap_or(0),
                key != "Screenshot.GameBarHotkey",
            )?
            .map(|v| v.to_string()),
            Path => {
                let mut menu = Popup::new()?;
                menu.item("选择文件夹…", false, true)?;
                menu.item("恢复默认位置", false, false)?;
                match menu.pick(hwnd) {
                    Some(true) => launcher::choose(hwnd, true)?,
                    Some(false) => Some(String::new()),
                    _ => None,
                }
            }
            Integer(..) | Text | Secret => {
                let secret = matches!(row.kind, Secret);
                let field = Field {
                    secret,
                    lines: if key == "Translate.Instruction" { 4 } else { 1 },
                    ..Field::text(
                        if secret {
                            "输入新 API Key，留空会清除当前密钥"
                        } else {
                            &row.label
                        },
                        if secret { "" } else { old },
                    )
                };
                if let Some(input) = input::ask(hwnd, &row.label, &[field], "确定")? {
                    Some(draft_input(row.kind, &input[0])?)
                } else {
                    None
                }
            }
            Add => return self.add(hwnd),
            Metric(i) => return self.edit_metric(hwnd, i),
            Link(url) => return desktop::open(url),
            CheckUpdate => {
                return unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(self.owner),
                        UPDATE_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            }
            ReadOnly | Caption => None,
        };
        if let Some(v) = value {
            self.put(&key, v);
        }
        Ok(())
    }
    fn display(&self, row: &Row) -> String {
        let v = self.read(&row.key);
        match row.kind {
            Scale => v
                .parse::<f32>()
                .ok()
                .filter(|n| *n > 0.)
                .map_or_else(|| "自动".to_owned(), |v| format!("{:.0}%", v * 100.)),
            Path if v.is_empty() => "默认位置".into(),
            Integer(_, _, unit) => format!("{v} {unit}"),
            Corner => CORNERS[v.parse::<usize>().unwrap_or(0).min(3)].into(),
            Secret if !v.is_empty() => "••••••••".into(),
            Shortcut => desktop::shortcut_name(v.parse().unwrap_or(0)),
            Add if self.loading => "正在读取…".into(),
            _ if row.key.is_empty() => row.default.clone(),
            _ if v.is_empty() => "未设置".into(),
            _ => v.to_owned(),
        }
    }
    fn apply(&self) -> Result<()> {
        let mut keys = HashSet::from([6 << 16 | 0x54u32]);
        for tab in [1, 3, 4, 5, 7] {
            for r in page(tab) {
                if !matches!(r.kind, Shortcut) || r.key == "Screenshot.GameBarHotkey" {
                    continue;
                }
                let value = self
                    .changes
                    .get(&r.key)
                    .and_then(|s| s.parse().ok())
                    .or_else(|| prefs::number(&r.key))
                    .unwrap_or(0);
                if value != 0 && !keys.insert(value) {
                    return Err(invalid("存在重复的全局快捷键"));
                }
            }
        }
        for (key, value) in &self.changes {
            match key.as_str() {
                "AutoStart.Enabled" => prefs::startup(value == "1")?,
                STUDIO => {
                    let mut studio = studio_json()?;
                    studio["AutoStartAudio"] = serde_json::Value::Bool(value == "1");
                    prefs::set(STUDIO, studio)?;
                }
                _ => prefs::set(key, value)?,
            }
        }
        (self.saved)(self.changes.keys().cloned().collect());
        Ok(())
    }
    fn limit(&self) -> f32 {
        (self.rows.iter().map(Row::height).sum::<f32>() - 548.).max(0.)
    }
}

fn nav_y(i: usize) -> f32 {
    if i == 8 { 652. } else { 46. + i as f32 * 36. }
}
const START: f32 = 84.;
impl Content for Settings {
    fn refresh(&mut self) {
        if let Some(rx) = &self.catalog
            && let Ok(snapshot) = rx.try_recv()
        {
            self.loading = false;
            self.catalog = None;
            self.snapshot = snapshot;
            if self.tab == 6 {
                self.sync_rows();
            }
        }
    }
    fn scroll(&mut self, f: Frame, dir: f32, _ctrl: bool, _shift: bool) {
        if f.x >= 148. {
            self.scroll = (self.scroll - dir * 65.).clamp(0., self.limit());
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.over(374., 652., 80., 32.) {
            self.apply()?;
            windows_ui::close(f.hwnd);
        } else if f.over(462., 652., 80., 32.) {
            windows_ui::close(f.hwnd);
        } else if f.x < 148. {
            for i in 0..TABS.len() {
                if f.over(8., nav_y(i), 140., 36.) {
                    self.switch(i);
                    break;
                }
            }
        } else if f.over(160., START, 382., 548.) {
            let mut y = START - self.scroll;
            for (i, row) in self.rows.iter().enumerate() {
                if f.over(160., y, 382., row.height()) {
                    self.change(f.hwnd, i)?;
                    break;
                }
                y += row.height();
            }
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Settings", "OneBox 设置");
        for (i, name) in TABS.iter().enumerate() {
            let y = nav_y(i);
            let r = rect(8., y, 140., 36.);
            if i == self.tab {
                c.fill(r, 6., 0x36325a);
                c.fill(rect(18., y + 15., 6., 6.), 3., PRIMARY);
            } else if f.over(8., y, 140., 36.) {
                c.fill(r, 6., 0x322e44)
            }
            c.text(
                name,
                rect(32., y, 110., 36.),
                if i == self.tab { Heading } else { Label },
                Left,
                if i == self.tab { TEXT } else { SOFT },
            );
        }
        c.text(
            TABS[self.tab],
            rect(160., 44., 160., 32.),
            Number,
            Left,
            TEXT,
        );
        if self.tab == 6 {
            let count = self.snapshot.as_ref().map_or(0, |s| s.sensors.len());
            let label = if self.loading {
                "读取传感器…".into()
            } else if count == 0 {
                "目录暂不可用".into()
            } else {
                format!("已发现 {count} 个传感器")
            };
            c.text(&label, rect(302., 44., 240., 32.), Small, Right, SOFT);
        }
        let mut y = START - self.scroll;
        c.clip(rect(159., START, 384., 548.), || {
            for (i, row) in self.rows.iter().enumerate() {
                let h = row.height();
                let top = y;
                y += h;
                if top >= 632. || y < START {
                    continue;
                }
                if matches!(row.kind, Caption) {
                    c.text(&row.label, rect(162., top, 350., 30.), Small, Left, SOFT);
                    continue;
                }
                let active = f.over(160., top, 382., h) && !matches!(row.kind, ReadOnly);
                c.fill(rect(160., top, 382., h), 9., CARD);
                if i > 0 && !matches!(self.rows[i - 1].kind, Caption) {
                    c.fill(rect(160., top - 10., 382., 20.), 0., CARD);
                    c.line((172., top), (530., top), 1., 0x2b2839);
                }
                if active {
                    c.fill(rect(160., top, 382., h), 8., 0x322e44);
                }
                let toggle = matches!(row.kind, Toggle);
                c.text(
                    &row.label,
                    rect(172., top, if toggle { 300. } else { 178. }, h),
                    Label,
                    Left,
                    TEXT,
                );
                if toggle {
                    let on = self.read(&row.key) == "1";
                    c.fill(
                        rect(493., top + 12., 36., 20.),
                        10.,
                        if on { PRIMARY } else { 0x454057 },
                    );
                    c.fill(
                        rect(if on { 512. } else { 496. }, top + 15., 14., 14.),
                        7.,
                        if on { 0x17151f } else { 0xa9a6c4 },
                    );
                } else {
                    let value = self.display(row);
                    if matches!(row.kind, Add) {
                        f.button(c, rect(452., top + 8., 78., 28.), &value, true);
                    } else {
                        c.text(
                            &value,
                            rect(351., top, 178., 44.),
                            Label,
                            Right,
                            if matches!(row.kind, Link(_) | CheckUpdate) {
                                0xaaa8ff
                            } else {
                                SOFT
                            },
                        );
                    }
                }
            }
        });
        if self.limit() > 0. {
            let ratio = 548. / (548. + self.limit());
            c.fill(
                rect(548., START + self.scroll * ratio, 3., 548. * ratio),
                1.5,
                0x6f6b8c,
            );
        }
        c.line((160., 640.), (542., 640.), 1., 0x2e2a3e);
        f.button(c, rect(374., 652., 80., 32.), "确定", true);
        f.button(c, rect(462., 652., 80., 32.), "取消", false);
    }
}
pub fn open(owner: HWND, tab: usize, save: impl Fn(Vec<String>) + 'static) -> Result<()> {
    let mut settings = Settings::new(tab, save);
    settings.owner = owner;
    windows_ui::open(owner, "OneBox 设置", 560., 700., settings)?;
    Ok(())
}
pub fn preview(dir: &std::path::Path) -> Result<()> {
    windows_ui::preview(
        &dir.join("settings.bmp"),
        560,
        700,
        Settings::new(0, |_| {}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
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
