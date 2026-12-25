//! 音频输出: the device list and the volume slider.
use super::*;
use crate::ui;

const LIST: f32 = 37.;
const ROW: f32 = 34.;

/// The volume slider of a card whose bottom row starts at `top`.
fn track(top: f32) -> Rect {
    rect(57., top + 2., 164., 28.)
}
pub fn volume_at(x: f32) -> u32 {
    (ui::slider_ratio(track(0.), x) * 100.).round() as u32
}

fn device_row(view: &View, c: &Canvas, row: Rect, index: usize, device: &Device) {
    let top = row.top;
    if view.hover == Some(Action::Device(index)) {
        c.fill(row, t().control_radius, t().hover);
    } else if device.active {
        c.fill(row, t().control_radius, t().raised);
    }
    c.fill(
        rect(row.left + 8., top + 13., 6., 6.),
        3.,
        if device.active {
            t().primary
        } else {
            t().switch_off
        },
    );
    let mut end = row.right - 8.;
    if device.active {
        ui::check(c, end - 13., top + 16., 12., t().primary);
        end -= 22.;
    }
    if let Some(key) = device.hotkey.filter(|n| *n != 0) {
        let label = crate::desktop::shortcut_name(key);
        let width = (label.chars().count() as f32 * 6.5).min(115.);
        c.text(
            &label,
            rect(end - width, top, width, 32.),
            Small,
            Right,
            t().faint,
        );
        end -= width + 8.;
    }
    let left = row.left + 22.;
    c.text(
        &device.name,
        rect(left, top, end - left, 32.),
        Label,
        Left,
        if device.active { t().text } else { t().soft },
    );
}

pub(super) struct Card;
impl Widget for Card {
    fn height(&self, view: &View) -> Option<f32> {
        view.audio.then(|| {
            if view.audio_closed {
                FOLDED
            } else {
                82. + view.devices.len().max(1) as f32 * ROW
            }
        })
    }
    fn draw(&self, view: &View, c: &Canvas, area: Rect, hits: &mut Vec<Hit>) {
        ui::card(c, area);
        hits.push(fold_header(
            view,
            c,
            area,
            "Audio",
            Action::Output,
            view.audio_closed,
        ));
        if view.audio_closed {
            return;
        }
        let (x, w) = (area.left + 10., ui::width(area) - 20.);
        if view.devices.is_empty() {
            c.text(
                "未找到音频输出",
                rect(x, area.top + 36., w, 32.),
                Small,
                Left,
                t().soft,
            );
        }
        for (i, device) in view.devices.iter().enumerate() {
            let row = rect(x, area.top + LIST + i as f32 * ROW, w, 32.);
            device_row(view, c, row, i, device);
            hits.push(Hit(row, Action::Device(i)));
        }
        let (level, muted) = view.volume.unwrap_or_default();
        let top = area.bottom - 42.;
        let mute = rect(x, top, 32., 32.);
        ui::icon_button(
            c,
            mute,
            if muted { "Mute" } else { "Audio" },
            if muted { t().warn } else { t().soft },
            view.hover == Some(Action::Mute),
        );
        let bar = track(top);
        ui::slider(
            c,
            bar,
            level as f32 / 100.,
            view.hover == Some(Action::Volume),
        );
        c.text(
            &view.volume.map_or("--".to_owned(), |_| level.to_string()),
            rect(area.right - 42., top, 32., 32.),
            Brand,
            Right,
            t().text,
        );
        if view.volume.is_some() {
            hits.push(Hit(mute, Action::Mute));
            hits.push(Hit(bar, Action::Volume));
        }
    }
}
