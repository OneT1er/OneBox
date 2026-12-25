//! 电源计划: one segmented control per row of plans.
use super::*;
use crate::ui;

const TOP: f32 = 38.;
const ROW: f32 = 36.;
const TRACK: f32 = 32.;

/// Four plans read better as two rows of two than as three plus one.
fn columns(count: usize) -> usize {
    if count == 4 { 2 } else { count.clamp(1, 3) }
}

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.power.then(|| {
            if view.power_closed {
                FOLDED
            } else if view.plans.is_empty() {
                65.
            } else {
                let rows = view.plans.len().div_ceil(columns(view.plans.len()));
                TOP + rows as f32 * ROW + 8.
            }
        })
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        ui::card(c, area);
        hits.push(fold_header(
            view,
            c,
            area,
            "Power",
            Action::Power,
            view.power_closed,
        ));
        if view.power_closed {
            return;
        }
        let (x, w) = (area.left + 10., ui::width(area) - 20.);
        if view.plans.is_empty() {
            c.text(
                "未找到电源计划",
                rect(x, area.top + 36., w, 20.),
                Small,
                Left,
                t().soft,
            );
            return;
        }
        let columns = columns(view.plans.len());
        let step = (w - 4.) / columns as f32;
        for (row, plans) in view.plans.chunks(columns).enumerate() {
            let first = row * columns;
            let track = rect(
                x,
                area.top + TOP + row as f32 * ROW,
                step * plans.len() as f32 + 4.,
                TRACK,
            );
            let names: Vec<_> = plans.iter().map(|p| p.name.as_str()).collect();
            let hover = match view.hover {
                Some(Action::Plan(i)) => i.checked_sub(first),
                _ => None,
            };
            ui::segmented(c, track, &names, plans.iter().position(|p| p.active), hover);
            for (i, cell) in ui::segments(track, plans.len()).into_iter().enumerate() {
                hits.push(Hit(cell, Action::Plan(first + i)));
            }
        }
    }
}
