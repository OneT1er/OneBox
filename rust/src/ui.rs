//! Controls shared by every window. They read `theme::t()`, take plain
//! geometry and return plain geometry, so a window only decides layout.
use crate::{
    drawing::{Align, Canvas, Font, Rect, rect},
    theme::{Slider, t},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
    /// Text only until hovered.
    Plain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Warn,
    Danger,
    Success,
}

pub fn width(r: Rect) -> f32 {
    r.right - r.left
}
pub fn height(r: Rect) -> f32 {
    r.bottom - r.top
}
pub fn inset(r: Rect, by: f32) -> Rect {
    rect(
        r.left + by,
        r.top + by,
        width(r) - by * 2.,
        height(r) - by * 2.,
    )
}
pub fn centered(r: Rect, w: f32, h: f32) -> Rect {
    rect(
        (r.left + r.right - w) * 0.5,
        (r.top + r.bottom - h) * 0.5,
        w,
        h,
    )
}
pub fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// A filled shape with a one-pixel outline.
pub fn outlined(c: &Canvas, r: Rect, radius: f32, fill: u32, outline: u32) {
    c.fill(r, radius, outline);
    c.fill(inset(r, 1.), (radius - 1.).max(0.), fill);
}
/// The rounded ground of a whole window.
pub fn window(c: &Canvas, w: f32, h: f32) {
    outlined(c, rect(0., 0., w, h), t().window_radius, t().bg, t().border);
}
/// A grouped card. Light themes need a hairline to separate white from gray.
pub fn card(c: &Canvas, r: Rect) {
    if t().dark {
        c.fill(r, t().card_radius, t().card);
    } else {
        outlined(c, r, t().card_radius, t().card, t().border);
    }
}
pub fn divider(c: &Canvas, x: f32, y: f32, w: f32) {
    c.line((x, y), (x + w, y), 1., t().border);
}

/// The OneBox mark, 18 x 18.
pub fn logo(c: &Canvas, x: f32, y: f32) {
    c.fill(rect(x, y, 18., 18.), 5., t().primary);
    c.fill(rect(x + 4., y + 4., 10., 10.), 3., t().bg);
    c.fill(rect(x + 9., y + 9., 5., 5.), 1.5, t().accent_text);
}
pub fn check(c: &Canvas, x: f32, y: f32, size: f32, tint: u32) {
    let u = size / 12.;
    c.line((x, y), (x + 4. * u, y + 4. * u), 1.8, tint);
    c.line((x + 4. * u, y + 4. * u), (x + size, y - 4. * u), 1.8, tint);
}

pub fn button(c: &Canvas, r: Rect, label: &str, kind: Kind, hover: bool) {
    let radius = t().button_radius;
    let (font, tint) = match kind {
        Kind::Primary => {
            c.fill(r, radius, if hover { t().button_hover } else { t().button });
            (Font::Heading, t().on_button)
        }
        Kind::Secondary => {
            outlined(
                c,
                r,
                radius,
                if hover { t().hover } else { t().card },
                t().outline,
            );
            (Font::Label, t().text)
        }
        Kind::Danger => {
            c.fill(
                r,
                radius,
                if hover {
                    t().danger_surface
                } else {
                    t().raised
                },
            );
            (Font::Heading, t().danger)
        }
        Kind::Plain => {
            if hover {
                c.fill(r, radius, t().hover);
            }
            (Font::Label, t().accent_text)
        }
    };
    c.text(label, r, font, Align::Center, tint);
}
/// A square glyph button with a 16-pixel symbol.
pub fn icon_button(c: &Canvas, r: Rect, symbol: &str, tint: u32, hover: bool) {
    if hover {
        c.fill(r, t().control_radius, t().hover);
    }
    c.symbol(symbol, centered(r, 16., 16.), tint);
}

