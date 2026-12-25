use super::{
    config::{Config, Effect, LIMIT, STOP, valid_key},
    control::{Button, Controller, Shared, error},
    eq::Equalizer,
    wasapi,
};
use crate::theme::t;
use crate::{
    desktop::{self, Popup},
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    input::{self, Field},
    launcher, ui,
    windows_ui::{self, Content, Frame},
};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Media::Audio::{eCapture, eRender},
        UI::WindowsAndMessaging::*,
    },
    core::{Result, w},
};
const PRESETS: [&str; 5] = ["Quiet", "Standard", "Noisy", "Live", "Custom"];
const MODES: [&str; 4] = ["Off", "Eco", "Balanced", "Quality"];
const PRESET_NAMES: [&str; 5] = ["安静", "标准", "嘈杂", "直播", "自定义"];
const MODE_NAMES: [&str; 4] = ["关闭", "节能", "均衡", "高质量"];
const HEADER: [(f32, &str, Action); 3] = [
    (582., "均衡器", Action::Equalizer),
    (662., "教程", Action::Guide),
    (742., "设置", Action::Options),
];
// Two columns below the title bar, 16 px from the edges and 12 px apart.
const TOP: f32 = 48.;
const VIEW: f32 = 576.;
const RIGHT: f32 = 324.;
const COLUMN: f32 = 520.;
const GAP: f32 = 12.;
/// Sound effects visible at once.
const PADS: usize = 5;
/// The right column, top to bottom. Reorder or remove a card here.
const SECTIONS: [Section; 4] = [
    Section::Devices,
    Section::Voice,
    Section::Music,
    Section::Monitor,
];
#[derive(Clone, Copy)]
enum Section {
    Devices,
    Voice,
    Music,
    Monitor,
}
impl Section {
    fn height(self, expanded: bool) -> f32 {
        match self {
            Section::Devices => 133.,
            Section::Voice => 218.,
            Section::Music => 145.,
            Section::Monitor if expanded => 230.,
            Section::Monitor => 44.,
        }
    }
    fn total(expanded: bool) -> f32 {
        let cards: f32 = SECTIONS.iter().map(|s| s.height(expanded)).sum();
        cards + GAP * (SECTIONS.len() - 1) as f32
    }
    /// How far the column scrolls.
    fn room(expanded: bool) -> f32 {
        (Self::total(expanded) - VIEW).max(0.)
    }
}
const POINTS: [&str; 5] = ["原始输入", "降噪后", "增益后", "EQ 后", "最终输出"];
#[derive(Clone, Copy)]
enum Level {
    Pad,
    Mic,
    Strength,
    Music,
    Monitor,
    Explode,
}
impl Level {
    /// Label, current value and the value at the right end.
    fn spec(self, s: &Config) -> (&'static str, f32, f32) {
        match self {
            Level::Pad => ("总音量", s.soundpad_gain, 2.),
            Level::Mic => ("人声音量", s.mic_gain, 3.),
            Level::Strength => ("降噪强度", s.strength, 1.),
            Level::Music => ("朋友听到", s.music_gain, 2.),
            Level::Monitor => ("耳机试听", s.monitor_gain, 1.),
            Level::Explode => ("炸麦强度", s.explode_strength, 1.),
        }
    }
}
#[derive(Clone, Copy)]
enum Choice {
    Input,
    Output,
    Local,
    Application,
    Point,
}
#[derive(Clone, Copy)]
enum Action {
    Toggle(Button),
    Equalizer,
    Guide,
    Options,
    Link,
    Sound,
    Bench,
    Choose(Choice),
    Preset(usize),
    Mode(usize),
    Microphone,
    Effects,
    Play(usize),
    Manage(usize),
    Add,
    Stop,
    Slider(Level, Rect, f32),
}
#[derive(Default)]
struct Devices {
    inputs: Vec<wasapi::Endpoint>,
    outputs: Vec<wasapi::Endpoint>,
    apps: Vec<wasapi::Process>,
}
impl Devices {
    fn load() -> Self {
        Self {
            inputs: wasapi::devices(eCapture).unwrap_or_default(),
            outputs: wasapi::devices(eRender).unwrap_or_default(),
            apps: wasapi::applications().unwrap_or_default(),
        }
    }
    fn endpoint(&self, kind: Choice, id: &str) -> &str {
        let mut options = self.options(kind);
        (if id.is_empty() {
            options.next()
        } else {
            options.find(|d| d.id == id)
        })
        .map(|d| d.name.as_str())
        .unwrap_or("未连接")
    }
    fn options(&self, kind: Choice) -> impl Iterator<Item = &wasapi::Endpoint> {
        let list = if matches!(kind, Choice::Input) {
            &self.inputs
        } else {
            &self.outputs
        };
        list.iter().filter(move |d| {
            if matches!(kind, Choice::Output) {
                d.output()
            } else {
                !d.cable()
            }
        })
    }
}
fn name(path: &str) -> &str {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
}
struct Window {
    shared: Shared,
    options: Box<dyn Fn()>,
    hits: Vec<(Rect, Action)>,
    /// The part of the window where the card being drawn takes clicks.
    view: Rect,
    devices: Devices,
    loaded: bool,
    live: bool,
    top: f32,
    pad: usize,
    expanded: bool,
    drag: Option<Action>,
    benchmark: Option<Receiver<String>>,
    report: String,
    last: Instant,
    updating: Option<Receiver<Devices>>,
}
impl Drop for Window {
    fn drop(&mut self) {
        if self.live
            && let Ok(mut state) = self.shared.try_borrow_mut()
        {
            state.window = None;
        }
    }
}
impl Window {
    fn new(shared: Shared, live: bool, options: impl Fn() + 'static) -> Self {
        Self {
            shared,
            options: Box::new(options),
            hits: vec![],
            view: Rect::default(),
            devices: Devices::default(),
            loaded: false,
            live,
            top: 0.,
            pad: 0,
            expanded: false,
            drag: None,
            benchmark: None,
            report: String::new(),
            last: Instant::now() - Duration::from_secs(5),
            updating: None,
        }
    }
    /// Register a click area. A card scrolled out of view keeps no part of it.
    fn hit(&mut self, r: Rect, a: Action) {
        let visible = Rect {
            top: r.top.max(self.view.top),
            bottom: r.bottom.min(self.view.bottom),
            ..r
        };
        if visible.top < visible.bottom {
            self.hits.push((visible, a));
        }
    }
    fn over(&self, f: Frame, r: Rect) -> bool {
        f.on(r) && f.on(self.view)
    }
    fn button(&mut self, c: &Canvas, f: Frame, r: Rect, label: &str, a: Action) {
        ui::button(c, r, label, ui::Kind::Secondary, self.over(f, r));
        self.hit(r, a);
    }
    fn slider(&mut self, c: &Canvas, f: Frame, r: Rect, level: Level, s: &Config) {
        let (label, value, max) = level.spec(s);
        let track = rect(r.left + 66., r.top, ui::width(r) - 118., 24.);
        c.text(label, r, Label, Left, t().soft);
        ui::slider(c, track, value / max, self.over(f, track));
        let percent = format!("{:.0}%", value * 100.);
        c.text(&percent, r, Heading, Right, t().text);
        self.hit(track, Action::Slider(level, track, max));
    }
    fn combo(&mut self, c: &Canvas, f: Frame, r: Rect, label: &str, kind: Choice) {
        ui::field(c, r, "", "", self.over(f, r));
        c.text(
            label,
            rect(r.left + 10., r.top, ui::width(r) - 38., ui::height(r)),
            Label,
            Left,
            t().text,
        );
        c.symbol(
            "ChevronDown",
            rect(r.right - 22., r.top + 10., 12., 12.),
            t().soft,
        );
        self.hit(r, Action::Choose(kind));
    }
    fn toggle(&mut self, c: &Canvas, f: Frame, r: Rect, label: &str, on: bool, a: Action) {
        let hover = self.over(f, r);
        let ground = if hover { t().hover } else { t().raised };
        c.fill(r, t().control_radius, ground);
        c.text(
            label,
            rect(r.left + 10., r.top, ui::width(r) - 58., ui::height(r)),
            Label,
            Left,
            t().text,
        );
        ui::switch(c, r.right - 44., (r.top + r.bottom) * 0.5, on);
        self.hit(r, a);
    }
    fn draw_header(&mut self, c: &Canvas, f: Frame, ctrl: &Controller) {
        f.header(c, "OneMic", "OneMic");
        let (label, tone) = if ctrl.running {
            ("共享中", ui::Tone::Success)
        } else if ctrl.wanted {
            ("连接中", ui::Tone::Warn)
        } else {
            ("未共享", ui::Tone::Neutral)
        };
        ui::tag(c, 113., 20., label, tone);
        for (x, label, action) in HEADER {
            self.button(c, f, rect(x, 6., 72., 28.), label, action);
        }
    }
    fn draw_share(&mut self, c: &Canvas, f: Frame, ctrl: &Controller) {
        let m = &ctrl.meters;
        ui::card(c, rect(16., TOP, 296., 280.));
        let r = rect(28., 60., 272., 40.);
        let (label, kind) = if ctrl.wanted {
            ("停止共享", ui::Kind::Danger)
        } else {
            ("开始共享", ui::Kind::Primary)
        };
        ui::button(c, r, label, kind, f.on(r));
        self.hit(r, Action::Toggle(Button::Share));
        for (i, (caption, level, tint)) in [
            ("人声", m.input, t().series[0]),
            ("BGM", m.music, t().info),
            ("输出", m.output, t().series[1]),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 110. + i as f32 * 24.;
            c.text(caption, rect(28., y, 42., 22.), Label, Left, t().soft);
            let share = (1. + level.max(1e-4).log10() / 3.).clamp(0., 1.);
            ui::stacked(c, rect(72., y + 8., 163., 6.), &[(share, tint)]);
            let db = if level < 0.0001 {
                "−∞ dB".to_string()
            } else {
                format!("{:.1} dB", 20. * level.log10())
            };
            c.text(&db, rect(237., y, 63., 22.), Small, Right, t().soft);
        }
        c.fill(rect(28., 188., 272., 52.), t().control_radius, t().well);
        for (i, v) in m.spectrum.iter().enumerate() {
            let h = 2. + v * 38.;
            c.fill(
                rect(36. + i as f32 * 8.1, 234. - h, 5., h),
                2.,
                t().series[usize::from(i >= 16)],
            );
        }
        let stuck = ctrl.wanted && !ctrl.running;
        c.text(
            &ctrl.status,
            rect(28., 246., 272., 42.),
            Paragraph,
            Left,
            if stuck { t().warn } else { t().text },
        );
        c.text(
            if m.slow {
                "处理较慢，可把降噪切换到节能"
            } else if ctrl.wanted {
                "关闭窗口后仍会继续共享"
            } else {
                "通话软件的麦克风请选择 CABLE Output"
            },
            rect(28., 294., 272., 22.),
            Hint,
            Left,
            if m.slow { t().warn } else { t().soft },
        );
    }
    fn draw_soundboard(&mut self, c: &Canvas, f: Frame, ctrl: &Controller) {
        let sounds = &ctrl.config.sound_effects;
        ui::card(c, rect(16., 340., 296., 284.));
        c.text("音效板", rect(28., 350., 66., 28.), Heading, Left, t().text);
        if sounds.is_empty() {
            let title = "还没有音效";
            c.text(title, rect(28., 436., 272., 24.), Heading, Center, t().text);
            c.text(
                "添加本地音频，单击或按快捷键播放",
                rect(28., 460., 272., 22.),
                Small,
                Center,
                t().soft,
            );
            self.button(c, f, rect(114., 492., 100., 30.), "添加音效", Action::Add);
        } else {
            self.button(c, f, rect(96., 350., 56., 28.), "添加", Action::Add);
            let stop = "停止 Ctrl+Shift+0";
            self.button(c, f, rect(160., 350., 140., 28.), stop, Action::Stop);
        }
        self.pad = self.pad.min(sounds.len().saturating_sub(PADS));
        for (idx, effect) in sounds.iter().enumerate().skip(self.pad).take(PADS) {
            let y = 390. + (idx - self.pad) as f32 * 37.;
            let playing = ctrl.meters.playing.as_ref() == Some(&effect.id);
            let r = rect(28., y, 236., 32.);
            let ground = if playing {
                t().active
            } else if f.on(r) {
                t().hover
            } else {
                t().raised
            };
            c.fill(r, t().control_radius, ground);
            c.text(
                name(&effect.path),
                rect(38., y, 122., 32.),
                if playing { Heading } else { Label },
                Left,
                if playing { t().accent_text } else { t().text },
            );
            c.text(
                &desktop::shortcut_name(effect.hotkey),
                rect(161., y, 95., 32.),
                Small,
                Right,
                t().soft,
            );
            self.hit(r, Action::Play(idx));
            self.button(c, f, rect(268., y, 32., 32.), "···", Action::Manage(idx));
        }
        ui::scrollbar(
            c,
            rect(304., 390., 4., PADS as f32 * 37. - 5.),
            self.pad as f32 * 37.,
            sounds.len() as f32 * 37. - 5.,
        );
        let r = rect(28., 588., 272., 24.);
        self.slider(c, f, r, Level::Pad, &ctrl.config);
    }
    fn draw_section(&mut self, c: &Canvas, f: Frame, section: Section, y: f32, s: &Config) {
        ui::card(c, rect(RIGHT, y, COLUMN, section.height(self.expanded)));
        let title = match section {
            Section::Devices => "连接设备",
            Section::Voice => "调整人声",
            Section::Music => "分享音乐",
            Section::Monitor => "监听与炸麦",
        };
        c.text(
            title,
            rect(340., y + 8., 150., 28.),
            Heading,
            Left,
            t().text,
        );
        match section {
            Section::Devices => self.draw_devices(c, f, y, s),
            Section::Voice => self.draw_voice(c, f, y, s),
            Section::Music => self.draw_music(c, f, y, s),
            Section::Monitor => self.draw_monitor(c, f, y, s),
        }
    }
    fn draw_devices(&mut self, c: &Canvas, f: Frame, y: f32, s: &Config) {
        let cable = self.devices.outputs.iter().any(wasapi::Endpoint::output);
        let silent = self.loaded && self.devices.options(Choice::Input).next().is_none();
        let (label, tone) = if cable {
            ("VB-CABLE 已连接", ui::Tone::Success)
        } else {
            ("未检测到 VB-CABLE", ui::Tone::Warn)
        };
        let w = c.measure(label, Small, 240.).0 + 14.;
        ui::tag(c, 828. - w, y + 22., label, tone);
        for (x, label, kind, id) in [
            (340., "你的麦克风", Choice::Input, &s.input_id),
            (590., "分享给朋友 · 虚拟输出", Choice::Output, &s.output_id),
        ] {
            c.text(label, rect(x, y + 37., 238., 20.), Small, Left, t().soft);
            let selected = self.devices.endpoint(kind, id).to_owned();
            self.combo(c, f, rect(x, y + 58., 238., 32.), &selected, kind);
        }
        let (note, label, action) = if silent {
            (
                "没有检测到麦克风，接好后会自动出现。",
                "声音设置",
                Action::Sound,
            )
        } else if cable {
            (
                "通话软件的麦克风请选择 CABLE Output。",
                "VB-CABLE 官网",
                Action::Link,
            )
        } else {
            (
                "先安装虚拟声卡 VB-CABLE，朋友才能听到。",
                "前往官网",
                Action::Link,
            )
        };
        let tint = if silent { t().warn } else { t().soft };
        c.text(note, rect(340., y + 97., 360., 28.), Small, Left, tint);
        self.button(c, f, rect(712., y + 97., 116., 28.), label, action);
    }
    fn draw_voice(&mut self, c: &Canvas, f: Frame, y: f32, s: &Config) {
        self.button(
            c,
            f,
            rect(728., y + 8., 100., 28.),
            "测试延迟",
            Action::Bench,
        );
        c.text(
            &self.report,
            rect(440., y + 8., 278., 28.),
            Small,
            Right,
            t().soft,
        );
        let preset = PRESETS.iter().position(|p| s.preset == *p);
        let mode = if s.denoise {
            MODES.iter().position(|m| s.model == *m)
        } else {
            Some(0)
        };
        let scenes: (&str, &[&str], _, fn(usize) -> Action) =
            ("场景", &PRESET_NAMES, preset, Action::Preset);
        let modes: (&str, &[&str], _, fn(usize) -> Action) =
            ("降噪", &MODE_NAMES, mode, Action::Mode);
        for (row, (label, names, chosen, action)) in [scenes, modes].into_iter().enumerate() {
            let top = y + 44. + row as f32 * 36.;
            c.text(label, rect(340., top, 60., 30.), Label, Left, t().soft);
            let r = rect(406., top, 422., 30.);
            let cells = ui::segments(r, names.len());
            let over = cells.iter().position(|cell| self.over(f, *cell));
            ui::segmented(c, r, names, chosen, over);
            for (i, cell) in cells.into_iter().enumerate() {
                self.hit(cell, action(i));
            }
        }
        for (i, level) in [Level::Strength, Level::Mic].into_iter().enumerate() {
            let r = rect(340., y + 118. + i as f32 * 28., 488., 24.);
            self.slider(c, f, r, level, s);
        }
        for (i, (label, on, action)) in [
            ("混入麦克风", s.microphone, Action::Microphone),
            ("实时降噪", s.denoise, Action::Toggle(Button::Noise)),
            ("10 段均衡器", s.eq, Action::Toggle(Button::Eq)),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rect(340. + i as f32 * 165., y + 176., 158., 32.);
            self.toggle(c, f, r, label, on, action);
        }
    }
    fn draw_music(&mut self, c: &Canvas, f: Frame, y: f32, s: &Config) {
        ui::switch(c, 792., y + 22., s.music);
        let r = rect(784., y + 8., 52., 28.);
        self.hit(r, Action::Toggle(Button::Music));
        c.text(
            "只分享所选应用，你仍通过播放器正常听音乐。",
            rect(340., y + 36., 440., 20.),
            Small,
            Left,
            t().soft,
        );
        let app = if s.application_path.is_empty() {
            "先播放音乐，再选择应用"
        } else {
            name(&s.application_path)
        };
        let r = rect(340., y + 62., 488., 32.);
        self.combo(c, f, r, app, Choice::Application);
        self.slider(c, f, rect(340., y + 106., 488., 24.), Level::Music, s);
    }
    fn draw_monitor(&mut self, c: &Canvas, f: Frame, y: f32, s: &Config) {
        let row = rect(RIGHT, y, COLUMN, 44.);
        let state = |on| if on { "开" } else { "关" };
        c.text(
            &format!("监听{} · 炸麦{}", state(s.monitor), state(s.explode)),
            rect(610., y, 190., 44.),
            Small,
            Right,
            t().soft,
        );
        let arrow = if self.expanded {
            "ChevronUp"
        } else {
            "ChevronDown"
        };
        let tint = if self.over(f, row) {
            t().accent_text
        } else {
            t().soft
        };
        c.symbol(arrow, rect(812., y + 15., 14., 14.), tint);
        self.hit(row, Action::Effects);
        if !self.expanded {
            return;
        }
        let note = "最终输出会同时播放已混入的音乐。";
        c.text(note, rect(340., y + 38., 488., 22.), Small, Left, t().soft);
        let local = self
            .devices
            .endpoint(Choice::Local, &s.monitor_id)
            .to_owned();
        for (x, label, kind) in [
            (340., local.as_str(), Choice::Local),
            (590., POINTS[s.monitor_point], Choice::Point),
        ] {
            self.combo(c, f, rect(x, y + 66., 238., 32.), label, kind);
        }
        for (i, (label, on, button, level)) in [
            ("开启监听", s.monitor, Button::Monitor, Level::Monitor),
            ("炸麦音效", s.explode, Button::Explode, Level::Explode),
        ]
        .into_iter()
        .enumerate()
        {
            let y = y + 110. + i as f32 * 42.;
            let r = rect(340., y, 158., 32.);
            self.toggle(c, f, r, label, on, Action::Toggle(button));
            self.slider(c, f, rect(514., y + 4., 314., 24.), level, s);
        }
        let note = "炸麦仅本次运行生效，输出受限幅保护。";
        c.text(note, rect(340., y + 196., 488., 22.), Small, Left, t().soft);
    }

