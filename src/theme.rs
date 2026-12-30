use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};

/// All colors are RGBA hex (0xRRGGBBAA).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Theme {
    pub(crate) bg: u32,
    pub(crate) overlay: u32,
    pub(crate) panel: u32,
    pub(crate) panel_hover: u32,
    pub(crate) border: u32,
    pub(crate) border_strong: u32,
    pub(crate) text: u32,
    pub(crate) dim: u32,
    pub(crate) dim_faint: u32,
    pub(crate) accent: u32,
    pub(crate) accent_hover: u32,
    pub(crate) accent_fg: u32,
    pub(crate) accent_disabled: u32,
    pub(crate) accent_top: u32,
    pub(crate) accent_bottom: u32,
    pub(crate) accent_hover_top: u32,
    pub(crate) accent_hover_bottom: u32,
    pub(crate) accent_border: u32,
    pub(crate) green: u32,
    pub(crate) green_bg: u32,
    pub(crate) green_border: u32,
    pub(crate) red: u32,
    pub(crate) red_bg: u32,
    pub(crate) red_border: u32,
    pub(crate) red_hover_bg: u32,
    pub(crate) yellow: u32,
    pub(crate) yellow_border: u32,
    pub(crate) yellow_bg: u32,
    pub(crate) term_bg: u32,
    pub(crate) term_text: u32,
    pub(crate) check_off: u32,
}

pub(crate) struct GtkPalette {
    pub(crate) window_bg: u32,
    pub(crate) window_fg: u32,
    pub(crate) card_bg: u32,
    pub(crate) accent_bg: u32,
    pub(crate) accent_fg: u32,
    pub(crate) error_bg: u32,
    pub(crate) error_fg: u32,
}

fn with_alpha(color: u32, a: u8) -> u32 {
    (color & 0xffffff00) | a as u32
}

/// Blend the RGB of `a` toward the RGB of `b`; keep the alpha of `a`.
fn mix_rgb(a: u32, b: u32, amount: f32) -> u32 {
    let ch = |shift: u32| -> u32 {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        (x + (y - x) * amount).round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | (a & 0xff)
}

fn parse_hex_color(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() == 6 {
        u32::from_str_radix(s, 16).ok().map(|c| (c << 8) | 0xff)
    } else if s.len() == 8 {
        u32::from_str_radix(s, 16).ok()
    } else {
        None
    }
}

impl Theme {
    pub(crate) fn from_palette(p: &GtkPalette) -> Self {
        let lum = (0.2126 * ((p.window_bg >> 24) & 0xff) as f32
            + 0.7152 * ((p.window_bg >> 16) & 0xff) as f32
            + 0.0722 * ((p.window_bg >> 8) & 0xff) as f32)
            / 255.0;
        let light = lum > 0.5;

        let bg = with_alpha(p.window_bg, 0xd9);
        let panel = with_alpha(p.card_bg, 0xcc);
        let panel_hover = with_alpha(mix_rgb(p.card_bg, p.window_fg, 0.09), 0xd9);
        let border = with_alpha(p.window_fg, 0x24);
        let border_strong = with_alpha(p.window_fg, 0x45);
        let text = with_alpha(p.window_fg, 0xff);
        let dim = with_alpha(p.window_fg, 0xaa);
        let dim_faint = with_alpha(p.window_fg, 0x66);

        let accent = with_alpha(p.accent_bg, 0xff);
        let accent_hover = with_alpha(mix_rgb(p.accent_bg, 0xffffff, 0.16), 0xff);
        let red = with_alpha(if light { p.error_fg } else { p.error_bg }, 0xff);

        Theme {
            bg,
            overlay: with_alpha(mix_rgb(p.window_bg, 0x000000, 0.6), 0xa6),
            panel,
            panel_hover,
            border,
            border_strong,
            text,
            dim,
            dim_faint,
            accent,
            accent_hover,
            accent_fg: with_alpha(p.accent_fg, 0xff),
            accent_disabled: with_alpha(p.accent_bg, 0x55),
            accent_top: with_alpha(mix_rgb(p.accent_bg, 0xffffff, 0.10), 0xff),
            accent_bottom: with_alpha(mix_rgb(p.accent_bg, 0x000000, 0.08), 0xff),
            accent_hover_top: with_alpha(mix_rgb(p.accent_bg, 0xffffff, 0.24), 0xff),
            accent_hover_bottom: with_alpha(mix_rgb(p.accent_bg, 0x000000, 0.01), 0xff),
            accent_border: with_alpha(p.accent_fg, 0x33),
            green: 0x86efacff,
            green_bg: with_alpha(mix_rgb(0x86efac, p.window_bg, 0.82), 0xdd),
            green_border: with_alpha(mix_rgb(0x86efac, p.window_bg, 0.50), 0xff),
            red,
            red_bg: with_alpha(mix_rgb(p.error_bg, p.window_bg, 0.80), 0xdd),
            red_border: with_alpha(mix_rgb(p.error_bg, p.window_bg, 0.45), 0xff),
            red_hover_bg: with_alpha(mix_rgb(p.error_bg, p.window_bg, 0.68), 0xee),
            yellow: 0xfcd34dff,
            yellow_border: 0x8a6d1fff,
            yellow_bg: 0x2b2512cc,
            term_bg: with_alpha(mix_rgb(p.window_bg, 0x000000, 0.45), 0xcc),
            term_text: with_alpha(p.window_fg, 0xff),
            check_off: with_alpha(p.window_fg, 0x14),
        }
    }

    /// Built-in dark palette, used when Mandara colors are not found.
    pub(crate) fn default_palette() -> Self {
        let p = GtkPalette {
            window_bg: 0x0e1529ff,
            window_fg: 0xf1f5f9ff,
            card_bg: 0x1e293bff,
            accent_bg: 0x3b82f6ff,
            accent_fg: 0xffffffff,
            error_bg: 0xff9797ff,
            error_fg: 0x690005ff,
        };
        Theme::from_palette(&p)
    }
}

static THEME: LazyLock<RwLock<Theme>> = LazyLock::new(|| RwLock::new(Theme::default_palette()));

pub(crate) fn t() -> Theme {
    *THEME.read().unwrap()
}

pub(crate) fn parse_gtk_palette(css: &str) -> Option<GtkPalette> {
    let mut map: HashMap<String, u32> = HashMap::new();
    for line in css.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("@define-color ") {
            let rest = rest.trim_end_matches(';').trim();
            let mut parts = rest.split_whitespace();
            if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                if let Some(color) = parse_hex_color(value) {
                    map.insert(name.to_string(), color);
                }
            }
        }
    }
    let get = |key: &str| map.get(key).copied();
    Some(GtkPalette {
        window_bg: get("window_bg_color")?,
        window_fg: get("window_fg_color")?,
        card_bg: get("card_bg_color").or_else(|| get("popover_bg_color")).unwrap_or(0x1e293bff),
        accent_bg: get("accent_bg_color").or_else(|| get("accent_color"))?,
        accent_fg: get("accent_fg_color").unwrap_or(0xffffffff),
        error_bg: get("error_bg_color").or_else(|| get("destructive_bg_color"))?,
        error_fg: get("error_fg_color").or_else(|| get("destructive_fg_color")).unwrap_or(0x000000ff),
    })
}

