use super::{control::Shared, dsp::HZ};
use crate::theme::t;
use crate::{
    drawing::{Align::*, Canvas, Font::*, Rect, rect},
    ui,
    windows_ui::{self, Content, Frame},
};
use windows::{Win32::Foundation::HWND, core::Result};

const NAMES: [&str; 8] = [
    "Flat", "Voice", "Warm", "Bright", "Bass", "Radio", "Presence", "Custom",
];
const LABELS: [&str; 8] = [
    "平直",
    "清晰人声",
    "温暖",
    "明亮",
    "低音",
    "电台",
    "临场感",
    "自定义",
];
const CURVES: [[i8; 10]; 7] = [
    [0; 10],
    [-6, -4, -2, 0, 1, 2, 3, 2, 0, -2],
    [0, 2, 3, 2, 0, 0, -1, -2, -2, -3],
    [-3, -2, -1, 0, 0, 1, 2, 3, 3, 2],
    [5, 4, 3, 1, 0, 0, 0, 0, 0, 0],
    [-12, -10, -6, 1, 3, 4, 3, 0, -6, -10],
    [-4, -3, -2, 0, 1, 3, 4, 3, 1, 0],
];
// Shared by painting and hit testing.
fn power_box() -> Rect {
    rect(592., 44., 98., 28.)
}
fn preset_box() -> Rect {
    rect(16., 82., 674., 32.)
}
pub struct Equalizer {
    state: Shared,
    selected: Option<usize>,
}
impl Drop for Equalizer {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.equalizer = None;
        }
    }
}
impl Equalizer {
    pub fn new(state: Shared) -> Self {
        Self {
            state,
            selected: None,
        }
    }
    pub fn open(owner: HWND, state: Shared) -> Result<HWND> {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};
        let previous = state.borrow().equalizer;
        if let Some(hwnd) = previous
            && unsafe { IsWindow(Some(hwnd)).as_bool() }
        {
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(hwnd);
        }
        let hwnd = windows_ui::open(
            owner,
            "OneMic · 均衡器",
            706.,
            390.,
            Self::new(state.clone()),
        )?;
        state.borrow_mut().equalizer = Some(hwnd);
        Ok(hwnd)
    }
    fn adjust(&self, i: usize, y: f32) -> Result<()> {
        let level = (((218. - y) / 6.5) * 2.).round().clamp(-24., 24.) * 0.5;
        self.state.borrow_mut().edit(|s| {
            s.bands[i] = level;
            s.custom_bands = s.bands;
            s.eq_preset = "Custom".into();
            s.eq = true;
        })
    }
}
impl Content for Equalizer {
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Equalizer", "OneMic · 十段均衡器");
        let state = self.state.borrow();
        let s = &state.config;
        c.text(
            "拖动圆点调整增益，范围 −12 到 +12 dB，只影响人声。",
            rect(16., 44., 520., 28.),
            Small,
            Left,
            t().soft,
        );
        let r = power_box();
        let hover = f.on(r);
        let ground = if hover { t().hover } else { t().card };
        ui::outlined(c, r, t().control_radius, ground, t().outline);
        let label = if s.eq { "已开启" } else { "已关闭" };
        c.text(label, rect(602., 44., 44., 28.), Small, Left, t().text);
        ui::switch(c, 648., 58., s.eq);
        let chosen = NAMES.iter().position(|name| s.eq_preset == *name);
        let over = ui::segments(preset_box(), NAMES.len())
            .into_iter()
            .position(|cell| f.on(cell));
        ui::segmented(c, preset_box(), &LABELS, chosen, over);
        ui::card(c, rect(16., 122., 674., 194.));
        for db in [-12, -6, 0, 6, 12] {
            let y = 218. - db as f32 * 6.5;
            c.text(
                &db.to_string(),
                rect(20., y - 10., 24., 20.),
                Small,
                Right,
                t().soft,
            );
            c.line(
                (50., y),
                (667., y),
                1.,
                if db == 0 { t().disabled } else { t().border },
            );
        }
        // A switched-off equalizer keeps its curve, drawn without the accent.
        let tint = if s.eq { t().primary } else { t().disabled };
        let near = f
            .over(46., 125., 628., 184.)
            .then(|| ((f.x - 66.) / 66.).round().clamp(0., 9.) as usize);
        let active = self.selected.or(near);
        let mut prev = None;
        for (i, hz) in HZ.into_iter().enumerate() {
            let (x, y) = (66. + i as f32 * 66., 218. - 6.5 * s.bands[i]);
            if let Some(last) = prev {
                c.line(last, (x, y), 2., tint);
            }
            prev = Some((x, y));
            let hz = if hz >= 1000. {
                format!("{}k", hz / 1000.)
            } else {
                hz.to_string()
            };
            c.text(&hz, rect(x - 28., 320., 56., 22.), Small, Center, t().soft);
            c.text(
                &format!("{:+.1}", s.bands[i]),
                rect(x - 28., 342., 56., 24.),
                Heading,
                Center,
                if active == Some(i) {
                    t().accent_text
                } else {
                    t().text
                },
            );
        }
        // The knobs go last, over the curve.
        for (i, band) in s.bands.iter().enumerate() {
            let (x, y) = (66. + i as f32 * 66., 218. - 6.5 * band);
            let d = if active == Some(i) { 16. } else { 12. };
            let r = rect(x - d / 2., y - d / 2., d, d);
            ui::outlined(c, r, d / 2., t().knob_on, tint);
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.on(power_box()) {
            return self.state.borrow_mut().edit(|s| s.eq = !s.eq);
        }
        let cells = ui::segments(preset_box(), NAMES.len());
        for (i, (key, cell)) in NAMES.iter().zip(cells).enumerate() {
            if f.on(cell) {
                return self.state.borrow_mut().edit(|s| {
                    s.eq_preset = (*key).into();
                    s.eq = true;
                    s.bands = CURVES
                        .get(i)
                        .map(|v| v.map(f32::from))
                        .unwrap_or(s.custom_bands);
                });
            }
        }
        if f.over(46., 125., 628., 184.) {
            let i = ((f.x - 66.) / 66.).round().clamp(0., 9.) as usize;
            self.adjust(i, f.y)?;
            self.selected = Some(i);
        }
        Ok(())
    }
    fn dragging(&self) -> bool {
        self.selected.is_some()
    }
    fn drag(&mut self, f: Frame) {
        if let Some(i) = self.selected {
            let _ = self.adjust(i, f.y);
        }
    }
    fn end_drag(&mut self) {
        self.selected = None;
    }
}