    fn choose(&mut self, hwnd: HWND, kind: Choice) -> Result<()> {
        let s = self.shared.borrow().config.clone();
        let mut menu = Popup::new()?;
        match kind {
            Choice::Point => {
                for (i, label) in POINTS.iter().enumerate() {
                    menu.item(label, s.monitor_point == i, i)?;
                }
                if let Some(i) = menu.pick(hwnd) {
                    self.shared.borrow_mut().edit(|s| s.monitor_point = i)?;
                }
            }
            Choice::Application => {
                menu.item("不选择应用", s.application_path.is_empty(), 0)?;
                for app in &self.devices.apps {
                    let label = format!(
                        "{} · {}{}",
                        name(&app.path),
                        app.pid,
                        if app.peak > 0.00001 {
                            "  (播放中)"
                        } else {
                            ""
                        }
                    );
                    menu.item(
                        &label,
                        app.pid == s.application_pid && app.path == s.application_path,
                        app.pid as usize,
                    )?;
                }
                if let Some(pid) = menu.pick(hwnd) {
                    let selected = self.devices.apps.iter().find(|a| a.pid == pid as u32);
                    self.shared.borrow_mut().edit(|cfg| {
                        cfg.application_path = selected.map(|p| p.path.clone()).unwrap_or_default();
                        cfg.application_pid = pid as u32;
                    })?;
                }
            }
            _ => {
                let id = match kind {
                    Choice::Input => &s.input_id,
                    Choice::Output => &s.output_id,
                    _ => &s.monitor_id,
                };
                let options: Vec<_> = self.devices.options(kind).collect();
                menu.item("自动选择", id.is_empty(), 0)?;
                for (i, d) in options.iter().enumerate() {
                    menu.item(&d.name, d.id == *id, i + 1)?;
                }
                if let Some(i) = menu.pick(hwnd) {
                    let value = if i == 0 {
                        String::new()
                    } else {
                        options[i - 1].id.clone()
                    };
                    self.shared.borrow_mut().edit(|cfg| match kind {
                        Choice::Input => cfg.input_id = value,
                        Choice::Output => cfg.output_id = value,
                        _ => cfg.monitor_id = value,
                    })?;
                }
            }
        }
        Ok(())
    }
    fn manage(&self, hwnd: HWND, i: usize) -> Result<()> {
        let config = self.shared.borrow().config.clone();
        let Some(sound) = config.sound_effects.get(i) else {
            return Ok(());
        };
        let mut menu = Popup::new()?;
        menu.item("音量…", false, 0)?;
        menu.item("快捷键…", false, 1)?;
        if sound.hotkey != 0 {
            menu.item("清除快捷键", false, 3)?;
        }
        menu.item("移除音效", false, 2)?;
        match menu.pick(hwnd) {
            Some(0) => {
                let v = format!("{:.0}", sound.gain * 100.);
                if let Some(values) = input::ask(
                    hwnd,
                    "单条音效音量",
                    &[Field::text("音量（0–200%）", &v)],
                    "确定",
                )? {
                    let gain = values[0]
                        .parse::<u32>()
                        .ok()
                        .filter(|x| *x <= 200)
                        .ok_or_else(|| error("请输入 0–200 的整数"))?;
                    self.shared
                        .borrow_mut()
                        .edit(|s| s.sound_effects[i].gain = gain as f32 / 100.)?;
                }
            }
            Some(1) => {
                if let Some(key) = input::shortcut(hwnd, sound.hotkey, input::Shortcut::Sound)? {
                    if !valid_key(key)
                        || desktop::keys::assigned_command(key)
                        || crate::prefs::device_bindings()
                            .iter()
                            .any(|(_, v)| *v == key)
                        || key == STOP
                        || (key != 0
                            && config
                                .sound_effects
                                .iter()
                                .enumerate()
                                .any(|(n, e)| n != i && key == e.hotkey))
                    {
                        return Err(error("快捷键无效或已被音效板使用"));
                    }
                    self.shared
                        .borrow_mut()
                        .edit(|s| s.sound_effects[i].hotkey = key)?;
                }
            }
            Some(3) => self
                .shared
                .borrow_mut()
                .edit(|s| s.sound_effects[i].hotkey = 0)?,
            Some(2) => self.shared.borrow_mut().edit(|s| {
                s.sound_effects.remove(i);
            })?,
            _ => {}
        }
        Ok(())
    }
    fn adjust(&self, f: Frame, a: Action) -> Result<()> {
        let Action::Slider(kind, track, max) = a else {
            return Ok(());
        };
        let value = (ui::slider_ratio(track, f.x) * max * 100.).round() / 100.;
        self.shared.borrow_mut().edit(|s| match kind {
            Level::Pad => s.soundpad_gain = value,
            Level::Music => s.music_gain = value,
            Level::Monitor => s.monitor_gain = value,
            Level::Explode => s.explode_strength = value,
            Level::Strength => {
                s.strength = value;
                s.preset = "Custom".into();
            }
            Level::Mic => {
                s.mic_gain = value;
                s.preset = "Custom".into();
            }
        })
    }
    fn bench(&mut self) -> Result<()> {
        if self.benchmark.is_some() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(error)?;
        let (tx, rx) = mpsc::channel();
        self.report = "正在测试…".into();
        self.benchmark = Some(rx);
        std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            let msg = std::process::Command::new(exe)
                .arg("--audio-test")
                .creation_flags(0x08000000)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| {
                    let values = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .skip(1)
                        .filter_map(|s| {
                            s.split_once("p95=")?
                                .1
                                .split_whitespace()
                                .next()
                                .map(String::from)
                        })
                        .collect::<Vec<_>>();
                    format!("P95  {} ms", values.join(" / "))
                })
                .unwrap_or_else(|| "测试失败，请检查降噪运行库".into());
            let _ = tx.send(msg);
        });
        Ok(())
    }
}
impl Content for Window {
    fn draw(&mut self, c: &Canvas, f: Frame) {
        self.hits.clear();
        self.view = rect(0., 0., f.width, f.height);
        let shared = self.shared.clone();
        let ctrl = shared.borrow();
        self.draw_header(c, f, &ctrl);
        self.draw_share(c, f, &ctrl);
        self.draw_soundboard(c, f, &ctrl);
        self.view = rect(RIGHT, TOP, COLUMN, VIEW);
        c.clip(self.view, || {
            let mut y = TOP - self.top;
            for section in SECTIONS {
                self.draw_section(c, f, section, y, &ctrl.config);
                y += section.height(self.expanded) + GAP;
            }
        });
        let track = rect(850., TOP, 4., VIEW);
        ui::scrollbar(c, track, self.top, Section::total(self.expanded));
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        let Some((_, a)) = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| f.over(r.left, r.top, r.right - r.left, r.bottom - r.top))
            .copied()
        else {
            return Ok(());
        };
        match a {
            Action::Toggle(button) => self.shared.borrow_mut().toggle(button)?,
            Action::Equalizer => {
                Equalizer::open(f.hwnd, self.shared.clone())?;
            }
            Action::Guide => unsafe {
                MessageBoxW(
                    Some(f.hwnd),
                    w!(
                        "1. 安装 VB-CABLE，选择实体麦克风和 CABLE Input。\n2. 在通话软件中将麦克风设为 CABLE Output。\n3. 点击开始共享。分享音乐时，先在播放器中播放，再选择应用。\n4. 监听请选择耳机，避免回声。关闭窗口后仍会共享，点击停止共享才能结束。"
                    ),
                    w!("OneMic 使用教程"),
                    MB_OK,
                );
            },
            Action::Options => (self.options)(),
            Action::Link => desktop::open("https://vb-audio.com/Cable/")?,
            Action::Sound => desktop::open("ms-settings:sound")?,
            Action::Bench => self.bench()?,
            Action::Choose(kind) => self.choose(f.hwnd, kind)?,
            Action::Preset(i) => self.shared.borrow_mut().edit(|s| s.preset(PRESETS[i]))?,
            Action::Mode(i) => self.shared.borrow_mut().edit(|s| {
                s.model = MODES[i].into();
                s.denoise = i != 0;
                s.preset = "Custom".into();
            })?,
            Action::Microphone => self
                .shared
                .borrow_mut()
                .edit(|s| s.microphone = !s.microphone)?,
            Action::Effects => {
                self.expanded = !self.expanded;
                self.top = Section::room(self.expanded);
            }
            Action::Play(i) => self.shared.borrow_mut().play(i)?,
            Action::Manage(i) => self.manage(f.hwnd, i)?,
            Action::Add => {
                if self.shared.borrow().config.sound_effects.len() >= LIMIT {
                    return Err(error("音效板已满"));
                }
                if let Some(path) = launcher::choose(f.hwnd, false)? {
                    self.shared.borrow_mut().edit(|s| {
                        s.sound_effects.push(Effect {
                            path,
                            ..Default::default()
                        })
                    })?;
                }
            }
            Action::Stop => self.shared.borrow_mut().stop_sound(),
            Action::Slider(..) => {
                self.adjust(f, a)?;
                self.drag = Some(a);
            }
        }
        Ok(())
    }
    fn scroll(&mut self, f: Frame, dir: f32, _ctrl: bool, _shift: bool) {
        if f.x > 320. {
            self.top = (self.top - dir * 52.).clamp(0., Section::room(self.expanded));
        } else {
            self.pad = self.pad.saturating_add_signed(-dir.round() as isize);
        }
    }
    fn draggable_title(&self, f: Frame) -> bool {
        f.x < 578.
    }
    fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    fn drag(&mut self, f: Frame) {
        if let Some(a) = self.drag {
            let _ = self.adjust(f, a);
        }
    }
    fn end_drag(&mut self) {
        self.drag = None;
    }
    fn refresh_ms(&self) -> u32 {
        150
    }
    fn refresh(&mut self) {
        if !self.live {
            return;
        }
        if let Some(rx) = &self.benchmark
            && let Ok(report) = rx.try_recv()
        {
            self.report = report;
            self.benchmark = None;
        }
        if let Some(rx) = &self.updating
            && let Ok(devices) = rx.try_recv()
        {
            self.devices = devices;
            self.loaded = true;
            self.updating = None;
        }
        if self.updating.is_none() && self.last.elapsed() >= Duration::from_secs(3) {
            let (tx, rx) = mpsc::channel();
            self.updating = Some(rx);
            self.last = Instant::now();
            std::thread::spawn(move || {
                let data = wasapi::mta(|| Ok(Devices::load())).unwrap_or_default();
                let _ = tx.send(data);
            });
        }
    }
}
pub fn open(owner: HWND, shared: Shared, options: impl Fn() + 'static) -> Result<()> {
    let existing = shared.borrow().window;
    if let Some(hwnd) = existing
        && unsafe { IsWindow(Some(hwnd)).as_bool() }
    {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        return Ok(());
    }
    let hwnd = windows_ui::open(
        owner,
        "OneMic",
        860.,
        640.,
        Window::new(shared.clone(), true, options),
    )?;
    shared.borrow_mut().window = Some(hwnd);
    Ok(())
}
pub fn preview(dir: &Path) -> Result<()> {
    let shared = Controller::load();
    {
        let mut ctrl = shared.borrow_mut();
        ctrl.config = Config::default();
        ctrl.meters.input = 0.24;
        ctrl.meters.music = 0.10;
        ctrl.meters.output = 0.42;
        ctrl.meters.spectrum = std::array::from_fn(|i| {
            0.16 + 0.57 * (i as f32 * 0.49).sin().abs() * (1. - i as f32 / 40.)
        });
        ctrl.status = "电平预览 · 未采集麦克风".into();
    }
    let mut panel = Window::new(shared.clone(), false, || {});
    // Screenshots are shared publicly. Never display a user's endpoint names.
    let endpoint = |name: &str| wasapi::Endpoint {
        id: name.into(),
        name: name.into(),
        default: true,
    };
    panel.devices.inputs = vec![endpoint("麦克风 (USB Audio)")];
    panel.devices.outputs = vec![endpoint("CABLE Input (VB-Audio)")];
    windows_ui::preview(&dir.join("onemic.bmp"), 860, 640, panel)?;
    {
        let mut controller = shared.borrow_mut();
        controller.config.eq = true;
        controller.config.eq_preset = "Voice".into();
        controller.config.bands = [-6., -4., -2., 0., 1., 2., 3., 2., 0., -2.];
    }
    windows_ui::preview(&dir.join("equalizer.bmp"), 706, 390, Equalizer::new(shared))
}
