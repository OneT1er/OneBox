//! The floating window: a header and a column of independent cards.
//! To add a card: one entry in `modules::MODULES`, one file in `view/` and
//! one line in `widget`.
use crate::{
    audio::Device,
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    machine::{Memory, Plan},
    modules,
    panel::{HEADER, Panel, WIDTH},
    prefs,
    theme::t,
    ui,
    wire::Snapshot,
};
use std::time::Instant;
mod audio;
mod launcher;
mod memory;
mod monitor;
mod power;
mod studio;
mod tools;
pub use audio::volume_at;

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

/// Space between cards, and the height of a folded one.
const GAP: f32 = 8.;
const FOLDED: f32 = 40.;
const MARGIN: f32 = 9.;

trait Widget {
    /// `None` while the module is off or has nothing to show.
    fn height(&self, view: &View) -> Option<f32>;
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>);
}
fn widget(id: &str) -> Option<&'static dyn Widget> {
    let card: &'static dyn Widget = match id {
        "Temp" => &monitor::Card,
        "Power" => &power::Card,
        "Audio" => &audio::Card,
        "OneMic" => &studio::Card,
        "Mem" => &memory::Card,
        modules::TOOLS => &tools::Card,
        "Launcher" => &launcher::Card,
        _ => return None,
    };
    Some(card)
}

/// A card with another fill, for one that is itself a button.
fn filled_card(c: &Canvas, r: Rect, fill: u32) {
    if t().dark {
        c.fill(r, t().card_radius, fill);
    } else {
        ui::outlined(c, r, t().card_radius, fill, t().border);
    }
}
/// Icon and name from the registry, and a chevron.
fn card_title(c: &Canvas, area: Rect, id: &str, closed: bool) {
    let (x, y) = (area.left + 10., area.top);
    if let Some(module) = modules::find(id) {
        c.symbol(module.icon, rect(x, y + 13., 14., 14.), t().primary);
        c.text(
            module.name,
            rect(x + 20., y, 170., FOLDED),
            Heading,
            Left,
            t().text,
        );
    }
    c.symbol(
        if closed {
            "ChevronRight"
        } else {
            "ChevronDown"
        },
        rect(area.right - 24., y + 13., 14., 14.),
        t().faint,
    );
}
/// The title row of a card that folds when it is clicked.
fn fold_header(view: &View, c: &Canvas, area: Rect, id: &str, action: Action, closed: bool) -> Hit {
    let r = rect(
        area.left + 3.,
        area.top + 3.,
        ui::width(area) - 6.,
        FOLDED - 6.,
    );
    if view.hover == Some(action) {
        c.fill(r, t().card_radius - 3., t().hover);
    }
    card_title(c, area, id, closed);
    Hit(r, action)
}

