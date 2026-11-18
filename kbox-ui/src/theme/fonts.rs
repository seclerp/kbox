//! Embedded JetBrains Mono (SIL OFL 1.1, see `assets/fonts/OFL.txt`).

use std::borrow::Cow;

use gpui_kit::App;

/// Families tried when the configured font isn't available (§3).
const FALLBACK_FAMILIES: &[&str] = &["SF Mono", "Menlo", "Consolas"];

const FONTS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf"),
];

/// Registers the embedded fonts with GPUI's text system.
pub fn register(cx: &App) -> anyhow::Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}

/// Registers the embedded fonts and returns the family to use: `preferred` when it's
/// available, otherwise the first installed fallback (§3), otherwise `preferred` as-is.
pub fn register_and_resolve(preferred: &str, cx: &App) -> String {
    if let Err(err) = register(cx) {
        log::warn!("failed to register embedded fonts: {err:#}");
    }
    let available = cx.text_system().all_font_names();
    let family = resolve_family(preferred, &available);
    if family != preferred {
        log::warn!("font family '{preferred}' is not available, using '{family}'");
    }
    family
}

fn resolve_family(preferred: &str, available: &[String]) -> String {
    std::iter::once(preferred)
        .chain(FALLBACK_FAMILIES.iter().copied())
        .find(|family| available.iter().any(|name| name == family))
        .unwrap_or(preferred)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn prefers_configured_family() {
        let available = names(&["Menlo", "JetBrains Mono"]);
        assert_eq!(
            resolve_family("JetBrains Mono", &available),
            "JetBrains Mono"
        );
    }

    #[test]
    fn falls_back_in_order() {
        let available = names(&["Consolas", "Menlo"]);
        assert_eq!(resolve_family("JetBrains Mono", &available), "Menlo");
    }

    #[test]
    fn keeps_preferred_when_nothing_matches() {
        assert_eq!(resolve_family("JetBrains Mono", &[]), "JetBrains Mono");
    }

    #[test]
    fn embedded_fonts_are_truetype() {
        for font in FONTS {
            assert_eq!(&font[..4], &[0, 1, 0, 0]);
        }
    }
}
