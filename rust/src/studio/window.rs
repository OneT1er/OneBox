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
    launcher,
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
    Slider(Level, f32, f32, f32),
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
    devices: Devices,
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
            devices: Devices::default(),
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
    fn hit(&mut self, r: Rect, a: Action) {
        if r.left < 320.
            || r.top >= 44.
            || matches!(a, Action::Options | Action::Equalizer | Action::Guide)
        {
            self.hits.push((r, a));
        }
    }
    fn button(&mut self, c: &Canvas, f: Frame, r: Rect, text: &str, active: bool, a: Action) {
        f.button(c, r, text, active);
        self.hit(r, a);
    }
    fn slider(&mut self, c: &Canvas, r: Rect, label: &str, spec: (Level, f32, f32)) {
        let (kind, value, max) = spec;
        let y = r.top + 13.;
        let x = r.left + if r.left < 320. { 58. } else { 74. };
        let w = r.right - x - 46.;
        let end = x + w * (value / max).clamp(0., 1.);
        c.text(label, r, Label, Left, t().soft);
        c.fill(rect(x, y - 2., w, 4.), 2., t().bg);
        if end > x {
            c.fill(rect(x, y - 2., end - x, 4.), 2., t().primary);
        }
        c.fill(rect(end - 5., y - 5., 10., 10.), 5., t().accent_text);
        c.text(&format!("{:.0}", value * 100.), r, Heading, Right, t().text);
        self.hit(
            rect(x - 6., r.top, w + 12., 26.),
            Action::Slider(kind, x, w, max),
        );
    }
    fn combo(&mut self, c: &Canvas, r: Rect, label: &str, kind: Choice) {
        c.fill(r, 6., t().hover);
        c.text(
            label,
            rect(r.left + 9., r.top, r.right - r.left - 32., r.bottom - r.top),
            Label,
            Left,
            t().text,
        );
        c.symbol(
            "ChevronDown",
            rect(r.right - 20., r.top + 9., 12., 12.),
            t().soft,
        );
        self.hit(r, Action::Choose(kind));
    }
    fn left(&mut self, c: &Canvas, f: Frame, ctrl: &Controller) {
        let s = &ctrl.config;
        let m = &ctrl.meters;
        c.fill(rect(14., 50., 300., 278.), 10., t().card);
        self.button(
            c,
            f,
            rect(28., 64., 272., 44.),
            if ctrl.wanted {
                "停止共享"
            } else {
                "开始共享"
            },
            !ctrl.wanted,
            Action::Toggle(Button::Share),
        );
        for (i, (caption, level, color)) in [
            ("人声", m.input, t().primary),
            ("BGM", m.music, t().info),
            ("输出", m.output, t().series[1]),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 116. + i as f32 * 25.;
            c.text(caption, rect(28., y, 48., 22.), Label, Left, t().soft);
            c.fill(rect(72., y + 8., 163., 6.), 3., t().bg);
            let width = (1. + level.max(1e-4).log10() / 3.).clamp(0., 1.) * 163.;
            if width > 0. {
                c.fill(rect(72., y + 8., width, 6.), 3., color);
            }
            let db = if level < 0.0001 {
                "−∞ dB".to_string()
            } else {
                format!("{:.1} dB", 20. * level.log10())
            };
            c.text(&db, rect(237., y, 63., 22.), Small, Right, t().soft);
        }
        c.fill(rect(28., 197., 272., 49.), 8., t().bg);
        for (i, v) in m.spectrum.iter().enumerate() {
            let h = 2. + v * 37.;
            c.fill(
                rect(36. + i as f32 * 8.1, 240. - h, 5., h),
                2.,
                if i < 16 { t().primary } else { t().series[1] },
            );
        }
        c.text(
            &ctrl.status,
            rect(28., 252., 272., 43.),
            Paragraph,
            Left,
            if ctrl.wanted && !ctrl.running {
                t().warn
            } else {
                t().soft
            },
        );
        c.text(
            if m.slow {
                "处理较慢，可切换节能模式"
            } else {
                "通话软件的麦克风请选择 CABLE Output"
            },
            rect(28., 296., 272., 20.),
            Small,
            Left,
            if m.slow { t().warn } else { t().soft },
        );
        c.fill(rect(14., 340., 300., 286.), 10., t().card);
        c.text("音效板", rect(28., 352., 70., 26.), Heading, Left, t().text);
        self.button(c, f, rect(96., 352., 52., 26.), "添加", false, Action::Add);
        self.button(
            c,
            f,
            rect(156., 352., 144., 26.),
            "停止 · Ctrl+Shift+0",
            false,
            Action::Stop,
        );
        if s.sound_effects.is_empty() {
            c.text(
                "还没有音效",
                rect(28., 444., 272., 24.),
                Heading,
                Center,
                t().text,
            );
            c.text(
                "点击添加，选择本地音频文件",
                rect(28., 471., 272., 22.),
                Label,
                Center,
                t().soft,
            );
        }
        self.pad = self.pad.min(s.sound_effects.len().saturating_sub(5));
        for (idx, effect) in s.sound_effects.iter().enumerate().skip(self.pad).take(5) {
            let y = 387. + (idx - self.pad) as f32 * 37.;
            let playing = m.playing.as_ref() == Some(&effect.id);
            let r = rect(28., y, 234., 31.);
            c.fill(r, 6., if playing { t().active } else { t().hover });
            c.text(
                name(&effect.path),
                rect(36., y, 124., 31.),
                Label,
                Left,
                t().text,
            );
            c.text(
                &desktop::shortcut_name(effect.hotkey),
                rect(159., y, 95., 31.),
                Small,
                Right,
                t().soft,
            );
            self.hit(r, Action::Play(idx));
            self.button(
                c,
                f,
                rect(268., y, 32., 31.),
                "···",
                false,
                Action::Manage(idx),
            );
        }
        self.slider(
            c,
            rect(28., 583., 272., 26.),
            "总音量",
            (Level::Pad, s.soundpad_gain, 2.),
        );
    }
    fn right(&mut self, c: &Canvas, f: Frame, s: &Config) {
        let y = 50. - self.top;
        let step = |top, h, idx: &str, label: &str| {
            c.fill(rect(326., top, 520., h), 10., t().card);
            c.fill(rect(340., top + 12., 20., 20.), 10., t().selected);
            c.text(
                idx,
                rect(340., top + 12., 20., 20.),
                Heading,
                Center,
                t().accent_text,
            );
            c.text(
                label,
                rect(368., top + 9., 180., 26.),
                Heading,
                Left,
                t().text,
            );
        };
        step(y, 137., "1", "连接设备");
        let cable = self.devices.outputs.iter().any(wasapi::Endpoint::output);
        c.text(
            if cable {
                "●  VB-CABLE 已连接"
            } else {
                "未检测到 VB-CABLE"
            },
            rect(624., y + 9., 208., 26.),
            Small,
            Right,
            if cable { t().series[1] } else { t().warn },
        );
        for (x, label, kind, id) in [
            (340., "你的麦克风", Choice::Input, &s.input_id),
            (592., "分享给朋友 · 虚拟输出", Choice::Output, &s.output_id),
        ] {
            c.text(label, rect(x, y + 41., 240., 20.), Small, Left, t().soft);
            let selected = self.devices.endpoint(kind, id).to_owned();
            self.combo(c, rect(x, y + 64., 240., 31.), &selected, kind);
        }
        c.text(
            "输出选 CABLE Input，通话软件选 CABLE Output。",
            rect(340., y + 103., 365., 25.),
            Small,
            Left,
            t().soft,
        );
        self.button(
            c,
            f,
            rect(715., y + 102., 117., 26.),
            "VB-CABLE 官网",
            false,
            Action::Link,
        );
        let y = y + 145.;
        step(y, 222., "2", "调整人声");
        self.button(
            c,
            f,
            rect(710., y + 9., 122., 26.),
            "测试各模式延迟",
            false,
            Action::Bench,
        );
        c.text(
            &self.report,
            rect(432., y + 9., 274., 26.),
            Small,
            Center,
            t().soft,
        );
        for (row, choices) in [
            &["安静", "标准", "嘈杂", "直播", "自定义"][..],
            &["关闭", "Eco", "Balanced", "Quality"][..],
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 44. + row as f32 * 34.;
            c.text(
                if row == 0 { "场景" } else { "降噪" },
                rect(340., top, 66., 28.),
                Label,
                Left,
                t().soft,
            );
            let step = 422. / choices.len() as f32;
            for (i, label) in choices.iter().enumerate() {
                let (chosen, action) = if row == 0 {
                    (s.preset == PRESETS[i], Action::Preset(i))
                } else {
                    (
                        if s.denoise {
                            s.model == MODES[i]
                        } else {
                            i == 0
                        },
                        Action::Mode(i),
                    )
                };
                self.button(
                    c,
                    f,
                    rect(414. + step * i as f32, top, step - 4., 28.),
                    label,
                    chosen,
                    action,
                );
            }
        }
        self.slider(
            c,
            rect(340., y + 114., 492., 26.),
            "降噪强度",
            (Level::Strength, s.strength, 1.),
        );
        self.slider(
            c,
            rect(340., y + 144., 492., 26.),
            "人声音量",
            (Level::Mic, s.mic_gain, 3.),
        );
        for (i, (label, checked, action)) in [
            ("混入麦克风", s.microphone, Action::Microphone),
            ("实时降噪", s.denoise, Action::Toggle(Button::Noise)),
            ("10 段均衡器", s.eq, Action::Toggle(Button::Eq)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 340. + i as f32 * 166.;
            let r = rect(x, y + 180., 160., 31.);
            c.fill(r, 6., t().hover);
            c.text(
                label,
                rect(x + 10., y + 180., 110., 31.),
                Label,
                Left,
                t().text,
            );
            switch(c, x + 119., y + 188., checked);
            self.hit(r, action);
        }
        let y = y + 230.;
        step(y, 149., "3", "分享音乐");
        switch(c, 801., y + 14., s.music);
        self.hit(rect(786., y + 7., 50., 28.), Action::Toggle(Button::Music));
        c.text(
            "只分享所选应用。你仍通过播放器正常听音乐。",
            rect(340., y + 37., 492., 20.),
            Small,
            Left,
            t().soft,
        );
        self.combo(
            c,
            rect(340., y + 65., 492., 31.),
            if s.application_path.is_empty() {
                "先播放音乐，再选择应用"
            } else {
                name(&s.application_path)
            },
            Choice::Application,
        );
        self.slider(
            c,
            rect(340., y + 107., 492., 26.),
            "朋友听到",
            (Level::Music, s.music_gain, 2.),
        );
        let y = y + 157.;
        let r = rect(326., y, 520., if self.expanded { 239. } else { 44. });
        c.fill(r, 10., t().card);
        c.text(
            "监听与炸麦",
            rect(340., y, 150., 44.),
            Heading,
            Left,
            t().text,
        );
        c.text(
            &format!(
                "监听{} · 炸麦{}",
                if s.monitor { "开" } else { "关" },
                if s.explode { "开" } else { "关" }
            ),
            rect(610., y, 191., 44.),
            Small,
            Right,
            t().soft,
        );
        c.symbol(
            if self.expanded {
                "ChevronUp"
            } else {
                "ChevronDown"
            },
            rect(814., y + 15., 14., 14.),
            t().soft,
        );
        self.hit(rect(326., y, 520., 44.), Action::Effects);
        if self.expanded {
            c.text(
                "最终输出会同时播放已混入的音乐。",
                rect(340., y + 38., 492., 23.),
                Small,
                Left,
                t().soft,
            );
            let local = self
                .devices
                .endpoint(Choice::Local, &s.monitor_id)
                .to_owned();
            self.combo(c, rect(340., y + 66., 240., 31.), &local, Choice::Local);
            self.combo(
                c,
                rect(592., y + 66., 240., 31.),
                POINTS[s.monitor_point],
                Choice::Point,
            );
            self.button(
                c,
                f,
                rect(340., y + 111., 158., 30.),
                "开启监听",
                s.monitor,
                Action::Toggle(Button::Monitor),
            );
            self.slider(
                c,
                rect(514., y + 113., 318., 26.),
                "耳机试听",
                (Level::Monitor, s.monitor_gain, 1.),
            );
            self.button(
                c,
                f,
                rect(340., y + 155., 158., 30.),
                "炸麦音效",
                s.explode,
                Action::Toggle(Button::Explode),
            );
            self.slider(
                c,
                rect(514., y + 157., 318., 26.),
                "炸麦强度",
                (Level::Explode, s.explode_strength, 1.),
            );
            c.text(
                "炸麦仅本次运行生效，输出受限幅保护。",
                rect(340., y + 195., 490., 25.),
                Small,
                Left,
                t().soft,
            );
        }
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
        let Action::Slider(kind, x, w, max) = a else {
            return Ok(());
        };
        let value = (((f.x - x) / w).clamp(0., 1.) * max * 100.).round() / 100.;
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
fn switch(c: &Canvas, x: f32, y: f32, active: bool) {
    c.fill(
        rect(x, y, 31., 16.),
        8.,
        if active { t().primary } else { t().switch_off },
    );
    c.fill(
        rect(x + if active { 17. } else { 2. }, y + 2., 12., 12.),
        6.,
        t().text,
    );
}
impl Content for Window {
    fn draw(&mut self, c: &Canvas, f: Frame) {
        self.hits.clear();
        f.header(c, "OneMic", "OneMic");
        let shared = self.shared.clone();
        let ctrl = shared.borrow();
        c.fill(rect(113., 9., 77., 22.), 11., t().hover);
        c.fill(
            rect(122., 17., 6., 6.),
            3.,
            if ctrl.running {
                t().series[1]
            } else {
                t().soft
            },
        );
        c.text(
            if ctrl.running {
                "共享中"
            } else if ctrl.wanted {
                "连接中"
            } else {
                "未共享"
            },
            rect(130., 9., 57., 22.),
            Small,
            Center,
            t().text,
        );
        for (x, label, action) in [
            (582., "均衡器", Action::Equalizer),
            (665., "教程", Action::Guide),
            (748., "设置", Action::Options),
        ] {
            self.button(c, f, rect(x, 6., 74., 28.), label, false, action);
        }
        self.left(c, f, &ctrl);
        c.clip(rect(326., 46., 520., 580.), || {
            self.right(c, f, &ctrl.config)
        });
        if !self.expanded {
            return;
        }
        let total = 771.;
        c.fill(
            rect(849., 50. + self.top / total * 576., 3., 576. * 576. / total),
            1.5,
            t().outline,
        );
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
                self.top = if self.expanded { 195. } else { 0. };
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
            self.top = (self.top - dir * 52.).clamp(0., if self.expanded { 195. } else { 0. });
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
