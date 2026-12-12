//! Floating-window behavior in DIPs, independent of the graphics backend.
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 280.0;
pub const HEADER: f32 = 40.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fold {
    Expanded,
    Automatic,
    Manual,
}

#[derive(Debug)]
pub struct Panel {
    pub fold: Fold,
    pub locked: bool,
    pub topmost: bool,
    pub auto: bool,
    pub expand_manual: bool,
    pub delay: Duration,
    deadline: Option<Instant>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            fold: Fold::Expanded,
            locked: false,
            topmost: false,
            auto: true,
            expand_manual: false,
            delay: Duration::from_secs(8),
            deadline: None,
        }
    }
}

impl Panel {
    pub fn expanded(&self) -> bool {
        self.fold == Fold::Expanded
    }

    pub fn toggle(&mut self) {
        self.deadline = None;
        self.fold = if self.expanded() {
            Fold::Manual
        } else {
            Fold::Expanded
        };
    }

    pub fn enter(&mut self) {
        self.deadline = None;
        if self.auto && (self.fold != Fold::Manual || self.expand_manual) {
            self.fold = Fold::Expanded;
        }
    }

    pub fn leave(&mut self, now: Instant) {
        self.deadline = (self.auto && self.expanded()).then(|| now + self.delay);
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if self.auto && self.expanded() && self.deadline.is_some_and(|d| now >= d) {
            self.fold = Fold::Automatic;
            self.deadline = None;
            return true;
        }
        false
    }
}

pub fn scale(dpi: u32, width: i32, height: i32, setting: Option<f32>) -> f32 {
    let diagonal = (width as f32).hypot(height as f32);
    let auto = (diagonal / 2202.907).powf(0.4).clamp(0.7, 1.);
    let factor = setting.filter(|s| (0.8..=2.).contains(s)).unwrap_or(auto);
    factor * dpi as f32 / 96.
}

pub fn anchored_top(bottom: i32, height: i32, work_top: i32, work_bottom: i32) -> i32 {
    (bottom - height).clamp(work_top, (work_bottom - height).max(work_top))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_fold_survives_hover_and_stale_deadline() {
        let now = Instant::now();
        let mut p = Panel::default();
        p.leave(now);
        p.toggle();
        p.enter();
        assert_eq!(p.fold, Fold::Manual);
        p.toggle();
        assert!(!p.tick(now + Duration::from_secs(10)));
        p.toggle();
        p.expand_manual = true;
        p.enter();
        assert!(p.expanded());
    }
    #[test]
    fn reentry_cancels_then_leave_rearms() {
        let mut p = Panel::default();
        let start = Instant::now();
        p.leave(start);
        assert!(!p.tick(start + p.delay - Duration::from_millis(1)));
        p.enter();
        assert!(!p.tick(start + p.delay));
        p.leave(start + p.delay);
        assert!(p.tick(start + p.delay * 2));
        assert_eq!(p.fold, Fold::Automatic);
        p.enter();
        assert!(p.expanded());
    }
    #[test]
    fn bottom_anchor_supports_negative_coordinates() {
        assert_eq!(anchored_top(-200, 40, -1080, 0), -240);
        assert_eq!(anchored_top(-200, 1200, -1080, 0), -1080);
        assert_eq!(anchored_top(1050, 300, 0, 1020), 720);
        assert_eq!(anchored_top(90, 300, 0, 1020), 0);
    }
    #[test]
    fn dpi_and_user_scale_are_applied_once() {
        assert_eq!(scale(144, 3840, 2160, None), 1.5);
        assert_eq!(scale(192, 3840, 2160, Some(1.25)), 2.5);
        assert_eq!(scale(96, 3840, 2160, Some(f32::NAN)), 1.);
        assert!(scale(96, 1366, 768, None) < 1.);
    }
}
