//! 快捷操作: a row of equal tiles, one for each enabled shortcut.
use super::*;
use crate::ui;

const SPACE: f32 = 6.;

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        (!view.tools.is_empty()).then_some(56.)
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        let step = (ui::width(area) + SPACE) / view.tools.len() as f32;
        for (i, &(action, label, glyph)) in view.tools.iter().enumerate() {
            let tile = rect(
                area.left + i as f32 * step,
                area.top,
                step - SPACE,
                ui::height(area),
            );
            let hover = view.hover == Some(action);
            if hover {
                filled_card(c, tile, t().hover);
            } else {
                ui::card(c, tile);
            }
            let tint = if hover { t().text } else { t().soft };
            let glyph_area = rect(tile.left, tile.top + 9., ui::width(tile), 18.);
            c.symbol(glyph, ui::centered(glyph_area, 18., 18.), tint);
            c.text(
                label,
                rect(tile.left, tile.top + 30., ui::width(tile), 18.),
                Small,
                Center,
                tint,
            );
            hits.push(Hit(tile, action));
        }
    }
}
