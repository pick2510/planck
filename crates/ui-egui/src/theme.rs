//! Light and dark themes: one set of named colours per theme ([`Tokens`]); widgets take their colours from it,
//! never from literals.
//!
//! Warm graphite neutrals with planck's orange as the single accent. The theme follows the system unless chosen in
//! the viewer; where the system reports none, it is dark.

use eframe::egui::{self, Color32, Stroke, Theme, ThemePreference, vec2};

/// The colours of one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    /// Behind the image.
    pub canvas: Color32,
    /// Top bar and status bar.
    pub bar: Color32,
    /// The side panel.
    pub panel: Color32,
    /// Menus, popups and windows.
    pub card: Color32,
    /// Text fields and other sunken areas.
    pub field: Color32,
    /// Separators and outlines.
    pub border: Color32,
    pub text: Color32,
    /// Secondary text: keys, hints, units.
    pub muted: Color32,
    /// Section titles, selection, the active choice.
    pub accent: Color32,
    pub warn: Color32,
    pub error: Color32,
}

pub const DARK: Tokens = Tokens {
    canvas: Color32::from_rgb(0x14, 0x12, 0x10),
    bar: Color32::from_rgb(0x1c, 0x1a, 0x17),
    panel: Color32::from_rgb(0x21, 0x1f, 0x1c),
    card: Color32::from_rgb(0x2a, 0x27, 0x23),
    field: Color32::from_rgb(0x12, 0x11, 0x0f),
    border: Color32::from_rgb(0x3a, 0x36, 0x31),
    text: Color32::from_rgb(0xec, 0xe7, 0xe1),
    muted: Color32::from_rgb(0xa3, 0x9c, 0x93),
    accent: Color32::from_rgb(0xff, 0x9a, 0x3c),
    warn: Color32::from_rgb(0xff, 0xc8, 0x57),
    error: Color32::from_rgb(0xff, 0x6b, 0x6b),
};

pub const LIGHT: Tokens = Tokens {
    canvas: Color32::from_rgb(0xe9, 0xe6, 0xe1),
    bar: Color32::from_rgb(0xf7, 0xf5, 0xf2),
    panel: Color32::from_rgb(0xff, 0xff, 0xff),
    card: Color32::from_rgb(0xff, 0xff, 0xff),
    field: Color32::from_rgb(0xf1, 0xee, 0xea),
    border: Color32::from_rgb(0xd6, 0xd1, 0xca),
    text: Color32::from_rgb(0x24, 0x20, 0x1c),
    muted: Color32::from_rgb(0x65, 0x5d, 0x54),
    accent: Color32::from_rgb(0xc2, 0x41, 0x0c),
    warn: Color32::from_rgb(0x8a, 0x52, 0x00),
    error: Color32::from_rgb(0xc8, 0x1e, 0x1e),
};

/// The tokens of a theme.
pub fn of(theme: Theme) -> Tokens {
    match theme {
        Theme::Dark => DARK,
        Theme::Light => LIGHT,
    }
}

/// The tokens of the theme shown now.
pub fn tokens(ctx: &egui::Context) -> Tokens {
    of(ctx.theme())
}

/// A theme choice's id (in prefs and the `ui.theme` command).
pub fn choice_id(p: ThemePreference) -> &'static str {
    match p {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

pub fn parse_choice(s: &str) -> Option<ThemePreference> {
    match s {
        "system" => Some(ThemePreference::System),
        "light" => Some(ThemePreference::Light),
        "dark" => Some(ThemePreference::Dark),
        _ => None,
    }
}

/// Sets up both themes' styles and shows `choice`. Where the system reports no theme, dark is shown.
pub fn install(ctx: &egui::Context, choice: ThemePreference) {
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |style| configure(style, theme));
    }
    ctx.options_mut(|o| o.fallback_theme = Theme::Dark);
    ctx.set_theme(choice);
}

fn configure(style: &mut egui::Style, theme: Theme) {
    let t = of(theme);
    style.spacing.item_spacing = vec2(8.0, 6.0);
    style.spacing.button_padding = vec2(10.0, 4.0);
    style.spacing.interact_size.y = 24.0;
    let mut v = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    v.panel_fill = t.canvas;
    v.window_fill = t.card;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.extreme_bg_color = t.field;
    v.text_edit_bg_color = Some(t.field);
    v.faint_bg_color = t.card;
    v.selection.bg_fill = t.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.override_text_color = Some(t.text);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = egui::CornerRadius::same(6);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    // What the host set up for the cursor (a test harness turns blinking off) stays.
    v.text_cursor = style.visuals.text_cursor.clone();
    style.visuals = v;
}

/// WCAG contrast ratio of two opaque colours (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
