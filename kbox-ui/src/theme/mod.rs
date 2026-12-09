//! kbox theme: a GPUI Kit theme file (`assets/themes/kbox-dark.json`) plus the embedded font.

pub mod fonts;

use std::{rc::Rc, time::Duration};

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeSet};
use gpui_kit::{App, FontFeatures, Hsla, Pixels, Styled, px, relative};

/// The default dark theme in GPUI Kit's theme format, embedded in the binary.
pub const DEFAULT_DARK_JSON: &str = include_str!("../../assets/themes/kbox-dark.json");

/// Height of a code line (§2.5): 19.4 px per 12.5 px of mono size, kept relative
/// so it follows the font size.
pub const CODE_LINE_HEIGHT: f32 = 19.4 / 12.5;

/// Mono/code text sits a fixed step above the root font (§3: 12.5 px at a 12 px root),
/// so the theme's `font.size` is the single scaling knob for UI and code together.
pub const MONO_FONT_STEP: f32 = 0.5;

/// Status-line text sits a fixed step below the root font (§3: 11.5 px at a 12 px root).
pub const STATUS_FONT_STEP: f32 = 0.5;

/// Installs the embedded fonts and the kbox theme (dark mode, flat, no motion).
/// Call right after `gpui_kit::init`.
///
/// Kit's focus ring is off because the style guide forbids rings (§1, §8.2); panels show
/// focus with [`panel_title_color`] instead, and editors with their caret.
pub fn init(cx: &mut App) {
    let set: ThemeSet = serde_json::from_str(DEFAULT_DARK_JSON).expect("kbox-dark.json is valid");
    let config = Rc::new(
        set.themes
            .into_iter()
            .next()
            .expect("kbox-dark.json has a theme"),
    );
    let family = config.mono_font_family.clone().unwrap_or_default();
    let family = fonts::register_and_resolve(&family, cx);

    Theme::update(cx, |theme| {
        theme.apply_config(&config);
        derive_font_sizes(theme);
        theme.font_family = family.clone().into();
        theme.mono_font_family = family.into();
        theme.focus_ring = false;
        let motion = &mut theme.motion;
        motion.duration_instant = Duration::ZERO;
        motion.duration_fast = Duration::ZERO;
        motion.duration_normal = Duration::ZERO;
        motion.duration_slow = Duration::ZERO;
    });
}

/// Panel title colour (§4.1, §8.2): `fg` when the panel contains focus, `dim` otherwise.
pub fn panel_title_color(focused: bool, cx: &App) -> Hsla {
    let theme = cx.theme();
    if focused {
        theme.foreground
    } else {
        theme.muted_foreground
    }
}

/// Derives the dependent font sizes from the root `font.size` (§3), so scaling the
/// root scales code and chrome together.
pub fn derive_font_sizes(theme: &mut Theme) {
    theme.mono_font_size = px(f32::from(theme.font_size) + MONO_FONT_STEP);
}

/// Status-line text size (§3): one step below the root font.
pub fn status_text_size(cx: &App) -> Pixels {
    px(f32::from(cx.theme().font_size) - STATUS_FONT_STEP)
}

/// Code text (§3, §2.5): the theme's mono font, relative line height, no ligatures.
pub fn code_text<E: Styled>(element: E, cx: &App) -> E {
    let theme = cx.theme();
    element
        .font_family(theme.mono_font_family.clone())
        .text_size(theme.mono_font_size)
        .line_height(relative(CODE_LINE_HEIGHT))
        .font_features(FontFeatures::disable_ligatures())
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::ThemeMode;
    use gpui_kit::px;

    use super::*;

    #[test]
    fn default_theme_applies() {
        let set: ThemeSet = serde_json::from_str(DEFAULT_DARK_JSON).unwrap();
        let config = Rc::new(set.themes.into_iter().next().unwrap());
        let mut theme = Theme::default();
        theme.apply_config(&config);
        derive_font_sizes(&mut theme);
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert_eq!(theme.radius, px(0.));
        assert_eq!(theme.font_size, px(13.));
        assert_eq!(theme.mono_font_size, px(13. + MONO_FONT_STEP));
        assert_eq!(theme.colors.background, gpui_kit::rgb(0x1b1d23).into());
        assert_eq!(theme.colors.primary, gpui_kit::rgb(0xa58bff).into());
        assert!(theme.highlight_theme.style("keyword").is_some());
    }
}
