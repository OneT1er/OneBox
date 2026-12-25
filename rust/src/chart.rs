use crate::theme::t;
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
    t().accent_text,
    t().series[1],
    t().warn,
    t().info,
    t().danger,
    t().success,
    t().series[5],
    t().series[2],
];
const LEFT: f32 = 66.;
const WIDTH: f32 = 726.;
const BOTTOM: f32 = 479.;
const RESET_X: f32 = 758.;

// Keep the viewport between samples so short time spans can move by a single pixel.
#[derive(Clone, Copy)]
struct Zoom {
    start: f64,
    seconds: f64,
}

fn offset(x: f32, span: i64) -> f64 {
    f64::from(x - LEFT) / f64::from(WIDTH) * span as f64
}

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
    // Freeze the preset's right edge while inspecting a smaller time window.
    end: i64,
    zoom: Option<Zoom>,
    grabbed_time: Option<f64>,
    sampled: (i64, i64),
    gap: i64,
    interval: f32,
    warn: f32,
    lines: Vec<Trace>,
    hidden: HashSet<String>,
    apps: Vec<Segment>,
}
// Preserve the first, last, minimum and maximum of each column in their
// original order. Split buckets at gaps as well as pixel boundaries.
fn reduce(s: &Series, from: i64, to: i64, gap: i64, span: i64) -> Vec<Sample> {
    let mut out = Vec::new();
    let mut group = None;
    let mut first = (0, 0);
    let mut min = first;
    let mut max = first;
    let mut last = first;
    let mut flush = |first, min: (usize, i64), max: (usize, i64), last| {
        let mut prev = None;
        for (i, t) in [first, min.min(max), min.max(max), last] {
            if prev != Some(i) {
                out.push(Sample {
                    t,
                    value: s.points[i],
                });
                prev = Some(i);
            }
        }
    };
    for (i, t) in s.times.iter().enumerate() {
        if t < from || t > to {
            continue;
        }
        let x = (t - from) * WIDTH as i64 / span;
        if group != Some(x) || t - last.1 > gap {
            if group.is_some() {
                flush(first, min, max, last)
            }
            first = (i, t);
            min = first;
            max = first;
            group = Some(x);
        }
        if s.points[i] < s.points[min.0] {
            min = (i, t)
        }
        if s.points[i] > s.points[max.0] {
            max = (i, t)
        }
        last = (i, t);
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
            zoom: None,
            grabbed_time: None,
            sampled: (0, 0),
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
    fn top(&self) -> f32 {
        (96. + self.lines.len().div_ceil(5) as f32 * 32.).min(355.)
    }
    fn over_plot(&self, frame: Frame) -> bool {
        (LEFT..=LEFT + WIDTH).contains(&frame.x) && (self.top()..BOTTOM + 34.).contains(&frame.y)
    }
    fn origin(&self) -> f64 {
        self.zoom
            .map_or((self.end - RANGES[self.range].1) as f64, |z| z.start)
    }
    fn span(&self) -> i64 {
        self.zoom
            .map_or(RANGES[self.range].1, |z| z.seconds.round() as i64)
    }
    fn bounds(&self) -> (i64, i64) {
        let from = self.origin().round() as i64;
        (from, from + self.span())
    }
    fn time_at(&self, x: f32) -> f64 {
        self.origin() + offset(x, self.span())
    }
    fn set_view(&mut self, range: usize, zoom: Option<Zoom>) {
        self.range = range;
        self.zoom = zoom;
        self.lines.clear();
        self.apps.clear();
        self.refresh();
    }
}
impl Content for Chart {
    fn refresh(&mut self) {
        let (from, to) = self.bounds();
        if self.zoom.is_some()
            && !self.lines.is_empty()
            && from >= self.sampled.0
            && to <= self.sampled.1
        {
            return;
        }
        let Ok(data) = self.data.try_read() else {
            return;
        };
        if self.zoom.is_none() {
            self.end = now();
            let last = data.series.values().filter_map(|s| s.times.back()).max();
            if let Some(t) = last.filter(|t| *t < self.end - RANGES[self.range].1) {
                self.end = t;
            }
        }
        let (mut start, mut end) = self.bounds();
        let span = end - start;
        // During a pan, keep half a screen on either side at the same pixel
        // resolution. Small mouse moves need no new scan of the raw history.
        if self.dragging() {
            start = (start - span / 2).max(self.end - RANGES[self.range].1);
            end = (end + span / 2).min(self.end);
        }
        self.sampled = (start, end);
        self.apps = data
            .apps
            .iter()
            .filter(|a| a.end >= start && a.start <= end)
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
                points: reduce(s, start, end, self.gap, span),
            })
            .collect();
    }
    fn dragging(&self) -> bool {
        self.grabbed_time.is_some()
    }
    fn drag(&mut self, frame: Frame) {
        let (Some(at), Some(mut zoom)) = (self.grabbed_time, self.zoom) else {
            return;
        };
        let span = self.span();
        let first = self.end - RANGES[self.range].1;
        zoom.start = (at - offset(frame.x, span)).clamp(first as f64, (self.end - span) as f64);
        self.zoom = Some(zoom);
        self.refresh();
    }
    fn end_drag(&mut self) {
        self.grabbed_time = None;
    }
    fn scroll(&mut self, frame: Frame, delta: f32, _: bool, _: bool) {
        if self.dragging() || !self.over_plot(frame) || delta == 0. || !delta.is_finite() {
            return;
        }
        let full = RANGES[self.range].1;
        let current = self.zoom.map_or(full as f64, |z| z.seconds);
        let min = (self.interval as f64 * 3.).ceil().max(15.);
        let seconds = (current * (-f64::from(delta)).exp2()).clamp(min, full as f64);
        let span = seconds.round() as i64;
        if span == self.span() {
            if let Some(z) = &mut self.zoom {
                z.seconds = seconds;
            }
            return;
        }
        if span == full {
            self.set_view(self.range, None);
            return;
        }
        let at = self.time_at(frame.x);
        let start =
            (at - offset(frame.x, span)).clamp((self.end - full) as f64, (self.end - span) as f64);
        self.set_view(self.range, Some(Zoom { start, seconds }));
    }
    fn click(&mut self, frame: Frame) -> Result<()> {
        if self.zoom.is_some() && self.over_plot(frame) {
            self.grabbed_time = Some(self.time_at(frame.x));
            return Ok(());
        }
        if self.zoom.is_some() && frame.over(RESET_X, 42., 88., 30.) {
            self.set_view(self.range, None);
            return Ok(());
        }
        for i in 0..RANGES.len() {
            if frame.over(16. + 72. * i as f32, 42., 72., 30.) {
                self.set_view(i, None);
                return Ok(());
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
        c.fill(rect(14., 40., 580., 34.), 8., t().card);
        for (i, (name, _)) in RANGES.iter().enumerate() {
            let x = 16. + 72. * i as f32;
            let r = rect(x, 42., 72., 30.);
            if self.range == i {
                c.fill(r, 6., t().selected)
            } else if f.over(x, 42., 72., 30.) {
                c.fill(r, 6., t().hover)
            }
            c.text(
                name,
                r,
                Label,
                Center,
                if self.range == i { t().text } else { t().soft },
            );
        }
        let (from, to) = self.bounds();
        if self.zoom.is_some() {
            c.text(
                "按住鼠标左键左右拖动",
                rect(590., 0., 220., 40.),
                Small,
                Right,
                t().soft,
            );
            c.text(
                &format!("{} – {}", clock(from), clock(to)),
                rect(598., 40., RESET_X - 602., 34.),
                Small,
                Center,
                t().text,
            );
            f.button(c, rect(RESET_X, 42., 88., 30.), "恢复实时", false);
        } else {
            c.text(
                &format!("每 {} 秒采样 · 悬停读数 · 滚轮缩放", self.interval),
                rect(600., 40., 246., 34.),
                Small,
                Right,
                t().soft,
            );
        }
        let top = self.top();
        let span = to - from;
        let origin = self.origin();
        let x = |t: i64| LEFT + (t as f64 - origin) as f32 / span as f32 * WIDTH;
        let visible = |p: &Sample| (from..=to).contains(&p.t);
        let hover = self.over_plot(f);
        let at = if hover {
            self.time_at(f.x).round() as i64
        } else {
            to
        };
        let peak = self
            .lines
            .iter()
            .filter(|s| !s.temp)
            .flat_map(|s| s.points.iter())
            .filter(|p| visible(p))
            .map(|p| p.value)
            .fold(1000., f32::max);
        let max_rpm = (peak / 1000.).ceil() * 1000.;
        let y = |v: f32, temp: bool| {
            BOTTOM - (v / if temp { 100. } else { max_rpm }).clamp(0., 1.) * (BOTTOM - top)
        };
        c.fill(rect(14., top - 6., 832., 552. - top), 10., t().card);
        let fan = self.lines.iter().any(|s| !s.temp);
        for i in 0..=5 {
            let n = i as f32 * 20.;
            let yy = y(n, true);
            c.line((LEFT, yy), (LEFT + WIDTH, yy), 0.7, t().selected);
            c.text(
                &format!("{n}°"),
                rect(19., yy - 9., 39., 18.),
                Small,
                Right,
                t().soft,
            );
            if fan {
                c.text(
                    &format!("{:.0}", n * max_rpm / 100.),
                    rect(798., yy - 9., 47., 18.),
                    Small,
                    Left,
                    t().soft,
                );
            }
        }
        if self.lines.iter().any(|s| s.temp) {
            let warn = y(self.warn, true);
            for i in 0..72 {
                let xx = LEFT + 10. * i as f32;
                c.line((xx, warn), (xx + 5., warn), 1., t().warn_surface)
            }
        }
        for i in 0..=6 {
            let xx = LEFT + i as f32 * WIDTH / 6.;
            let t = self.time_at(xx).round() as i64;
            c.text(
                &clock(t),
                rect(xx - 36., BOTTOM + 24., 72., 20.),
                Small,
                Center,
                t().soft,
            );
        }
        for (i, series) in self.lines.iter().enumerate() {
            let hidden = self.hidden.contains(&series.key);
            let color = if hidden {
                t().disabled
            } else {
                COLORS[i % COLORS.len()]
            };
            let (xx, yy) = Self::chip(i);
            if yy < top {
                c.fill(rect(xx, yy, 161., 26.), 6., t().selected);
                c.fill(
                    rect(xx + 1., yy + 1., 159., 24.),
                    5.,
                    if f.over(xx, yy, 161., 26.) {
                        t().hover
                    } else {
                        t().bg
                    },
                );
                c.fill(rect(xx + 9., yy + 9., 8., 8.), 4., color);
                c.text(
                    &series.name,
                    rect(xx + 23., yy, 83., 26.),
                    Label,
                    Left,
                    if hidden { t().soft } else { t().text },
                );
                let v = series
                    .points
                    .iter()
                    .filter(|p| visible(p))
                    .min_by_key(|s| s.t.abs_diff(at))
                    .filter(|p| p.t.abs_diff(at) <= self.gap as u64);
                let value = v.map_or_else(
                    || "--".to_owned(),
                    |p| format!("{:.0}{}", p.value, if series.temp { "°" } else { " rpm" }),
                );
                c.text(
                    &value,
                    rect(xx + 104., yy, 51., 26.),
                    Small,
                    Right,
                    t().soft,
                );
            }
            if hidden {
                continue;
            }
            c.clip(
                rect(LEFT - 2., top - 2., WIDTH + 4., BOTTOM - top + 4.),
                || {
                    let gap = self.gap;
                    let points = series
                        .points
                        .iter()
                        .filter(|p| (from - gap..=to + gap).contains(&p.t))
                        .scan(None, |prev, p| {
                            let connected = prev.is_some_and(|t| (0..=gap).contains(&(p.t - t)));
                            *prev = Some(p.t);
                            Some((x(p.t), y(p.value, series.temp), connected))
                        });
                    if c.polyline(points.clone(), 1.5, color).is_err() {
                        let mut prev = None;
                        for (x, y, connected) in points {
                            if connected && let Some(last) = prev {
                                c.line(last, (x, y), 1.5, color);
                            } else {
                                c.fill(rect(x - 1.8, y - 1.8, 3.6, 3.6), 1.8, color);
                            }
                            prev = Some((x, y));
                        }
                    }
                },
            );
        }
        if !self.lines.iter().any(|s| s.points.iter().any(visible)) {
            c.text(
                "暂无数据",
                rect(LEFT, top, WIDTH, BOTTOM - top),
                Brand,
                Center,
                t().soft,
            );
        }
        for seg in &self.apps {
            if seg.end < from || seg.start > to {
                continue;
            }
            let tint = seg
                .exe
                .bytes()
                .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
            if !seg.exe.is_empty() {
                let left = x(seg.start).clamp(LEFT, LEFT + WIDTH);
                let right = x(seg.end).clamp(LEFT, LEFT + WIDTH);
                c.fill(
                    rect(left, BOTTOM + 7., (right - left).max(0.8), 9.),
                    1.,
                    COLORS[tint % COLORS.len()],
                );
            }
        }
        if hover {
            c.line((f.x, top), (f.x, BOTTOM + 16.), 1., t().soft);
            let exe = self
                .apps
                .iter()
                .find(|s| s.start <= at && at < s.end)
                .map_or("", |s| s.exe.as_str());
            let xx = (f.x - 90.).clamp(LEFT, LEFT + WIDTH - 180.);
            c.fill(rect(xx, top + 6., 180., 25.), 6., t().selected);
            c.text(
                &format!("{}  {exe}", clock(at)),
                rect(xx + 6., top + 6., 168., 25.),
                Small,
                Center,
                t().text,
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

    fn pointer(fraction: f32) -> Frame {
        Frame {
            x: LEFT + WIDTH * fraction,
            y: 300.,
            ..Default::default()
        }
    }

    #[test]
    fn wheel_keeps_the_hovered_second_and_stays_within_the_preset() {
        for fraction in [0., 0.25, 0.5, 0.83, 1.] {
            let mut chart = Chart::new(Data::default());
            chart.interval = 1.;
            let cursor = pointer(fraction);
            let end = chart.end;
            let at = chart.time_at(cursor.x).round() as i64;
            for delta in [0.5, 0.5, 1., 1., 50.] {
                chart.scroll(cursor, delta, false, false);
                let (from, to) = chart.bounds();
                assert_eq!(chart.time_at(cursor.x).round() as i64, at);
                assert!(from >= end - 900 && to <= end);
            }
            let (from, to) = chart.bounds();
            assert_eq!(to - from, 15);
            chart.scroll(pointer(1. - fraction), -2., false, false);
            let (from, to) = chart.bounds();
            assert!(from >= end - 900 && to <= end);
            chart.scroll(cursor, -50., false, false);
            assert!(chart.zoom.is_none());
        }
    }

    #[test]
    fn pan_keeps_the_grabbed_point_and_stops_on_release() {
        let mut chart = Chart::new(Data::default());
        chart.interval = 1.;
        let middle = pointer(0.5);
        chart.click(middle).unwrap();
        assert!(!chart.dragging());
        chart.scroll(middle, 10., false, false);
        chart.click(pointer(-0.1)).unwrap();
        assert!(!chart.dragging());
        let start = chart.origin();
        let at = chart.time_at(middle.x);
        chart.click(middle).unwrap();
        assert!(chart.dragging());
        let next = Frame {
            x: middle.x + 1.,
            y: -10.,
            ..middle
        };
        chart.drag(next);
        assert!(chart.origin() < start && chart.origin() > start - 1.);
        assert!((chart.time_at(next.x) - at).abs() < 1e-6);
        chart.scroll(middle, -1., false, false);
        assert_eq!(chart.span(), 15);
        chart.drag(pointer(-100.));
        assert_eq!(chart.bounds(), (chart.end - 15, chart.end));
        chart.drag(pointer(100.));
        assert_eq!(chart.bounds(), (chart.end - 900, chart.end - 885));
        chart.end_drag();
        assert!(!chart.dragging());
        chart.drag(middle);
        assert_eq!(chart.bounds().0, chart.end - 900);
        chart.scroll(middle, -1., false, false);
        assert_eq!(chart.span(), 30);
    }

    fn sample_history() -> Data {
        let data = Data::default();
        let mut series = Series::default();
        for t in 0..=900 {
            series.times.push_back(t);
            series.points.push_back(t as f32);
        }
        {
            let mut state = data.write().unwrap();
            state.series.insert("fan".into(), series);
            for start in [10, 450, 870] {
                state.apps.push_back(Segment {
                    start,
                    end: start + 30,
                    exe: "app.exe".into(),
                });
            }
        }
        data
    }

    #[test]
    fn pan_loads_adjacent_readings_and_apps_without_rescanning_each_move() {
        let data = sample_history();
        let mut chart = Chart::new(data.clone());
        chart.refresh();
        chart.scroll(pointer(0.5), 1., false, false);
        chart.click(pointer(0.5)).unwrap();
        chart.drag(pointer(1.));
        assert_eq!(chart.bounds(), (0, 450));
        assert_eq!(chart.lines[0].points[10].value, 10.);
        assert_eq!(chart.apps[0].start, 10);
        let sampled = chart.sampled;
        chart.drag(pointer(0.8));
        assert_eq!(chart.bounds(), (90, 540));
        assert_eq!(chart.sampled, sampled);
        assert!((chart.time_at(pointer(0.8).x) - 450.).abs() < 0.001);
        chart.drag(pointer(0.));
        assert_eq!(chart.bounds(), (450, 900));
        assert_eq!(chart.lines[0].points.last().unwrap().t, 900);
        assert_eq!(chart.apps.last().unwrap().start, 870);
        chart.end_drag();
        chart.refresh();
        assert_eq!(chart.bounds(), (450, 900));
        chart.scroll(pointer(0.5), 1., false, false);
        assert_eq!(chart.time_at(pointer(0.5).x), 675.);
    }

    #[test]
    fn zoom_resamples_history_and_resumes_live_on_reset() {
        let data = sample_history();
        let mut chart = Chart::new(data.clone());
        chart.refresh();
        assert_eq!(chart.bounds(), (0, 900));
        chart.scroll(pointer(0.5), 1., false, false);
        assert_eq!(chart.bounds(), (225, 675));
        assert_eq!(chart.apps.len(), 1);
        assert_eq!(chart.apps[0].start, 450);
        assert_eq!(chart.lines[0].points.len(), 451);
        assert_eq!(
            chart.lines[0].points[225],
            Sample {
                t: 450,
                value: 450.
            }
        );
        {
            let mut state = data.write().unwrap();
            let s = state.series.get_mut("fan").unwrap();
            s.times.push_back(950);
            s.points.push_back(950.);
        }
        chart.refresh();
        assert_eq!(chart.bounds(), (225, 675));
        chart
            .click(Frame {
                x: RESET_X + 10.,
                y: 50.,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(chart.bounds(), (50, 950));
        assert!(chart.zoom.is_none());
    }

    #[test]
    fn scroll_ignores_controls_and_presets_clear_zoom() {
        let mut chart = Chart::new(Data::default());
        chart.interval = 60.;
        let preset = Frame {
            x: 30.,
            y: 50.,
            ..Default::default()
        };
        chart.scroll(preset, 1., false, false);
        chart.scroll(pointer(-0.1), 1., false, false);
        chart.scroll(pointer(0.5), -1., false, false);
        assert!(chart.zoom.is_none());
        chart.scroll(pointer(0.5), 20., false, false);
        let (from, to) = chart.bounds();
        assert_eq!(to - from, 180);
        chart.click(preset).unwrap();
        assert!(chart.zoom.is_none());
        assert_eq!(chart.range, 0);
        assert_eq!(chart.bounds(), (chart.end - 300, chart.end));
    }

    #[test]
    fn pixel_sampling_preserves_extremes_and_breaks() {
        let mut series = Series {
            points: [5., 7., 100., 2., 9., 4., 5., 6.].into(),
            ..Default::default()
        };
        for t in [1, 2, 3, 4, 5, 12, 13, 14] {
            series.times.push_back(t);
        }
        let points = reduce(&series, 0, 86400, 5, 86400);
        assert_eq!(
            points.iter().map(|v| v.t).collect::<Vec<_>>(),
            [1, 3, 4, 5, 12, 14]
        );
        assert_eq!(reduce(&series, 5, 13, 5, 8).len(), 3);
    }
}