/// Read the GTK colors that Mandara generates (GTK4 first, then GTK3).
pub(crate) fn read_mandara_theme() -> Option<Theme> {
    let home = std::env::var("HOME").ok()?;
    for rel in [".config/gtk-4.0/noctalia.css", ".config/gtk-3.0/noctalia.css"] {
        let path = PathBuf::from(&home).join(rel);
        if let Ok(css) = std::fs::read_to_string(&path) {
            if let Some(palette) = parse_gtk_palette(&css) {
                return Some(Theme::from_palette(&palette));
            }
        }
    }
    None
}

pub(crate) fn set_theme(theme: Theme) {
    *THEME.write().unwrap() = theme;
}

pub(crate) fn refresh_theme() -> Theme {
    let theme = read_mandara_theme().unwrap_or_else(Theme::default_palette);
    *THEME.write().unwrap() = theme;
    theme
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mandara_gtk_colors() {
        let css = r#"
            @define-color accent_color #feb0d2;
            @define-color accent_bg_color #feb0d2;
            @define-color accent_fg_color #521d39;
            @define-color destructive_bg_color #ff9797;
            @define-color destructive_fg_color #690005;
            @define-color error_bg_color #ff9797;
            @define-color error_fg_color #690005;
            @define-color window_bg_color #191114;
            @define-color window_fg_color #eedfe3;
            @define-color card_bg_color #251d20;
            @define-color popover_bg_color @card_bg_color;
        "#;
        let pal = parse_gtk_palette(css).unwrap();
        assert_eq!(pal.window_bg, 0x191114ff);
        assert_eq!(pal.window_fg, 0xeedfe3ff);
        assert_eq!(pal.card_bg, 0x251d20ff);
        assert_eq!(pal.accent_bg, 0xfeb0d2ff);
        assert_eq!(pal.accent_fg, 0x521d39ff);
        let theme = Theme::from_palette(&pal);
        assert_eq!(theme.bg, 0x191114d9);
        assert_eq!(theme.accent, 0xfeb0d2ff);
        assert_eq!(theme.text, 0xeedfe3ff);
        assert!(parse_gtk_palette(":root { --x: #fff; }").is_none());
    }
}
