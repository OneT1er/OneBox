//! Design tokens. No window hard-codes a color or a corner radius: it asks
//! `theme::t()` for the active theme, so switching themes is a redraw.
use std::sync::atomic::{AtomicUsize, Ordering};

pub const PREF: &str = "UI.Theme";

/// How a value slider is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    /// A block whose filled part is the value, ending in an accent edge.
    Tile,
    /// A thin rail with a round white knob.
    Knob,
}

#[derive(Debug)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,

    // Surfaces, from the window ground up to controls inside a card.
    pub bg: u32,
    pub sidebar: u32,
    pub card: u32,
    pub raised: u32,
    pub hover: u32,
    pub selected: u32,
    pub border: u32,
    pub outline: u32,
    /// Sunken area: inputs, segmented tracks, slider rails, plots.
    pub well: u32,
    /// Filled part of a tile slider and the body of an active toggle tile.
    pub active: u32,

    pub text: u32,
    pub soft: u32,
    pub faint: u32,
    pub disabled: u32,

    /// Accent for glyphs, lines, focus rings and small marks.
    pub primary: u32,
    /// A lighter or deeper accent that stays readable as text on a card.
    pub accent_text: u32,
    pub button: u32,
    pub button_hover: u32,
    pub on_button: u32,
    pub switch_on: u32,
    pub switch_off: u32,
    pub knob_on: u32,
    pub knob_off: u32,

    pub warn: u32,
    pub warn_surface: u32,
    pub danger: u32,
    pub danger_surface: u32,
    pub success: u32,
    pub success_surface: u32,
    pub info: u32,

    pub tooltip: u32,
    pub tooltip_text: u32,
    /// Second segment of the memory bar.
    pub cache: u32,
    /// Series colors for charts, meters and sparklines.
    pub series: [u32; 6],

    pub window_radius: f32,
    pub card_radius: f32,
    pub control_radius: f32,
    /// Push buttons and segmented controls. Large values become a capsule.
    pub button_radius: f32,
    pub slider: Slider,
}

pub static VIOLET: Theme = Theme {
    id: "violet",
    name: "紫影",
    dark: true,
    bg: 0x17151f,
    sidebar: 0x17151f,
    card: 0x211e2c,
    raised: 0x2b2839,
    hover: 0x322e44,
    selected: 0x3a3650,
    border: 0x2e2a3e,
    outline: 0x3a3650,
    well: 0x17151f,
    active: 0x36325a,
    text: 0xf2f1fa,
    soft: 0xa9a6c4,
    faint: 0x8e8bae,
    disabled: 0x6f6b8c,
    primary: 0x8e8cd8,
    accent_text: 0xaaa9ff,
    button: 0x8e8cd8,
    button_hover: 0xb0adf0,
    on_button: 0x17151f,
    switch_on: 0x8e8cd8,
    switch_off: 0x504d61,
    knob_on: 0xffffff,
    knob_off: 0xd1cfe0,
    warn: 0xffb875,
    warn_surface: 0x44332b,
    danger: 0xff818c,
    danger_surface: 0x44262f,
    success: 0x6fcf97,
    success_surface: 0x23362c,
    info: 0x75b7ef,
    tooltip: 0x252234,
    tooltip_text: 0xf2f1fa,
    cache: 0x5a5680,
    series: [0xaaa9ff, 0x70d9c4, 0xe9b58c, 0x86bdeb, 0xe59aa6, 0xb989dc],
    window_radius: 12.,
    card_radius: 10.,
    control_radius: 6.,
    button_radius: 6.,
    slider: Slider::Tile,
};

pub static APPLE_LIGHT: Theme = Theme {
    id: "apple-light",
    name: "苹果 · 浅色",
    dark: false,
    bg: 0xf2f2f7,
    sidebar: 0xe9e9ef,
    card: 0xffffff,
    raised: 0xf2f2f7,
    hover: 0xe5e5ea,
    selected: 0xffffff,
    border: 0xe0e0e6,
    outline: 0xd1d1d6,
    well: 0xe9e9ee,
    active: 0xd6e8ff,
    text: 0x1d1d1f,
    soft: 0x65656a,
    faint: 0x6e6e73,
    disabled: 0xaeaeb2,
    primary: 0x007aff,
    accent_text: 0x0066cc,
    button: 0x0071e3,
    button_hover: 0x0077ed,
    on_button: 0xffffff,
    switch_on: 0x34c759,
    switch_off: 0xd8d8dc,
    knob_on: 0xffffff,
    knob_off: 0xffffff,
    warn: 0xb25000,
    warn_surface: 0xfff1e0,
    danger: 0xd70015,
    danger_surface: 0xffe9e8,
    success: 0x248a3d,
    success_surface: 0xe3f7e8,
    info: 0x0071a4,
    tooltip: 0x3a3a3c,
    tooltip_text: 0xffffff,
    cache: 0xa7cfff,
    series: [0x007aff, 0x28a745, 0xe07a00, 0x5856d6, 0xe0245e, 0x0a93a8],
    window_radius: 16.,
    card_radius: 12.,
    control_radius: 8.,
    button_radius: 99.,
    slider: Slider::Knob,
};

