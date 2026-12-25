//! OneMic: sharing state and eight toggles.
use super::*;
use crate::{
    studio::control::{BUTTONS, Button},
    ui::{self, Tone},
};

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.studio
            .as_ref()
            .map(|_| if view.studio_closed { FOLDED } else { 144. })
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        let Some(studio) = &view.studio else {
            return;
        };
        let controller = studio.borrow();
        ui::card(c, area);
        hits.push(fold_header(
            view,
            c,
            area,
            "OneMic",
            Action::OneMic,
            view.studio_closed,
        ));
        let config = &controller.config;
        let noise = if config.denoise {
            format!("降噪 {}", config.model)
        } else {
            "降噪关".into()
        };
        let (sharing, tone) = if controller.running {
            ("共享中", Tone::Success)
        } else if controller.wanted {
            ("连接中", Tone::Warn)
        } else {
            ("未共享", Tone::Neutral)
        };
        // The state sits beside the chevron and the noise model fills the rest.
        let left = area.left + 80.;
        let tag = area.right - 31. - c.measure(sharing, Small, 240.).0 - 14.;
        ui::tag(c, tag, area.top + 20., sharing, tone);
        c.text(
            &noise,
            rect(left, area.top, tag - 6. - left, FOLDED),
            Small,
            Right,
            t().soft,
        );
        if view.studio_closed {
            return;
        }
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let r = rect(
                area.left + 10. + (i % 4) as f32 * 62.,
                area.top + 38. + (i / 4) as f32 * 50.,
                56.,
                44.,
            );
            let (symbol, active) = controller.state(button);
            let action = Action::Studio(button);
            let radius = t().control_radius;
            if active {
                ui::outlined(c, r, radius, t().active, t().primary);
            } else {
                let hover = view.hover == Some(action);
                c.fill(r, radius, if hover { t().hover } else { t().raised });
            }
            let tint = if button == Button::Explode {
                t().danger
            } else if active {
                t().accent_text
            } else {
                t().soft
            };
            c.symbol(symbol, ui::centered(r, 18., 18.), tint);
            hits.push(Hit(r, action));
        }
    }
}