/// Card ids from top to bottom, including the hidden ones.
struct Order(Vec<&'static str>);
impl Default for Order {
    fn default() -> Self {
        Self(modules::parse(None))
    }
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
    order: Order,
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
            order: Order(modules::order()),
            ..Self::default()
        }
    }

    /// Visible cards from top to bottom, with the area each one takes.
    fn layout(&self) -> impl Iterator<Item = (&'static str, &'static dyn Widget, Rect)> {
        let mut y = HEADER + 1.;
        self.order.0.iter().filter_map(move |&id| {
            let card = widget(id)?;
            let area = rect(MARGIN, y, WIDTH - MARGIN * 2., card.height(self)?);
            y = area.bottom + GAP;
            Some((id, card, area))
        })
    }
    pub fn height(&self, panel: &Panel) -> f32 {
        if !panel.expanded() {
            return HEADER + 2.;
        }
        let cards: f32 = self.layout().map(|(_, _, r)| ui::height(r) + GAP).sum();
        HEADER + 2. + cards + if self.status.is_some() { 28. } else { 0. }
    }
    /// The card under a pointer position.
    pub fn card_at(&self, panel: &Panel, x: f32, y: f32) -> Option<&'static str> {
        self.layout()
            .find(|(_, _, r)| panel.expanded() && ui::contains(*r, x, y))
            .map(|(id, _, _)| id)
    }
    /// The order after a card trades places with its visible neighbour, or
    /// `None` at the end of the panel. Hidden cards keep their place.
    pub fn moved(&self, id: &str, up: bool) -> Option<Vec<&'static str>> {
        let shown: Vec<_> = self.layout().map(|(id, _, _)| id).collect();
        let at = shown.iter().position(|s| *s == id)?;
        let next = if up { at.checked_sub(1)? } else { at + 1 };
        let place = |id: &str| self.order.0.iter().position(|s| *s == id);
        Some(modules::moved(
            &self.order.0,
            place(id)?,
            place(shown.get(next)?)?,
        ))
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
        let h = self.height(panel);
        ui::window(c, WIDTH, h);
        self.draw_header(c, panel, &mut hits);
        if !panel.expanded() {
            return hits;
        }
        let mut y = HEADER + 1.;
        for (_, card, area) in self.layout() {
            card.draw(self, c, area, &mut hits);
            y = area.bottom + GAP;
        }
        if let Some((_, msg)) = &self.status {
            c.text(msg, rect(12., y, 256., 22.), Small, Center, t().soft);
        }
        self.draw_tooltip(c, panel, &hits, h);
        hits
    }
    fn draw_header(&self, c: &Canvas, panel: &Panel, hits: &mut Vec<Hit>) {
        ui::logo(c, 12., 11.);
        c.text("OneBox", rect(39., 1., 62., HEADER), Brand, Left, t().text);
        let mut button = |x: f32, action: Action, symbol: &str, tint: u32| {
            let r = rect(x, 5., 32., 32.);
            ui::icon_button(c, r, symbol, tint, self.hover == Some(action));
            hits.push(Hit(r, action));
        };
        if panel.expanded() {
            let (symbol, tint) = if panel.locked {
                ("Lock", t().primary)
            } else {
                ("Unlock", t().soft)
            };
            button(179., Action::Lock, symbol, tint);
            button(211., Action::Fold, "ChevronUp", t().soft);
            button(243., Action::Hide, "Close", t().soft);
            return;
        }
        button(243., Action::Fold, "ChevronDown", t().soft);
        let (cpu, gpu) = self.readings();
        let temp = |v: Option<f32>| v.map_or_else(|| "--".into(), |v| format!("{v:.0}°"));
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
    }
    /// Draw within the existing surface, outside the hovered control. This
    /// keeps hit testing, auto-collapse and activation unchanged.
    fn draw_tooltip(&self, c: &Canvas, panel: &Panel, hits: &[Hit], bottom: f32) {
        if self.tooltip
            && let Some(action) = self.hover
            && let Some(label) = self.tip(action, panel)
            && let Some(Hit(r, _)) = hits.iter().find(|h| h.1 == action)
        {
            let w = (c.measure(label, Small, 2000.).0 + 20.).clamp(54., WIDTH - 12.);
            let x = ((r.left + r.right - w) * 0.5).clamp(6., WIDTH - w - 6.);
            let y = if r.top > 39. {
                r.top - 34.
            } else {
                r.bottom + 4.
            };
            if y + 30. <= bottom {
                ui::tooltip(c, rect(x, y, w, 29.), label);
            }
        }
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
    fn every_card_has_a_widget() {
        for module in modules::cards() {
            assert!(widget(module.id).is_some(), "{}", module.id);
        }
        assert!(modules::shortcuts().all(|m| widget(m.id).is_none()));
    }
    #[test]
    fn cards_stack_in_saved_order_and_moves_skip_hidden_ones() {
        let view = View {
            power: true,
            mem: true,
            temp: true,
            metrics_closed: true,
            order: Order(modules::parse(Some("Mem,Audio,Power,Temp"))),
            ..Default::default()
        };
        let mut panel = Panel::default();
        let shown: Vec<_> = view.layout().map(|(id, _, r)| (id, r.top)).collect();
        assert_eq!(shown, [("Mem", 41.), ("Power", 139.), ("Temp", 212.)]);
        assert_eq!(view.height(&panel), 261.);
        assert_eq!(view.card_at(&panel, 20., 140.), Some("Power"));
        // The gap between two cards belongs to neither.
        assert_eq!(view.card_at(&panel, 20., 134.), None);
        assert!(view.moved("Mem", true).is_none());
        assert!(view.moved("Temp", false).is_none());
        // 音频输出 is off, so one step up passes it.
        let next = view.moved("Power", true).unwrap();
        let place = |id| next.iter().position(|s| *s == id);
        assert!(place("Power") < place("Mem"));
        assert!(place("Mem") < place("Audio"));
        panel.toggle();
        assert_eq!(view.card_at(&panel, 20., 20.), None);
        assert_eq!(view.height(&panel), HEADER + 2.);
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