pub static APPLE_DARK: Theme = Theme {
    id: "apple-dark",
    name: "苹果 · 深色",
    dark: true,
    bg: 0x1c1c1e,
    sidebar: 0x232325,
    card: 0x2c2c2e,
    raised: 0x3a3a3c,
    hover: 0x444446,
    selected: 0x636366,
    border: 0x38383a,
    outline: 0x48484a,
    well: 0x1c1c1e,
    active: 0x123f70,
    text: 0xf5f5f7,
    soft: 0xaeaeb2,
    faint: 0xa1a1a6,
    disabled: 0x7c7c80,
    primary: 0x0a84ff,
    accent_text: 0x64b1ff,
    button: 0x0a74e8,
    button_hover: 0x2b8cf5,
    on_button: 0xffffff,
    switch_on: 0x30d158,
    switch_off: 0x545458,
    knob_on: 0xffffff,
    knob_off: 0xffffff,
    warn: 0xffb340,
    warn_surface: 0x473519,
    danger: 0xff6961,
    danger_surface: 0x4a2525,
    success: 0x30d158,
    success_surface: 0x1d3b26,
    info: 0x64d2ff,
    tooltip: 0x48484a,
    tooltip_text: 0xffffff,
    cache: 0x2f5f94,
    series: [0x64b1ff, 0x30d158, 0xff9f0a, 0xb4a7ff, 0xff6482, 0x5ed3e6],
    window_radius: 16.,
    card_radius: 12.,
    control_radius: 8.,
    button_radius: 99.,
    slider: Slider::Knob,
};

static ALL: [&Theme; 3] = [&VIOLET, &APPLE_LIGHT, &APPLE_DARK];
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// What the user can pick, in display order: (saved value, label, caption).
pub const CHOICES: [(&str, &str, &str); 4] = [
    ("violet", "紫影", "深色 · 经典"),
    ("apple", "苹果", "跟随系统"),
    ("apple-light", "苹果浅色", "始终浅色"),
    ("apple-dark", "苹果深色", "始终深色"),
];

/// The theme in use on this frame.
pub fn t() -> &'static Theme {
    ALL[ACTIVE.load(Ordering::Relaxed)]
}

/// Map a saved choice to a concrete theme. Unknown values fall back to 紫影.
pub fn resolve(choice: Option<&str>, system_light: bool) -> &'static Theme {
    match choice {
        Some("apple") if system_light => &APPLE_LIGHT,
        Some("apple" | "apple-dark") => &APPLE_DARK,
        Some("apple-light") => &APPLE_LIGHT,
        _ => &VIOLET,
    }
}

/// Returns true when the active theme changed and windows need a redraw.
pub fn activate(theme: &'static Theme) -> bool {
    let index = ALL.iter().position(|t| t.id == theme.id).unwrap_or(0);
    ACTIVE.swap(index, Ordering::Relaxed) != index
}

/// Read the saved choice and the Windows app mode. Call at startup, after a
/// settings change and when Windows reports a color change.
pub fn reload() -> bool {
    let saved = crate::prefs::get(PREF);
    activate(resolve(saved.as_deref(), crate::prefs::system_light()))
}

/// GDI wants 0x00BBGGRR.
pub const fn bgr(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16 & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: u32) -> f32 {
        let channel = |shift: u32| {
            let v = (rgb >> shift & 255) as f32 / 255.;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }
    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_keeps_text_readable() {
        for t in ALL {
            for (label, fg, grounds) in [
                ("text", t.text, vec![t.bg, t.card, t.raised, t.hover]),
                ("soft", t.soft, vec![t.bg, t.card, t.raised, t.sidebar]),
                ("faint", t.faint, vec![t.bg, t.card]),
                ("accent", t.accent_text, vec![t.bg, t.card]),
                ("button", t.on_button, vec![t.button]),
                ("warn", t.warn, vec![t.card, t.warn_surface]),
                ("danger", t.danger, vec![t.card, t.danger_surface]),
                ("tooltip", t.tooltip_text, vec![t.tooltip]),
            ] {
                for bg in grounds {
                    let ratio = contrast(fg, bg);
                    assert!(ratio >= 4.4, "{} {label} on {bg:06x}: {ratio:.2}", t.id);
                }
            }
            // Marks and rails are not text and need 3:1 against a card.
            assert!(contrast(t.primary, t.card) >= 3., "{} primary", t.id);
        }
    }
    #[test]
    fn saved_choice_follows_windows_only_for_the_automatic_apple_theme() {
        assert_eq!(resolve(None, true).id, "violet");
        assert_eq!(resolve(Some("nonsense"), true).id, "violet");
        assert_eq!(resolve(Some("apple"), true).id, "apple-light");
        assert_eq!(resolve(Some("apple"), false).id, "apple-dark");
        assert_eq!(resolve(Some("apple-light"), false).id, "apple-light");
        assert_eq!(resolve(Some("apple-dark"), true).id, "apple-dark");
        for (id, _, _) in CHOICES {
            assert!(ALL.iter().any(|t| t.id.starts_with(id)));
        }
    }
    #[test]
    fn gdi_order() {
        assert_eq!(bgr(0x17151f), 0x1f1517);
    }
}
