//! The asset source kbox's views need: GPUI Kit's default icons plus the
//! additional icons used by kbox.

use std::borrow::Cow;

use gpui_kit::assets::{Assets as DefaultAssets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};

// Icons outside GPUI Kit's default bundle. An icon missing here
// renders blank, so add every non-default `gpui_kit::assets::IconName` used.
icon_assets!(ExtraIcons, [Download, Hammer, RotateCcw, Square, Trash]);

/// Pass to `application().with_assets` so every icon kbox draws loads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(data) => Ok(Some(data)),
            None => DefaultAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = DefaultAssets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName;

    use super::Assets;

    #[gpui_kit::test]
    fn loads_extra_and_default_icons() {
        for icon in [
            IconName::Download,
            IconName::Hammer,
            IconName::RotateCcw,
            IconName::Square,
            IconName::Trash,
            IconName::Play,
        ] {
            let path = icon.path();
            let data = Assets.load(&path).expect("load icon");
            assert!(
                data.is_some_and(|data| !data.is_empty()),
                "{path} is bundled"
            );
        }
    }
}