pub const SWITCH: (f32, f32) = (36., 20.);
/// `y` is the vertical center. The control is `SWITCH` in size.
pub fn switch(c: &Canvas, x: f32, y: f32, on: bool) {
    let (w, h) = SWITCH;
    c.fill(
        rect(x, y - h / 2., w, h),
        h / 2.,
        if on { t().switch_on } else { t().switch_off },
    );
    let d = h - 4.;
    c.fill(
        rect(x + if on { w - d - 2. } else { 2. }, y - d / 2., d, d),
        d / 2.,
        if on { t().knob_on } else { t().knob_off },
    );
}
/// `y` is the vertical center. The box is 16 x 16.
pub fn checkbox(c: &Canvas, x: f32, y: f32, on: bool) {
    let r = rect(x, y - 8., 16., 16.);
    if on {
        c.fill(r, 4., t().button);
        check(c, x + 3., y, 10., t().on_button);
    } else {
        outlined(c, r, 4., t().well, t().disabled);
    }
}

/// Equal cells inside a segmented control.
pub fn segments(r: Rect, count: usize) -> Vec<Rect> {
    let inner = inset(r, 2.);
    let step = width(inner) / count.max(1) as f32;
    (0..count)
        .map(|i| rect(inner.left + step * i as f32, inner.top, step, height(inner)))
        .collect()
}
pub fn segmented(
    c: &Canvas,
    r: Rect,
    labels: &[impl AsRef<str>],
    selected: Option<usize>,
    hover: Option<usize>,
) {
    let radius = t().control_radius + 2.;
    c.fill(r, radius, t().well);
    for (i, (cell, label)) in segments(r, labels.len())
        .into_iter()
        .zip(labels)
        .enumerate()
    {
        let on = selected == Some(i);
        if on {
            if t().dark {
                c.fill(cell, radius - 2., t().selected);
            } else {
                outlined(c, cell, radius - 2., t().selected, t().outline);
            }
        } else if hover == Some(i) {
            c.fill(cell, radius - 2., t().hover);
        }
        c.text(
            label.as_ref(),
            rect(cell.left + 4., cell.top, width(cell) - 8., height(cell)),
            if on { Font::Heading } else { Font::Label },
            Align::Center,
            if on { t().text } else { t().soft },
        );
    }
}

/// `ratio` is 0..=1. Works for any height; 24 to 28 pixels suits a mouse.
pub fn slider(c: &Canvas, r: Rect, ratio: f32, hover: bool) {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0., 1.)
    } else {
        0.
    };
    match t().slider {
        Slider::Tile => {
            c.fill(r, 8., t().well);
            let (w, h) = ((width(r) - 4.) * ratio, height(r) - 2.);
            if w > 0. {
                let round = (w * 0.5).min(7.);
                c.fill(rect(r.left + 1., r.top + 1., w, h), round, t().active);
                c.fill(
                    rect(r.left + 1. + w - round, r.top + 1., round, h),
                    0.,
                    t().active,
                );
            }
            c.fill(
                rect(r.left + 1. + w, r.top + 1., 2., h),
                0.,
                if hover { t().accent_text } else { t().primary },
            );
        }
        Slider::Knob => {
            let d = height(r).min(18.);
            let y = (r.top + r.bottom) * 0.5;
            let x = r.left + d / 2. + (width(r) - d) * ratio;
            c.fill(rect(r.left, y - 2., width(r), 4.), 2., t().switch_off);
            c.fill(rect(r.left, y - 2., x - r.left, 4.), 2., t().primary);
            let edge = if hover { t().primary } else { t().outline };
            outlined(
                c,
                rect(x - d / 2., y - d / 2., d, d),
                d / 2.,
                t().knob_on,
                edge,
            );
        }
    }
}
/// The inverse of `slider`: where a pointer sits, as 0..=1.
pub fn slider_ratio(r: Rect, x: f32) -> f32 {
    let (left, span) = match t().slider {
        Slider::Tile => (r.left, width(r)),
        Slider::Knob => {
            let d = height(r).min(18.);
            (r.left + d / 2., width(r) - d)
        }
    };
    ((x - left) / span.max(1.)).clamp(0., 1.)
}

pub fn field(c: &Canvas, r: Rect, value: &str, placeholder: &str, hover: bool) {
    outlined(
        c,
        r,
        t().control_radius,
        t().well,
        if hover { t().primary } else { t().outline },
    );
    let multi = height(r) > 40.;
    let pad = if multi { 6. } else { 0. };
    let (text, tint) = if value.is_empty() {
        (placeholder, t().faint)
    } else {
        (value, t().text)
    };
    c.text(
        text,
        rect(
            r.left + 9.,
            r.top + pad,
            width(r) - 18.,
            height(r) - pad * 2.,
        ),
        if multi { Font::Paragraph } else { Font::Label },
        Align::Left,
        tint,
    );
}

