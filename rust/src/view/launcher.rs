//! 快捷启动: eight slots for programs, folders and sites.
use super::*;
use crate::{launcher::SLOTS, ui};

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.launcher.as_ref().map(|_| 44.)
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        let Some(launcher) = &view.launcher else {
            return;
        };
        ui::card(c, area);
        let step = (ui::width(area) - 12.) / SLOTS as f32;
        for i in 0..SLOTS {
            let slot = rect(
                area.left + 8. + i as f32 * step,
                area.top + 8.,
                step - 4.,
                28.,
            );
            let action = Action::Slot(i);
            let hover = view.hover == Some(action);
            let radius = t().control_radius;
            if let Some(path) = launcher.paths.get(i) {
                c.fill(slot, radius, if hover { t().hover } else { t().raised });
                let image = ui::centered(slot, 18., 18.);
                if !c.icon(path, image) {
                    let symbol = if path.contains("://") || crate::favicon::shortcut(path) {
                        "Url"
                    } else {
                        "Launcher"
                    };
                    c.symbol(symbol, image, t().primary);
                }
                hits.push(Hit(slot, action));
                continue;
            }
            // The first free slot adds an item. The others only show the room left.
            let add = i == launcher.paths.len();
            let fill = if hover { t().hover } else { t().card };
            let edge = if add { t().disabled } else { t().border };
            ui::outlined(c, slot, radius, fill, edge);
            if add {
                c.symbol("Add", ui::centered(slot, 14., 14.), t().soft);
                hits.push(Hit(slot, action));
            }
        }
    }
}
