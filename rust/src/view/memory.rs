//! 内存清理: usage, cache and the one primary action of the panel.
use super::*;
use crate::ui::{self, Kind};

const GIB: f64 = 1073741824.;

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.mem.then_some(90.)
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        ui::card(c, area);
        let (x, y, w) = (area.left + 10., area.top, ui::width(area) - 20.);
        c.symbol("MemoryClean", rect(x, y + 12., 14., 14.), t().primary);
        c.text(
            "内存",
            rect(x + 20., y + 9., 85., 20.),
            Heading,
            Left,
            t().text,
        );
        if let Some(m) = view.memory {
            let used = m.total.saturating_sub(m.available);
            let cache = view.cache.unwrap_or_default().min(m.available);
            let total = m.total.max(1) as f32;
            c.text(
                &format!("{}%", m.percent),
                rect(area.right - 77., y + 9., 67., 20.),
                Label,
                Right,
                t().text,
            );
            ui::stacked(
                c,
                rect(x, y + 36., w, 6.),
                &[
                    (used as f32 / total, t().primary),
                    (cache as f32 / total, t().cache),
                ],
            );
            let mut detail = format!("{:.1} / {:.0} GB", used as f64 / GIB, m.total as f64 / GIB);
            if let Some(bytes) = view.cache {
                detail.push_str(&format!(" · 缓存 {:.1} GB", bytes as f64 / GIB));
            }
            c.text(&detail, rect(x, y + 50., 164., 30.), Small, Left, t().soft);
        }
        let clean = rect(area.right - 84., y + 50., 74., 30.);
        ui::button(
            c,
            clean,
            "立即清理",
            Kind::Primary,
            view.hover == Some(Action::Clean),
        );
        hits.push(Hit(clean, Action::Clean));
    }
}
