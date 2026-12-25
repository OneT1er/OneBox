use super::{control::Shared, dsp::HZ};
use crate::theme::t;
use crate::{
    drawing::{Align::*, Canvas, Font::*, rect},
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
            "拖动圆点改变音色，增益范围 −12 到 +12 dB。只影响人声。",
            rect(18., 44., 520., 28.),
            Label,
            Left,
            t().soft,
        );
        f.button(
            c,
            rect(597., 44., 91., 27.),
            if s.eq { "已开启" } else { "已关闭" },
            s.eq,
        );
        for (i, name) in LABELS.iter().enumerate() {
            f.button(
                c,
                rect(18. + i as f32 * 84.5, 83., 79., 28.),
                name,
                s.eq_preset == NAMES[i],
            );
        }
        c.fill(rect(18., 122., 670., 194.), 9., t().card);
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
                if db == 0 { t().disabled } else { t().selected },
            );
        }
        let mut prev = None;
        for (i, hz) in HZ.into_iter().enumerate() {
            let (x, y) = (66. + i as f32 * 66., 218. - 6.5 * s.bands[i]);
            if let Some(last) = prev {
                c.line(last, (x, y), 2., t().accent_text);
            }
            prev = Some((x, y));
            c.fill(
                rect(x - 6., y - 6., 12., 12.),
                6.,
                if self.selected == Some(i) {
                    t().text
                } else {
                    t().accent_text
                },
            );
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
                t().text,
            );
        }
    }
    fn click(&mut self, f: Frame) -> Result<()> {
        if f.over(597., 44., 91., 27.) {
            return self.state.borrow_mut().edit(|s| s.eq = !s.eq);
        }
        for (i, key) in NAMES.iter().enumerate() {
            if f.over(18. + i as f32 * 84.5, 83., 79., 28.) {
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
