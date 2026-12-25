//! 硬件监控: pinned readings with a trace, and the rest behind "另 N 项".
use super::*;
use crate::{history, ui};
use std::collections::VecDeque;

struct Tile {
    key: String,
    name: String,
    unit: &'static str,
    points: VecDeque<(Instant, Option<f32>)>,
}
impl Tile {
    fn new(key: &str) -> Self {
        let mut fields = key.split('|');
        let unit = match fields.next() {
            Some("Fan") => " rpm",
            Some("Control") => "%",
            _ => "°",
        };
        let sensor = fields.nth(1).unwrap_or(key);
        let name = fields.next().filter(|v| !v.is_empty()).unwrap_or(sensor);
        Self {
            key: key.into(),
            name: name.into(),
            unit,
            points: VecDeque::new(),
        }
    }
    fn push(&mut self, now: Instant, value: Option<f32>) {
        self.points
            .push_back((now, value.filter(|v| v.is_finite())));
        while self
            .points
            .front()
            .is_some_and(|p| now.duration_since(p.0).as_secs() > 90)
        {
            self.points.pop_front();
        }
    }
    fn value(&self) -> Option<f32> {
        self.points.back()?.1
    }
    fn text(&self) -> String {
        self.value()
            .map_or_else(|| "--".into(), |n| format!("{n:.0}{}", self.unit))
    }
    fn spark(&self, c: &Canvas, r: Rect, tint: u32, gap: f32) {
        let Some(&(last, Some(value))) = self.points.back() else {
            return;
        };
        let (first, _) = self.points[0];
        let span = last.duration_since(first).as_secs_f32().max(1.);
        let (min, max) = self
            .points
            .iter()
            .filter_map(|p| p.1)
            .fold((value, value), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let range = (max - min).max(if self.unit == " rpm" { 250. } else { 10. });
        let mut prev = None;
        for &(time, sample) in &self.points {
            let Some(v) = sample else {
                prev = None;
                continue;
            };
            let x = r.right - last.duration_since(time).as_secs_f32() / span * (r.right - r.left);
            let y = (r.top + r.bottom) * 0.5 - (v - (min + max) * 0.5) / range * (r.bottom - r.top);
            if let Some((then, point)) = prev
                && time.duration_since(then).as_secs_f32() <= gap
            {
                c.line(point, (x, y), 1.5, tint);
            }
            prev = Some((time, (x, y)));
        }
        if let Some((_, (x, y))) = prev {
            c.fill(rect(x - 1.8, y - 1.8, 3.6, 3.6), 1.8, tint);
        }
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    pinned: Vec<Tile>,
    rest: Vec<Tile>,
    warn: f32,
    critical: f32,
    gap: f32,
    pub more: bool,
}
impl Monitor {
    pub fn load() -> Self {
        let mut m = Self::new(
            &prefs::get("Monitor.Metrics").unwrap_or_default(),
            prefs::get("Metrics.Pinned").as_deref(),
        );
        m.warn = prefs::number("Temp.WarnC").unwrap_or(80u32) as f32;
        m.critical = prefs::number("Temp.CriticalC").unwrap_or(95u32) as f32;
        m.gap = (prefs::number("Temp.IntervalMs").unwrap_or(1000u32) as f32 * 0.003).max(5.);
        m
    }
    fn new(config: &str, pins: Option<&str>) -> Self {
        let mut m = Self::default();
        for (i, key) in config
            .split(';')
            .filter(|s| s.split('|').count() >= 3)
            .enumerate()
        {
            if pins.map_or(i < 3, |p| p.split(',').any(|s| s == key)) {
                m.pinned.push(Tile::new(key));
            } else {
                m.rest.push(Tile::new(key));
            }
        }
        if m.pinned.is_empty() && m.rest.is_empty() {
            m.pinned = vec![Tile::new("CPU"), Tile::new("GPU")];
        }
        m
    }
    pub fn update(&mut self, snapshot: Option<&Snapshot>) {
        let now = Instant::now();
        for tile in self.pinned.iter_mut().chain(&mut self.rest) {
            let value = snapshot.and_then(|s| match tile.key.as_str() {
                "CPU" => s.cpu_temperature,
                "GPU" => s.gpu_temperature,
                key => history::resolve(key, s)?.value,
            });
            tile.push(now, value);
        }
    }
    pub fn height(&self) -> f32 {
        let main = self.pinned.len().div_ceil(3) as f32 * 74.;
        let extra = if self.rest.is_empty() {
            0.
        } else if self.more {
            36. + self.rest.len().div_ceil(3) as f32 * 50.
        } else {
            36.
        };
        main + extra + if self.pinned.is_empty() { 40. } else { 0. }
    }
    fn alarm(&self, tile: &Tile) -> Option<u32> {
        if tile.unit != "°" {
            return None;
        }
        let value = tile.value()?;
        if value >= self.critical {
            Some(t().danger)
        } else if value >= self.warn {
            Some(t().warn)
        } else {
            None
        }
    }
    fn hottest(&self) -> Option<&Tile> {
        self.rest
            .iter()
            .filter(|tile| self.alarm(tile).is_some())
            .max_by(|a, b| a.value().partial_cmp(&b.value()).unwrap())
    }
    fn draw(&self, c: &Canvas, area: Rect, hover: Option<Action>, hits: &mut Vec<Hit>) {
        if hover == Some(Action::Monitor) {
            ui::outlined(c, area, t().card_radius, t().card, t().disabled);
        } else {
            ui::card(c, area);
        }
        hits.push(Hit(area, Action::Monitor));
        let mut y = area.top;
        if self.pinned.is_empty() {
            card_title(c, area, "Temp", false);
            y += FOLDED;
        }
        for row in self.pinned.chunks(3) {
            let w = (ui::width(area) - 2.) / row.len() as f32;
            for (i, tile) in row.iter().enumerate() {
                let cell = rect(area.left + 1. + w * i as f32, y, w, 74.);
                if i > 0 {
                    c.line((cell.left, y + 13.), (cell.left, y + 61.), 1., t().border);
                }
                let roomy = row.len() < 3 && tile.name.chars().count() <= 4 && tile.unit == "°";
                self.reading(c, tile, cell, t().series[i], roomy);
            }
            y += 74.;
        }
        if self.rest.is_empty() {
            return;
        }
        if self.more {
            for row in self.rest.chunks(3) {
                for (i, tile) in row.iter().enumerate() {
                    let cell = rect(area.left + 8. + i as f32 * 83., y, 80., 46.);
                    self.small(c, tile, cell);
                }
                y += 50.;
            }
        }
        let more = rect(area.left + 8., y, ui::width(area) - 16., 29.);
        hits.push(Hit(more, Action::MoreMetrics));
        self.footer(c, more, hover == Some(Action::MoreMetrics));
    }
    /// One pinned reading. A roomy cell puts the name and the value on one line.
    fn reading(&self, c: &Canvas, tile: &Tile, cell: Rect, series: u32, roomy: bool) {
        let (x, y, w) = (cell.left, cell.top, ui::width(cell));
        let alarm = self.alarm(tile);
        let tint = alarm.unwrap_or(series);
        let value = alarm.unwrap_or(t().text);
        if roomy {
            c.text(
                &tile.name,
                rect(x + 10., y + 6., w - 73., 22.),
                Heading,
                Left,
                tint,
            );
            c.text(
                &tile.text(),
                rect(x + w - 62., y + 4., 50., 26.),
                Number,
                Right,
                value,
            );
            tile.spark(c, rect(x + 11., y + 36., w - 23., 25.), tint, self.gap);
        } else {
            c.text(
                &tile.name,
                rect(x + 5., y + 3., w - 10., 20.),
                Heading,
                Center,
                tint,
            );
            c.text(
                &tile.text(),
                rect(x + 3., y + 20., w - 6., 24.),
                if tile.unit == " rpm" { Brand } else { Number },
                Center,
                value,
            );
            tile.spark(c, rect(x + 11., y + 48., w - 22., 16.), tint, self.gap);
        }
    }
    fn small(&self, c: &Canvas, tile: &Tile, cell: Rect) {
        let (x, y) = (cell.left, cell.top);
        c.fill(cell, t().control_radius, t().raised);
        c.text(
            &tile.name,
            rect(x + 3., y + 2., 74., 20.),
            Small,
            Center,
            t().soft,
        );
        c.text(
            &tile.text(),
            rect(x + 2., y + 20., 76., 23.),
            Heading,
            Center,
            self.alarm(tile).unwrap_or(t().text),
        );
    }
    fn footer(&self, c: &Canvas, r: Rect, hover: bool) {
        let warning = self.hottest().filter(|_| !self.more);
        c.fill(
            r,
            t().control_radius,
            if warning.is_some() {
                t().warn_surface
            } else if hover {
                t().hover
            } else {
                t().raised
            },
        );
        if let Some(tile) = warning {
            c.text(
                &format!("{} {} 偏高", tile.name, tile.text()),
                rect(r.left + 8., r.top, 159., 29.),
                Small,
                Left,
                self.alarm(tile).unwrap_or(t().warn),
            );
        }
        let label = if self.more {
            "收起".into()
        } else {
            format!("另 {} 项", self.rest.len())
        };
        c.text(
            &label,
            rect(r.right - 79., r.top, 53., 29.),
            Small,
            Right,
            t().soft,
        );
        c.symbol(
            if self.more {
                "ChevronUp"
            } else {
                "ChevronDown"
            },
            rect(r.right - 21., r.top + 9., 11., 11.),
            t().soft,
        );
    }
}

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.temp.then(|| {
            if view.metrics_closed {
                FOLDED
            } else {
                view.monitor.height()
            }
        })
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        if view.metrics_closed {
            ui::card(c, area);
            hits.push(fold_header(view, c, area, "Temp", Action::Monitor, true));
        } else {
            view.monitor.draw(c, area, view.hover, hits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Metric;
    const A: &str = "Temperature|DDR|DIMM #1|内存条|dram";
    const B: &str = "Fan|Board|Fan #2|机箱|fan";
    const C: &str = "Temperature|GPU|GPU Core|显卡|gpu";
    const D: &str = "Temperature|CPU|Package|CPU|cpu";
    fn sample(key: &str, value: f32) -> Metric {
        Metric {
            key: key.into(),
            icon: None,
            name: "default".into(),
            value: Some(value),
            unit: "°C".into(),
        }
    }
    #[test]
    fn default_pin_order_and_explicit_empty_selection_are_distinct() {
        let config = [A, B, C, D].join(";");
        let m = Monitor::new(&config, None);
        assert_eq!(m.pinned.len(), 3);
        assert_eq!(m.rest[0].key, D);
        assert_eq!(m.pinned[0].name, "内存条");
        let mut m = Monitor::new(&config, Some(""));
        assert!(m.pinned.is_empty());
        assert_eq!(m.height(), 76.);
        m.more = true;
        assert_eq!(m.height(), 176.);
        let m = Monitor::new(&config, Some(&[D, A].join(",")));
        assert_eq!(m.pinned[0].key, A);
        assert_eq!(m.pinned[1].key, D);
    }
    #[test]
    fn alarms_ignore_rpm_and_break_at_missing_samples() {
        let mut m = Monitor::new(&[A, B, C].join(";"), Some(A));
        m.warn = 75.;
        m.critical = 85.;
        let mut s = Snapshot {
            ready: true,
            metrics: vec![sample(C, 87.), sample(B, 1984.)],
            ..Default::default()
        };
        m.update(Some(&s));
        assert_eq!(m.hottest().unwrap().name, "显卡");
        assert_eq!(m.alarm(m.hottest().unwrap()), Some(t().danger));
        assert_eq!(m.rest[0].text(), "1984 rpm");
        s.metrics[0].value = Some(80.);
        m.update(Some(&s));
        assert_eq!(m.alarm(m.hottest().unwrap()), Some(t().warn));
        m.update(None);
        assert_eq!(m.rest[1].text(), "--");
        assert!(m.hottest().is_none());
    }
    #[test]
    fn model_drift_requires_unique_name_and_type() {
        let mut s = Snapshot {
            ready: true,
            metrics: vec![sample("Temperature|DDR2|DIMM #1|DIMM|def", 42.)],
            ..Default::default()
        };
        assert_eq!(history::resolve(A, &s).unwrap().value, Some(42.));
        s.metrics
            .push(sample("Temperature|DDR3|DIMM #1|DIMM|def", 50.));
        assert!(history::resolve(A, &s).is_none());
        s.metrics.push(sample(A, 39.));
        assert_eq!(history::resolve(A, &s).unwrap().value, Some(39.));
    }
}

#[cfg(test)]
mod screenshots;
