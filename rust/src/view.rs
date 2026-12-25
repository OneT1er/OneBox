use crate::theme::t;
use crate::{
    audio::Device,
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    machine::{Memory, Plan},
    panel::{HEADER, Panel, WIDTH},
    prefs,
    wire::Snapshot,
};
use std::time::Instant;
mod monitor;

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
    MoreMetrics,
    OneMic,
    Studio(crate::studio::control::Button),
    Clipboard,
    Translate,
    Gallery,
    Trend,
    Plan(usize),
    Device(usize),
    Slot(usize),
}

pub struct Hit(pub Rect, pub Action);
pub fn hit(hits: &[Hit], x: f32, y: f32) -> Option<Action> {
    hits.iter()
        .rev()
        .find(|Hit(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|h| h.1)
}

const TRACK: f32 = 57.;
const LENGTH: f32 = 164.;
pub fn volume_at(x: f32) -> u32 {
    (((x - TRACK) / LENGTH).clamp(0., 1.) * 100.).round() as u32
}

#[derive(Default)]
pub struct View {
    pub temp: bool,
    pub power: bool,
    pub audio: bool,
    pub mem: bool,
    pub power_closed: bool,
    pub audio_closed: bool,
    pub metrics_closed: bool,
    pub studio_closed: bool,
    pub studio: Option<crate::studio::control::Shared>,
    pub tools: Vec<(Action, &'static str, &'static str)>,
    pub launcher: Option<crate::launcher::Launcher>,
    pub plans: Vec<Plan>,
    pub devices: Vec<Device>,
    pub volume: Option<(u32, bool)>,
    pub memory: Option<Memory>,
    pub cache: Option<u64>,
    pub snapshot: Option<Snapshot>,
    monitor: monitor::Monitor,
    pub status: Option<(Instant, String)>,
    pub hover: Option<Action>,
    pub hover_started: Option<Instant>,
    pub tooltip: bool,
}

impl View {
    pub fn load() -> Self {
        let mut tools = Vec::new();
        if prefs::module("Translate") {
            tools.push((Action::Translate, "翻译", "Translate"));
        }
        if prefs::module("Temp") && prefs::enabled("Perf.ShowChart", true) {
            tools.push((Action::Trend, "趋势", "Performance"));
        }
        if prefs::module("Clipboard") {
            tools.push((Action::Clipboard, "剪贴板", "Clipboard"));
        }
        if prefs::module("Gallery") {
            tools.push((Action::Gallery, "截图", "Gallery"));
        }
        Self {
            tools,
            power_closed: prefs::enabled("UI.PowerCollapsed", false),
            audio_closed: prefs::enabled("UI.AudioCollapsed", false),
            metrics_closed: prefs::enabled("UI.MetricsCollapsed", false),
            studio_closed: prefs::enabled("UI.OneMicCollapsed", false),
            studio: prefs::module("OneMic").then(crate::studio::control::Controller::load),
            temp: prefs::module("Temp"),
            power: prefs::module("Power"),
            audio: prefs::module("Audio"),
            mem: prefs::module("Mem"),
            launcher: prefs::module("Launcher").then(crate::launcher::Launcher::load),
            monitor: monitor::Monitor::load(),
            ..Self::default()
        }
    }

    fn power_height(&self) -> f32 {
        if self.power_closed {
            40.
        } else if self.plans.is_empty() {
            65.
        } else {
            50. + self.plans.len().div_ceil(3) as f32 * 32.
        }
    }
    fn audio_height(&self) -> f32 {
        if self.audio_closed {
            40.
        } else {
            82. + self.devices.len().max(1) as f32 * 34.
        }
    }
    pub fn height(&self, panel: &Panel) -> f32 {
        if !panel.expanded() {
            return HEADER + 2.;
        }
        HEADER
            + 2.
            + if self.temp {
                if self.metrics_closed {
                    48.
                } else {
                    self.monitor.height() + 8.
                }
            } else {
                0.
            }
            + if self.power {
                self.power_height() + 8.
            } else {
                0.
            }
            + if self.audio {
                self.audio_height() + 8.
            } else {
                0.
            }
            + if self.studio.is_some() {
                if self.studio_closed { 48. } else { 152. }
            } else {
                0.
            }
            + if self.mem { 98. } else { 0. }
            + if self.tools.is_empty() { 0. } else { 64. }
            + if self.launcher.is_some() { 52. } else { 0. }
            + if self.status.is_some() { 28. } else { 0. }
    }

    pub fn update(&mut self, snapshot: Option<Snapshot>) {
        self.snapshot = snapshot.filter(|s| s.ready);
        self.monitor.update(self.snapshot.as_ref());
    }
    pub fn toggle_more(&mut self) {
        self.monitor.more = !self.monitor.more;
    }
    pub fn keep_monitor(&mut self, old: &mut Self, reload: bool) {
        self.snapshot = old.snapshot.take();
        if reload {
            self.monitor.update(self.snapshot.as_ref());
        } else {
            std::mem::swap(&mut self.monitor, &mut old.monitor);
        }
    }
    fn readings(&self) -> (Option<f32>, Option<f32>) {
        (
            self.snapshot.as_ref().and_then(|s| s.cpu_temperature),
            self.snapshot.as_ref().and_then(|s| s.gpu_temperature),
        )
    }

    pub fn set_hover(&mut self, hover: Option<Action>) {
        self.hover = hover;
        self.tooltip = false;
        self.hover_started = hover.map(|_| Instant::now());
    }
    pub fn poll_tooltip(&mut self) -> bool {
        if let Some(start) = self.hover_started {
            let elapsed = start.elapsed().as_millis();
            let active = (450..6000).contains(&elapsed);
            if self.tooltip != active {
                self.tooltip = active;
                return true;
            }
        }
        false
    }
    fn tip(&self, action: Action, panel: &Panel) -> Option<&str> {
        use crate::studio::control::Button;
        Some(match action {
            Action::Studio(key) => match key {
                Button::Open => "打开 OneMic 工作室",
                Button::Share => "开始或停止共享",
                Button::Monitor => "切换本地监听",
                Button::Music => "切换 BGM 分享",
                Button::Noise => "切换实时降噪",
                Button::Eq => "切换均衡器",
                Button::Explode => "切换炸麦效果",
                Button::Settings => "OneMic 设置",
            },
            Action::Slot(i) => {
                let Some(path) = self.launcher.as_ref()?.paths.get(i) else {
                    return Some("拖入程序、快捷方式、文件夹或网址");
                };
                if path.contains("://") {
                    path.split(['?', '#']).next()?
                } else {
                    path
                }
            }
            Action::Device(i) => &self.devices.get(i)?.name,
            Action::Lock => {
                if panel.locked {
                    "解锁位置"
                } else {
                    "锁定位置"
                }
            }
            Action::Hide => "隐藏到托盘",
            Action::Fold => "折叠窗口",
            Action::Mute => "切换静音",
            Action::Monitor => {
                if self.metrics_closed {
                    "展开硬件监控"
                } else {
                    "折叠硬件监控"
                }
            }
            _ => return None,
        })
    }
    pub fn draw(&self, c: &Canvas, panel: &Panel) -> Vec<Hit> {
        let mut hits = Vec::new();
        let mut button = |bounds: Rect, action: Action, label: &str, tint: u32| {
            hits.push(Hit(bounds, action));
            if self.hover == Some(action) {
                c.fill(bounds, 7., t().raised);
            }
            c.symbol(
                label,
                rect(bounds.left + 8., bounds.top + 8., 16., 16.),
                tint,
            );
        };
        let h = self.height(panel);
        c.fill(rect(0., 0., WIDTH, h), 12., t().border);
        c.fill(rect(1., 1., WIDTH - 2., h - 2.), 11., t().bg);
        c.fill(rect(12., 11., 18., 18.), 5., t().primary);
        c.fill(rect(16., 15., 10., 10.), 3., t().bg);
        c.fill(rect(21., 20., 5., 5.), 1.5, t().accent_text);
        c.text("OneBox", rect(39., 1., 62., HEADER), Brand, Left, t().text);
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
                t().soft,
            );
            button(
                rect(243., 5., 32., 32.),
                Action::Fold,
                "ChevronDown",
                t().soft,
            );
            return hits;
        }
        button(
            rect(179., 5., 32., 32.),
            Action::Lock,
            if panel.locked { "Lock" } else { "Unlock" },
            if panel.locked { t().primary } else { t().soft },
        );
        button(
            rect(211., 5., 32., 32.),
            Action::Fold,
            "ChevronUp",
            t().soft,
        );
        button(rect(243., 5., 32., 32.), Action::Hide, "Close", t().soft);
        let mut y = HEADER + 1.;
        let header =
            |y: f32, height: f32, action: Action, icon: &str, label: &str, closed: bool| {
                c.fill(rect(9., y, 262., height), 10., t().card);
                let r = rect(12., y + 3., 256., 34.);
                if self.hover == Some(action) {
                    c.fill(r, 8., t().hover)
                }
                c.symbol(icon, rect(19., y + 13., 14., 14.), t().primary);
                c.text(label, rect(39., y, 170., 40.), Heading, Left, t().text);
                c.symbol(
                    if closed {
                        "ChevronRight"
                    } else {
                        "ChevronDown"
                    },
                    rect(247., y + 13., 14., 14.),
                    t().disabled,
                );
                Hit(r, action)
            };
        if self.temp && self.metrics_closed {
            hits.push(header(
                y,
                40.,
                Action::Monitor,
                "Temperature",
                "硬件监控",
                true,
            ));
            y += 48.;
        } else if self.temp {
            self.monitor.draw(c, y, self.hover, &mut hits);
            y += self.monitor.height() + 8.;
        }
        if self.power {
            let h = self.power_height();
            hits.push(header(
                y,
                h,
                Action::Power,
                "Power",
                "电源计划",
                self.power_closed,
            ));
            if !self.power_closed {
                if self.plans.is_empty() {
                    c.text(
                        "未找到电源计划",
                        rect(19., y + 36., 242., 20.),
                        Small,
                        Left,
                        t().soft,
                    );
                } else {
                    c.fill(rect(19., y + 38., 242., h - 48.), 8., t().bg);
                    let stride = 240. / self.plans.len().min(3) as f32;
                    for (i, p) in self.plans.iter().enumerate() {
                        let r = rect(
                            21. + (i % 3) as f32 * stride,
                            y + 40. + (i / 3) as f32 * 32.,
                            stride - 2.,
                            30.,
                        );
                        let action = Action::Plan(i);
                        if p.active || self.hover == Some(action) {
                            c.fill(r, 6., if p.active { t().selected } else { t().hover });
                        }
                        let text = Rect {
                            left: r.left + 4.,
                            right: r.right - 4.,
                            ..r
                        };
                        c.text(
                            &p.name,
                            text,
                            if p.active { Heading } else { Label },
                            Center,
                            if p.active { t().text } else { t().soft },
                        );
                        hits.push(Hit(r, action));
                    }
                }
            }
            y += h + 8.;
        }
        if self.audio {
            let h = self.audio_height();
            hits.push(header(
                y,
                h,
                Action::Output,
                "Audio",
                "音频输出",
                self.audio_closed,
            ));
            if !self.audio_closed {
                if self.devices.is_empty() {
                    c.text(
                        "未找到音频输出",
                        rect(19., y + 36., 242., 32.),
                        Small,
                        Left,
                        t().soft,
                    );
                }
                for (i, device) in self.devices.iter().enumerate() {
                    let top = y + 37. + i as f32 * 34.;
                    let row = rect(19., top, 242., 32.);
                    let action = Action::Device(i);
                    if self.hover == Some(action) {
                        c.fill(row, 6., t().hover);
                    } else if device.active {
                        c.fill(row, 6., t().raised);
                    }
                    c.fill(
                        rect(27., top + 13., 6., 6.),
                        3.,
                        if device.active {
                            t().primary
                        } else {
                            t().switch_off
                        },
                    );
                    let mut end = 253.;
                    if device.active {
                        c.line((240., top + 16.), (244., top + 20.), 2., t().primary);
                        c.line((244., top + 20.), (252., top + 12.), 2., t().primary);
                        end -= 22.;
                    }
                    if let Some(key) = device.hotkey.filter(|n| *n != 0) {
                        let label = crate::desktop::shortcut_name(key);
                        let width = (label.chars().count() as f32 * 6.5).min(115.);
                        c.text(
                            &label,
                            rect(end - width, top, width, 32.),
                            Small,
                            Right,
                            t().faint,
                        );
                        end -= width + 8.;
                    }
                    c.text(
                        &device.name,
                        rect(41., top, end - 41., 32.),
                        Label,
                        Left,
                        if device.active { t().text } else { t().soft },
                    );
                    hits.push(Hit(row, action));
                }
                let (level, muted) = self.volume.unwrap_or_default();
                let top = y + h - 42.;
                let mute = rect(19., top, 32., 32.);
                if self.hover == Some(Action::Mute) {
                    c.fill(mute, 6., t().hover)
                }
                c.symbol(
                    if muted { "Mute" } else { "Audio" },
                    rect(27., top + 8., 16., 16.),
                    t().soft,
                );
                let bar = rect(TRACK, top + 2., LENGTH, 28.);
                c.fill(bar, 8., t().bg);
                let w = (level.min(100) as f32 / 100.) * (LENGTH - 4.);
                if w > 0. {
                    let r = (w * 0.5).min(7.);
                    c.fill(rect(TRACK + 1., top + 3., w, 26.), r, t().active);
                    c.fill(rect(TRACK + 1. + w - r, top + 3., r, 26.), 0., t().active);
                }
                c.fill(
                    rect(TRACK + 1. + w, top + 3., 2., 26.),
                    0.,
                    if self.hover == Some(Action::Volume) {
                        t().accent_text
                    } else {
                        t().primary
                    },
                );
                c.text(
                    &self.volume.map_or("--".to_owned(), |_| level.to_string()),
                    rect(229., top, 32., 32.),
                    Brand,
                    Right,
                    t().text,
                );
                if self.volume.is_some() {
                    hits.push(Hit(mute, Action::Mute));
                    hits.push(Hit(bar, Action::Volume));
                }
            }
            y += h + 8.;
        }
        if let Some(studio) = &self.studio {
            use crate::studio::control::{BUTTONS, Button};
            let controller = studio.borrow();
            let h = if self.studio_closed { 40. } else { 144. };
            hits.push(header(
                y,
                h,
                Action::OneMic,
                "OneMic",
                "OneMic",
                self.studio_closed,
            ));
            let s = &controller.config;
            let noise = if s.denoise {
                format!("降噪 {}", s.model)
            } else {
                "降噪关".into()
            };
            let sharing = if controller.running {
                "共享中"
            } else if controller.wanted {
                "连接中"
            } else {
                "未共享"
            };
            c.text(
                &format!("{noise} · {sharing}"),
                rect(92., y, 148., 40.),
                Small,
                Right,
                t().soft,
            );
            if !self.studio_closed {
                for (i, button) in BUTTONS.into_iter().enumerate() {
                    let x = 19. + (i % 4) as f32 * 62.;
                    let top = y + 38. + (i / 4) as f32 * 50.;
                    let r = rect(x, top, 56., 44.);
                    let (symbol, active) = controller.state(button);
                    let action = Action::Studio(button);
                    c.fill(
                        r,
                        7.,
                        if active {
                            t().primary
                        } else if self.hover == Some(action) {
                            t().hover
                        } else {
                            t().raised
                        },
                    );
                    if active {
                        c.fill(rect(x + 1., top + 1., 54., 42.), 6., t().selected);
                    }
                    c.symbol(
                        symbol,
                        rect(x + 19., top + 13., 18., 18.),
                        if button == Button::Explode {
                            t().danger
                        } else if active {
                            t().text
                        } else {
                            t().soft
                        },
                    );
                    hits.push(Hit(r, action));
                }
            }
            y += h + 8.;
        }
        if self.mem {
            c.fill(rect(9., y, 262., 90.), 10., t().card);
            c.symbol("MemoryClean", rect(19., y + 12., 14., 14.), t().primary);
            c.text("内存", rect(39., y + 9., 85., 20.), Heading, Left, t().text);
            if let Some(m) = self.memory {
                let gib = 1073741824.;
                let used = m.total.saturating_sub(m.available);
                let used_w = 242. * used as f32 / m.total.max(1) as f32;
                let cache_w = 242. * self.cache.unwrap_or_default().min(m.available) as f32
                    / m.total.max(1) as f32;
                c.text(
                    &format!("{}%", m.percent),
                    rect(194., y + 9., 67., 20.),
                    Label,
                    Right,
                    t().text,
                );
                c.fill(rect(19., y + 36., 242., 6.), 3., t().selected);
                c.fill(rect(19., y + 36., used_w, 6.), 3., t().primary);
                c.fill(
                    rect(19. + (used_w - 3.).max(0.), y + 36., used_w.min(3.), 6.),
                    0.,
                    t().primary,
                );
                c.fill(rect(19. + used_w, y + 36., cache_w, 6.), 0., t().cache);
                let mut detail =
                    format!("{:.1} / {:.0} GB", used as f64 / gib, m.total as f64 / gib);
                if let Some(bytes) = self.cache {
                    detail.push_str(&format!(" · 缓存 {:.1} GB", bytes as f64 / gib));
                }
                c.text(
                    &detail,
                    rect(19., y + 50., 164., 30.),
                    Small,
                    Left,
                    t().soft,
                );
            }
            let clean = rect(187., y + 50., 74., 30.);
            c.fill(
                clean,
                6.,
                if self.hover == Some(Action::Clean) {
                    t().button_hover
                } else {
                    t().primary
                },
            );
            c.text("立即清理", clean, Heading, Center, t().bg);
            hits.push(Hit(clean, Action::Clean));
            y += 98.;
        }
        if !self.tools.is_empty() {
            let step = 268. / self.tools.len() as f32;
            for (i, &(action, label, glyph)) in self.tools.iter().enumerate() {
                let x = 9. + i as f32 * step;
                let tile = rect(x, y, step - 6., 56.);
                c.fill(
                    tile,
                    6.,
                    if self.hover == Some(action) {
                        t().hover
                    } else {
                        t().card
                    },
                );
                c.symbol(glyph, rect(x + step / 2. - 12., 9. + y, 18., 18.), t().soft);
                c.text(
                    label,
                    rect(x, y + 30., step - 6., 18.),
                    Small,
                    Center,
                    t().soft,
                );
                hits.push(Hit(tile, action));
            }
            y += 64.;
        }
        if let Some(launcher) = &self.launcher {
            c.fill(rect(9., y, 262., 44.), 10., t().card);
            for i in 0..crate::launcher::SLOTS {
                let x = 17. + i as f32 * 31.25;
                let slot = rect(x, y + 8., 27.25, 28.);
                let action = Action::Slot(i);
                if let Some(path) = launcher.paths.get(i) {
                    c.fill(
                        slot,
                        6.,
                        if self.hover == Some(action) {
                            t().hover
                        } else {
                            t().raised
                        },
                    );
                    let image = rect(x + 4.625, y + 13., 18., 18.);
                    if !c.icon(path, image) {
                        c.symbol(
                            if path.contains("://") || crate::favicon::shortcut(path) {
                                "Url"
                            } else {
                                "Launcher"
                            },
                            image,
                            t().primary,
                        );
                    }
                    hits.push(Hit(slot, action));
                } else {
                    let add = i == launcher.paths.len();
                    c.fill(slot, 6., if add { t().switch_off } else { t().border });
                    c.fill(
                        rect(x + 1., y + 9., 25.25, 26.),
                        5.,
                        if self.hover == Some(action) {
                            t().hover
                        } else {
                            t().card
                        },
                    );
                    if add {
                        c.line((x + 8., y + 22.), (x + 19., y + 22.), 1.6, t().soft);
                        c.line((x + 13.5, y + 16.5), (x + 13.5, y + 27.5), 1.6, t().soft);
                        hits.push(Hit(slot, action));
                    }
                }
            }
            y += 52.;
        }
        if let Some((_, msg)) = &self.status {
            c.text(msg, rect(12., y, 256., 22.), Small, Center, t().soft);
        }
        // Draw within the existing surface, outside the hovered control.
        // This keeps hit testing, auto-collapse and activation unchanged.
        if self.tooltip
            && let Some(action) = self.hover
            && let Some(label) = self.tip(action, panel)
            && let Some(Hit(r, _)) = hits.iter().find(|h| h.1 == action)
        {
            let w = (label
                .chars()
                .take(80)
                .map(|c| if c.is_ascii() { 7. } else { 13. })
                .sum::<f32>()
                + 22.)
                .clamp(54., WIDTH - 12.);
            let x = ((r.left + r.right - w) * 0.5).clamp(6., WIDTH - w - 6.);
            let y = if r.top > 39. {
                r.top - 34.
            } else {
                r.bottom + 4.
            };
            if y + 30. <= h {
                c.fill(rect(x, y, w, 29.), 7., t().outline);
                c.fill(rect(x + 1., y + 1., w - 2., 27.), 6., t().tooltip);
                c.text(
                    label,
                    rect(x + 8., y, w - 16., 29.),
                    Small,
                    Center,
                    t().text,
                );
            }
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hover_does_not_change_layout_or_reveal_web_parameters() {
        let mut v = View {
            launcher: Some(crate::launcher::Launcher {
                paths: vec!["https://example.org/title?token=secret#private".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let panel = Panel::default();
        let height = v.height(&panel);
        v.set_hover(Some(Action::Slot(0)));
        assert!(!v.poll_tooltip());
        v.hover_started = Some(Instant::now() - std::time::Duration::from_secs(1));
        assert!(v.poll_tooltip());
        assert_eq!(
            v.tip(Action::Slot(0), &panel),
            Some("https://example.org/title")
        );
        assert_eq!(v.height(&panel), height);
        v.set_hover(None);
        assert!(!v.tooltip);
    }
    #[test]
    fn volume_range_and_half_open_hit_rects() {
        assert_eq!(
            [volume_at(-100.), volume_at(139.), volume_at(900.)],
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
