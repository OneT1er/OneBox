use crate::{
    drawing::{Align::*, Canvas, Font::*, rect},
    history::{Data, Segment, Series},
    prefs,
    timestamp::{clock, now},
    windows_ui::{self, Content, Frame},
};
use std::collections::HashSet;
use windows::{Win32::Foundation::HWND, core::Result};

const RANGES: [(&str, i64); 8] = [
    ("5 分钟", 300),
    ("15 分钟", 900),
    ("30 分钟", 1800),
    ("1 小时", 3600),
    ("2 小时", 7200),
    ("6 小时", 21600),
    ("12 小时", 43200),
    ("全天", 86400),
];
const COLORS: [u32; 8] = [
    0xaaa8ff, 0x70d9c4, 0xe8b25a, 0x86bdeb, 0xe59aa6, 0x6fcf97, 0xb989dc, 0xe5c798,
];
const TEXT: u32 = 0xf2f1fa;
const SOFT: u32 = 0xa9a6c4;
const GRID: u32 = 0x3a3650;
const LEFT: f32 = 66.;
const WIDTH: f32 = 726.;
const BOTTOM: f32 = 479.;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Sample {
    t: i64,
    value: f32,
}
struct Trace {
    key: String,
    name: String,
    temp: bool,
    points: Vec<Sample>,
}
struct Chart {
    data: Data,
    range: usize,
    end: i64,
    gap: i64,
    interval: f32,
    warn: f32,
    lines: Vec<Trace>,
    hidden: HashSet<String>,
    apps: Vec<Segment>,
}
// Preserve the first, last, minimum and maximum of each column in their
// original order. Split buckets at gaps as well as pixel boundaries.
fn reduce(s: &Series, from: i64, to: i64, gap: i64) -> Vec<Sample> {
    let mut out = Vec::new();
    let mut group = None;
    let mut first = 0;
    let mut min = 0;
    let mut max = 0;
    let mut last = 0;
    let point = |i: usize| Sample {
        t: s.times[i],
        value: s.points[i],
    };
    let mut flush = |first, min: usize, max: usize, last| {
        let mut prev = None;
        for i in [first, min.min(max), min.max(max), last] {
            if prev != Some(i) {
                out.push(point(i));
                prev = Some(i);
            }
        }
    };
    for (i, &t) in s.times.iter().enumerate() {
        if t < from || t > to {
            continue;
        }
        let x = (t - from) * WIDTH as i64 / (to - from);
        if group != Some(x) || t - s.times[last] > gap {
            if group.is_some() {
                flush(first, min, max, last)
            }
            first = i;
            min = i;
            max = i;
            group = Some(x);
        }
        if s.points[i] < s.points[min] {
            min = i
        }
        if s.points[i] > s.points[max] {
            max = i
        }
        last = i;
    }
    if group.is_some() {
        flush(first, min, max, last)
    }
    out
}
impl Chart {
    fn new(data: Data) -> Self {
        let interval = prefs::number::<u32>("Temp.IntervalMs")
            .unwrap_or(1000)
            .clamp(500, 60000) as f32
            / 1000.;
        Self {
            data,
            range: 1,
            end: now(),
            gap: (interval * 3.).max(5.).ceil() as i64,
            interval,
            warn: prefs::number("Temp.WarnC").unwrap_or(80.),
            lines: Vec::new(),
            hidden: HashSet::new(),
            apps: Vec::new(),
        }
    }
    fn chip(i: usize) -> (f32, f32) {
        (14. + (i % 5) as f32 * 167., 86. + (i / 5) as f32 * 32.)
    }
    fn start(&self) -> i64 {
        self.end - RANGES[self.range].1
    }
}
impl Content for Chart {
    fn refresh(&mut self) {
        let Ok(data) = self.data.try_lock() else {
            return;
        };
        self.end = now();
        let last = data
            .series
            .values()
            .filter_map(|s| s.times.back())
            .max()
            .copied();
        if let Some(t) = last.filter(|t| *t < self.start()) {
            self.end = t;
        }
        let start = self.start();
        self.apps = data
            .apps
            .iter()
            .filter(|a| a.end >= start && a.start <= self.end)
            .cloned()
            .collect();
        self.lines = data
            .series
            .iter()
            .map(|(key, s)| Trace {
                key: key.clone(),
                name: if s.name.is_empty() {
                    key.clone()
                } else {
                    s.name.clone()
                },
                temp: s.is_temp,
                points: reduce(s, start, self.end, self.gap),
            })
            .collect();
    }
    fn click(&mut self, frame: Frame) -> Result<()> {
        for i in 0..RANGES.len() {
            if frame.over(16. + 72. * i as f32, 42., 72., 30.) {
                self.range = i;
                self.refresh();
                break;
            }
        }
        for (i, s) in self.lines.iter().enumerate() {
            let (x, y) = Self::chip(i);
            if frame.over(x, y, 161., 26.) && !self.hidden.remove(&s.key) {
                self.hidden.insert(s.key.clone());
            }
        }
        Ok(())
    }
    fn draw(&mut self, c: &Canvas, f: Frame) {
        f.header(c, "Performance", "性能趋势");
        c.fill(rect(14., 40., 580., 34.), 8., 0x211e2c);
        for (i, (name, _)) in RANGES.iter().enumerate() {
            let x = 16. + 72. * i as f32;
            let r = rect(x, 42., 72., 30.);
            if self.range == i {
                c.fill(r, 6., GRID)
            } else if f.over(x, 42., 72., 30.) {
                c.fill(r, 6., 0x322e44)
            }
            c.text(
                name,
                r,
                Label,
                Center,
                if self.range == i { TEXT } else { SOFT },
            );
        }
        c.text(
            &format!("每 {} 秒采样 · 悬停查看数值", self.interval),
            rect(600., 40., 246., 34.),
            Small,
            Right,
            SOFT,
        );
        let top = (96. + self.lines.len().div_ceil(5) as f32 * 32.).min(355.);
        let from = self.start();
        let span = self.end - from;
        let x = |t: i64| LEFT + ((t - from) as f32 / span as f32).clamp(0., 1.) * WIDTH;
        let hover = f.over(LEFT, top, WIDTH, BOTTOM - top + 34.);
        let at = if hover {
            from + ((f.x - LEFT) / WIDTH * span as f32).round() as i64
        } else {
            self.end
        };
        let peak = self
            .lines
            .iter()
            .filter(|s| !s.temp)
            .flat_map(|s| s.points.iter())
            .map(|p| p.value)
            .fold(1000., f32::max);
        let max_rpm = (peak / 1000.).ceil() * 1000.;
        let y = |v: f32, temp: bool| {
            BOTTOM - (v / if temp { 100. } else { max_rpm }).clamp(0., 1.) * (BOTTOM - top)
        };
        c.fill(rect(14., top - 6., 832., 552. - top), 10., 0x211e2c);
        let fan = self.lines.iter().any(|s| !s.temp);
        for i in 0..=5 {
            let n = i as f32 * 20.;
            let yy = y(n, true);
            c.line((LEFT, yy), (LEFT + WIDTH, yy), 0.7, GRID);
            c.text(
                &format!("{n}°"),
                rect(19., yy - 9., 39., 18.),
                Small,
                Right,
                SOFT,
            );
            if fan {
                c.text(
                    &format!("{:.0}", n * max_rpm / 100.),
                    rect(798., yy - 9., 47., 18.),
                    Small,
                    Left,
                    SOFT,
                );
            }
        }
        if self.lines.iter().any(|s| s.temp) {
            let warn = y(self.warn, true);
            for i in 0..72 {
                let xx = LEFT + 10. * i as f32;
                c.line((xx, warn), (xx + 5., warn), 1., 0x795950)
            }
        }
        for i in 0..=6 {
            let t = from + i * span / 6;
            let xx = x(t);
            c.text(
                &clock(t),
                rect(xx - 36., BOTTOM + 24., 72., 20.),
                Small,
                Center,
                SOFT,
            );
        }
        for (i, series) in self.lines.iter().enumerate() {
            let hidden = self.hidden.contains(&series.key);
            let color = if hidden {
                0x6f6b8c
            } else {
                COLORS[i % COLORS.len()]
            };
            let (xx, yy) = Self::chip(i);
            if yy < top {
                c.fill(rect(xx, yy, 161., 26.), 6., GRID);
                c.fill(
                    rect(xx + 1., yy + 1., 159., 24.),
                    5.,
                    if f.over(xx, yy, 161., 26.) {
                        0x322e44
                    } else {
                        0x17151f
                    },
                );
                c.fill(rect(xx + 9., yy + 9., 8., 8.), 4., color);
                c.text(
                    &series.name,
                    rect(xx + 23., yy, 83., 26.),
                    Label,
                    Left,
                    if hidden { SOFT } else { TEXT },
                );
                let v = series
                    .points
                    .iter()
                    .min_by_key(|s| s.t.abs_diff(at))
                    .filter(|p| p.t.abs_diff(at) <= self.gap as u64);
                let value = v.map_or_else(
                    || "--".to_owned(),
                    |p| format!("{:.0}{}", p.value, if series.temp { "°" } else { " rpm" }),
                );
                c.text(&value, rect(xx + 104., yy, 51., 26.), Small, Right, SOFT);
            }
            if hidden {
                continue;
            }
            let mut prev: Option<Sample> = None;
            for &p in &series.points {
                let pos = (x(p.t), y(p.value, series.temp));
                if let Some(last) = prev
                    && (0..=self.gap).contains(&(p.t - last.t))
                {
                    c.line((x(last.t), y(last.value, series.temp)), pos, 1.5, color);
                } else {
                    c.fill(rect(pos.0 - 1.8, pos.1 - 1.8, 3.6, 3.6), 1.8, color)
                }
                prev = Some(p);
            }
        }
        if self.lines.iter().all(|s| s.points.is_empty()) {
            c.text(
                "暂无数据",
                rect(LEFT, top, WIDTH, BOTTOM - top),
                Brand,
                Center,
                SOFT,
            );
        }
        for seg in &self.apps {
            let tint = seg
                .exe
                .bytes()
                .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
            if !seg.exe.is_empty() {
                c.fill(
                    rect(
                        x(seg.start),
                        BOTTOM + 7.,
                        (x(seg.end) - x(seg.start)).max(0.8),
                        9.,
                    ),
                    1.,
                    COLORS[tint % COLORS.len()],
                );
            }
        }
        if hover {
            c.line((f.x, top), (f.x, BOTTOM + 16.), 1., SOFT);
            let exe = self
                .apps
                .iter()
                .find(|s| s.start <= at && at < s.end)
                .map_or("", |s| s.exe.as_str());
            let xx = (f.x - 90.).clamp(LEFT, LEFT + WIDTH - 180.);
            c.fill(rect(xx, top + 6., 180., 25.), 6., GRID);
            c.text(
                &format!("{}  {exe}", clock(at)),
                rect(xx + 6., top + 6., 168., 25.),
                Small,
                Center,
                TEXT,
            );
        }
    }
}
pub fn show(owner: HWND, data: Data) -> Result<()> {
    windows_ui::open(owner, "性能趋势", 860., 560., Chart::new(data))?;
    Ok(())
}
pub fn preview(path: &std::path::Path, data: Data) -> Result<()> {
    windows_ui::preview(path, 860, 560, Chart::new(data))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_sampling_preserves_extremes_and_breaks() {
        let series = Series {
            times: [1, 2, 3, 4, 5, 12, 13, 14].into(),
            points: [5., 7., 100., 2., 9., 4., 5., 6.].into(),
            ..Default::default()
        };
        let points = reduce(&series, 0, 86400, 5);
        assert_eq!(
            points.iter().map(|v| v.t).collect::<Vec<_>>(),
            [1, 3, 4, 5, 12, 14]
        );
        assert_eq!(reduce(&series, 5, 13, 5).len(), 3);
    }
}
