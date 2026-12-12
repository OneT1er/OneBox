use crate::{
    audio::Device,
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    machine::{Memory, Plan},
    panel::{HEADER, Panel, WIDTH},
    prefs,
    wire::Snapshot,
};
use std::{collections::VecDeque, time::Instant};

const BG: u32 = 0x191821;
const CARD: u32 = 0x252431;
const RAISED: u32 = 0x343346;
const TEXT: u32 = 0xf1f0fa;
const SOFT: u32 = 0xb1aec9;
const ACCENT: u32 = 0xaaa9ff;
const PRIMARY: u32 = 0x8e8cd8;
const MINT: u32 = 0x70d9c4;
const WARN: u32 = 0xffac76;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Lock,
    Fold,
    Hide,
    Settings,
    Power,
    Output,
    Volume,
    Mute,
    Clean,
    Monitor,
    Clipboard,
    Translate,
    ImageTranslate,
    Slot(usize),
}

pub struct Hit(pub Rect, pub Action);
pub fn hit(hits: &[Hit], x: f32, y: f32) -> Option<Action> {
    hits.iter()
        .rev()
        .find(|Hit(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|h| h.1)
}

const TRACK: f32 = 44.;
const LENGTH: f32 = 172.;
pub fn volume_at(x: f32) -> u32 {
    (((x - TRACK) / LENGTH).clamp(0., 1.) * 100.).round() as u32
}

#[derive(Default)]
pub struct View {
    pub temp: bool,
    pub power: bool,
    pub audio: bool,
    pub mem: bool,
    pub tools: Vec<(Action, &'static str)>,
    pub launcher: Option<crate::launcher::Launcher>,
    pub plans: Vec<Plan>,
    pub devices: Vec<Device>,
    pub volume: Option<(u32, bool)>,
    pub memory: Option<Memory>,
    pub cache: Option<u64>,
    pub snapshot: Option<Snapshot>,
    pub history: VecDeque<(Instant, Option<f32>, Option<f32>)>,
    pub status: Option<(Instant, String)>,
    pub hover: Option<Action>,
    pub warn: i32,
}

impl View {
    pub fn load() -> Self {
        let mut tools = Vec::new();
        if prefs::module("Translate") {
            tools.push((Action::Translate, "文本翻译"));
            tools.push((Action::ImageTranslate, "图片翻译"));
        }
        if prefs::module("Clipboard") {
            tools.push((Action::Clipboard, "剪贴板"));
        }
        Self {
            tools,
            temp: prefs::module("Temp"),
            power: prefs::module("Power"),
            audio: prefs::module("Audio"),
            mem: prefs::module("Mem"),
            launcher: prefs::module("Launcher").then(crate::launcher::Launcher::load),
            warn: prefs::number("Temp.WarnC").unwrap_or(80),
            ..Self::default()
        }
    }

    pub fn height(&self, panel: &Panel) -> f32 {
        if !panel.expanded() {
            return HEADER;
        }
        HEADER
            + if self.temp { 82. } else { 0. }
            + if self.power { 52. } else { 0. }
            + if self.audio { 84. } else { 0. }
            + if self.mem { 88. } else { 0. }
            + if self.tools.is_empty() { 0. } else { 42. }
            + if self.launcher.is_some() { 48. } else { 0. }
            + if self.status.is_some() { 28. } else { 0. }
    }

    pub fn update(&mut self, snapshot: Option<Snapshot>) {
        let now = Instant::now();
        self.snapshot = snapshot.filter(|s| s.ready);
        let (cpu, gpu) = self.readings();
        self.history.push_back((now, cpu, gpu));
        while self
            .history
            .front()
            .is_some_and(|s| now.duration_since(s.0).as_secs() > 90)
        {
            self.history.pop_front();
        }
    }
    fn readings(&self) -> (Option<f32>, Option<f32>) {
        (
            self.snapshot.as_ref().and_then(|s| s.cpu_temperature),
            self.snapshot.as_ref().and_then(|s| s.gpu_temperature),
        )
    }

    pub fn draw(&self, c: &Canvas, panel: &Panel) -> Vec<Hit> {
        let mut hits = Vec::new();
        let mut button = |bounds: Rect, action: Action, label: &str, tint: u32| {
            hits.push(Hit(bounds, action));
            if self.hover == Some(action) {
                c.fill(bounds, 7., RAISED);
            }
            c.text(label, bounds, Icon, Center, tint);
        };
        let h = self.height(panel);
        c.fill(rect(0., 0., WIDTH, h), 13., 0x45435a);
        c.fill(rect(1., 1., WIDTH - 2., h - 2.), 12., BG);
        c.fill(rect(12., 11., 18., 18.), 5., PRIMARY);
        c.fill(rect(16., 15., 10., 10.), 3., BG);
        c.fill(rect(21., 20., 5., 5.), 1.5, 0xd3d1ff);
        c.text(
            "OneBox",
            rect(37., 0., 66., HEADER),
            if panel.expanded() { Brand } else { Heading },
            Left,
            TEXT,
        );
        let (cpu, gpu) = self.readings();
        let temp = |v: Option<f32>| v.map_or_else(|| "--".into(), |v| format!("{v:.0}°"));
        if !panel.expanded() {
            let mut values = Vec::new();
            if self.temp {
                values.push(format!("CPU {}  GPU {}", temp(cpu), temp(gpu)))
            }
            if self.mem
                && let Some(m) = self.memory
            {
                values.push(format!("内存 {}%", m.percent))
            }
            c.text(
                &values.join("  "),
                rect(91., 0., 151., HEADER),
                Small,
                Right,
                SOFT,
            );
            button(rect(244., 5., 30., 30.), Action::Fold, "\u{e70d}", ACCENT);
            return hits;
        }
        button(rect(150., 5., 30., 30.), Action::Settings, "\u{e713}", SOFT);
        button(
            rect(181., 5., 30., 30.),
            Action::Lock,
            if panel.locked { "\u{e72e}" } else { "\u{e785}" },
            if panel.locked { ACCENT } else { SOFT },
        );
        button(rect(212., 5., 30., 30.), Action::Fold, "\u{e70e}", SOFT);
        button(rect(243., 5., 30., 30.), Action::Hide, "\u{e711}", SOFT);
        let mut y = HEADER;
        if self.temp {
            let card = rect(8., y, 264., 74.);
            c.fill(
                card,
                10.,
                if self.hover == Some(Action::Monitor) {
                    0x2d2c3e
                } else {
                    CARD
                },
            );
            hits.push(Hit(card, Action::Monitor));
            c.line((140., y + 13.), (140., y + 61.), 1., 0x3b3950);
            for (x, label, reading, tint) in [(20., "CPU", cpu, ACCENT), (152., "GPU", gpu, MINT)] {
                c.text(label, rect(x, y + 6., 40., 22.), Heading, Left, tint);
                c.text(
                    &temp(reading),
                    rect(x + 44., y + 4., 64., 26.),
                    Number,
                    Right,
                    if reading.is_some_and(|v| v >= self.warn as f32) {
                        WARN
                    } else {
                        TEXT
                    },
                );
                let mut prev = None;
                if let Some(last) = self.history.back() {
                    for &(time, cv, gv) in &self.history {
                        let value = if label == "CPU" { cv } else { gv };
                        let Some(v) = value else {
                            prev = None;
                            continue;
                        };
                        let point = (
                            x + 108. - last.0.duration_since(time).as_secs_f32() * 1.2,
                            y + 65. - v.clamp(0., 100.) * 0.32,
                        );
                        if let Some((then, start)) = prev
                            && time.duration_since(then).as_secs_f32() <= 5.
                        {
                            c.line(start, point, 1.5, tint);
                        }
                        prev = Some((time, point));
                    }
                }
                if reading.is_none() {
                    c.text(
                        "暂未收到读数",
                        rect(x, y + 32., 110., 25.),
                        Small,
                        Left,
                        SOFT,
                    );
                }
            }
            y += 82.;
        }
        if self.power {
            let area = rect(8., y, 264., 44.);
            c.fill(
                area,
                10.,
                if self.hover == Some(Action::Power) {
                    RAISED
                } else {
                    CARD
                },
            );
            hits.push(Hit(area, Action::Power));
            c.text("\u{e945}", rect(16., y, 24., 44.), Icon, Center, ACCENT);
            c.text("电源计划", rect(46., y, 65., 44.), Heading, Left, TEXT);
            let active = self
                .plans
                .iter()
                .find(|p| p.active)
                .map_or("暂无方案", |p| p.name.as_str());
            c.text(active, rect(115., y, 120., 44.), Label, Right, SOFT);
            c.text("\u{e70d}", rect(238., y, 26., 44.), Icon, Center, SOFT);
            y += 52.;
        }
        if self.audio {
            c.fill(rect(8., y, 264., 76.), 10., CARD);
            let output = rect(12., y + 4., 256., 34.);
            hits.push(Hit(output, Action::Output));
            if self.hover == Some(Action::Output) {
                c.fill(output, 7., RAISED);
            }
            let device = self
                .devices
                .iter()
                .find(|d| d.active)
                .map_or("选择输出设备", |d| d.name.as_str());
            c.text(
                "\u{e7f5}",
                rect(16., y + 4., 24., 34.),
                Icon,
                Center,
                ACCENT,
            );
            c.text(device, rect(46., y + 4., 188., 34.), Heading, Left, TEXT);
            c.text("\u{e70d}", rect(238., y + 4., 26., 34.), Icon, Center, SOFT);
            let (level, muted) = self.volume.unwrap_or_default();
            let mute = rect(12., y + 38., 30., 30.);
            if self.hover == Some(Action::Mute) {
                c.fill(mute, 7., RAISED);
            }
            c.text(
                if muted { "\u{e74f}" } else { "\u{e767}" },
                mute,
                Icon,
                Center,
                if muted { WARN } else { ACCENT },
            );
            c.fill(rect(TRACK, y + 51., LENGTH, 4.), 2., 0x49465e);
            let x = TRACK + level as f32 * LENGTH / 100.;
            c.fill(rect(TRACK, y + 51., x - TRACK, 4.), 2., PRIMARY);
            let radius = if self.hover == Some(Action::Volume) {
                7.
            } else {
                5.5
            };
            c.fill(
                rect(x - radius, y + 53. - radius, radius * 2., radius * 2.),
                radius,
                if muted { SOFT } else { 0xd6d5ff },
            );
            c.text(
                &self.volume.map_or("--".into(), |_| format!("{level}%")),
                rect(224., y + 38., 36., 30.),
                Label,
                Right,
                SOFT,
            );
            if self.volume.is_some() {
                hits.push(Hit(mute, Action::Mute));
                hits.push(Hit(rect(42., y + 38., 180., 30.), Action::Volume));
            }
            y += 84.;
        }
        if self.mem {
            c.fill(rect(8., y, 264., 80.), 10., CARD);
            c.text(
                "\u{e964}",
                rect(16., y + 6., 24., 26.),
                Icon,
                Center,
                ACCENT,
            );
            c.text("内存", rect(46., y + 6., 42., 26.), Heading, Left, TEXT);
            if let Some(m) = self.memory {
                let gib = 1073741824.;
                let used = m.total.saturating_sub(m.available);
                let used_w = 240. * (used as f32 / m.total.max(1) as f32);
                let cache_w = 240.
                    * (self.cache.unwrap_or_default().min(m.available) as f32
                        / m.total.max(1) as f32);
                c.text(
                    &format!("{}%", m.percent),
                    rect(86., y + 6., 60., 26.),
                    Heading,
                    Left,
                    ACCENT,
                );
                c.fill(rect(20., y + 39., 240., 5.), 2.5, 0x46455b);
                c.fill(rect(20., y + 39., used_w + cache_w, 5.), 2.5, 0x5e5c96);
                c.fill(
                    rect(20., y + 39., used_w, 5.),
                    2.5,
                    if m.percent >= 90 { WARN } else { PRIMARY },
                );
                c.text(
                    &format!("{:.1} / {:.0} GB", used as f64 / gib, m.total as f64 / gib),
                    rect(20., y + 48., 120., 24.),
                    Small,
                    Left,
                    SOFT,
                );
                if let Some(bytes) = self.cache {
                    c.text(
                        &format!("缓存 {:.1} GB", bytes as f64 / gib),
                        rect(142., y + 48., 118., 24.),
                        Small,
                        Right,
                        SOFT,
                    );
                }
            }
            let clean = rect(198., y + 7., 62., 24.);
            c.fill(
                clean,
                7.,
                if self.hover == Some(Action::Clean) {
                    0x514f79
                } else {
                    0x393853
                },
            );
            c.text("清理", clean, Heading, Center, 0xcecdfb);
            hits.push(Hit(clean, Action::Clean));
            y += 88.;
        }
        if !self.tools.is_empty() {
            let step = 270. / self.tools.len() as f32;
            for (i, &(action, label)) in self.tools.iter().enumerate() {
                let tile = rect(8. + i as f32 * step, y, step - 6., 34.);
                c.fill(
                    tile,
                    9.,
                    if self.hover == Some(action) {
                        RAISED
                    } else {
                        CARD
                    },
                );
                c.text(label, tile, Heading, Center, 0xcecdfb);
                hits.push(Hit(tile, action));
            }
            y += 42.;
        }
        if let Some(launcher) = &self.launcher {
            c.fill(rect(8., y, 264., 40.), 10., CARD);
            for i in 0..crate::launcher::SLOTS {
                let x = 15. + i as f32 * 31.5;
                let slot = rect(x, y + 6., 28., 28.);
                let action = Action::Slot(i);
                if i < launcher.paths.len() {
                    let path = &launcher.paths[i];
                    if self.hover == Some(action) {
                        c.fill(slot, 6., RAISED);
                    }
                    if !c.icon(path, rect(x + 4., y + 10., 20., 20.)) {
                        c.text(
                            if path.contains("://") {
                                "\u{e774}"
                            } else {
                                "\u{e8a5}"
                            },
                            slot,
                            Icon,
                            Center,
                            ACCENT,
                        );
                    }
                    hits.push(Hit(slot, action));
                } else if i == launcher.paths.len() {
                    c.fill(
                        slot,
                        6.,
                        if self.hover == Some(action) {
                            0x514f79
                        } else {
                            0x393853
                        },
                    );
                    c.text("\u{e710}", slot, Icon, Center, ACCENT);
                    hits.push(Hit(slot, action));
                } else {
                    c.fill(slot, 6., 0x373647);
                    c.fill(rect(x + 1., y + 7., 26., 26.), 5., CARD);
                }
            }
            y += 48.;
        }
        if let Some((_, msg)) = &self.status {
            c.text(msg, rect(12., y, 256., 22.), Small, Center, SOFT);
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volume_range_and_half_open_hit_rects() {
        assert_eq!(
            [volume_at(-100.), volume_at(130.), volume_at(900.)],
            [0, 50, 100]
        );
        let hits = [
            Hit(rect(0., 0., 16., 20.), Action::Mute),
            Hit(rect(16., 0., 50., 20.), Action::Volume),
        ];
        assert_eq!(hit(&hits, 16., 19.), Some(Action::Volume));
        assert!(hit(&hits, 16., 20.).is_none());
    }
}