pub fn tone(tone: Tone) -> (u32, u32) {
    match tone {
        Tone::Neutral => (t().soft, t().raised),
        Tone::Accent => (t().accent_text, t().active),
        Tone::Warn => (t().warn, t().warn_surface),
        Tone::Danger => (t().danger, t().danger_surface),
        Tone::Success => (t().success, t().success_surface),
    }
}
/// A small rounded label. `y` is the vertical center. Returns its width.
pub fn tag(c: &Canvas, x: f32, y: f32, label: &str, kind: Tone) -> f32 {
    let w = c.measure(label, Font::Small, 240.).0 + 14.;
    let (text, ground) = tone(kind);
    let r = rect(x, y - 9., w, 18.);
    c.fill(r, 5., ground);
    c.text(label, r, Font::Small, Align::Center, text);
    w
}
/// Stacked horizontal bar. Each part is (fraction, color).
pub fn stacked(c: &Canvas, r: Rect, parts: &[(f32, u32)]) {
    let radius = height(r) / 2.;
    c.fill(r, radius, t().switch_off);
    let mut x = r.left;
    for (i, &(share, tint)) in parts.iter().enumerate() {
        let w = (width(r) * share.clamp(0., 1.)).min(r.right - x);
        if w <= 0. {
            continue;
        }
        let part = rect(x, r.top, w, height(r));
        if i == 0 {
            // Round only the outer end; the next part continues the bar.
            c.fill(part, radius.min(w / 2.), tint);
            let square = (w - radius).max(0.);
            c.fill(
                rect(
                    x + w - square.min(radius),
                    r.top,
                    square.min(radius),
                    height(r),
                ),
                0.,
                tint,
            );
        } else {
            c.fill(part, 0., tint);
        }
        x += w;
    }
}
/// A thin scroll indicator inside `track`. Draws nothing when all fits.
pub fn scrollbar(c: &Canvas, track: Rect, offset: f32, extent: f32) {
    if let Some(thumb) = scroll_thumb(track, offset, extent) {
        c.fill(thumb, width(thumb) / 2., t().disabled);
    }
}
pub fn scroll_thumb(track: Rect, offset: f32, extent: f32) -> Option<Rect> {
    let view = height(track);
    (extent > view + 0.5).then(|| {
        let h = (view * view / extent).max(24.);
        let room = extent - view;
        let y = track.top + (view - h) * (offset / room).clamp(0., 1.);
        rect(track.left, y, width(track), h)
    })
}
pub fn tooltip(c: &Canvas, r: Rect, label: &str) {
    outlined(c, r, 7., t().tooltip, t().outline);
    c.text(
        label,
        rect(r.left + 8., r.top, width(r) - 16., height(r)),
        Font::Small,
        Align::Center,
        t().tooltip_text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segments_fill_the_track_without_gaps() {
        let cells = segments(rect(10., 5., 304., 32.), 3);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0].left, 12.);
        assert!((cells[2].right - 312.).abs() < 0.01);
        assert!((cells[0].right - cells[1].left).abs() < 0.01);
        assert_eq!(height(cells[1]), 28.);
    }
    #[test]
    fn slider_position_round_trips_and_clamps() {
        let r = rect(100., 0., 200., 28.);
        assert_eq!(slider_ratio(r, 0.), 0.);
        assert_eq!(slider_ratio(r, 900.), 1.);
        assert!((slider_ratio(r, 200.) - 0.5).abs() < 0.01);
    }
    #[test]
    fn scroll_thumb_stays_inside_the_track() {
        let track = rect(0., 40., 4., 600.);
        assert!(scroll_thumb(track, 0., 600.).is_none());
        let end = scroll_thumb(track, 99999., 90000.).unwrap();
        assert!(end.bottom <= 640.01 && height(end) >= 24.);
        assert_eq!(scroll_thumb(track, 0., 1200.).unwrap().top, 40.);
    }
}
