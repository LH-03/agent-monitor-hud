//! Compact, high-contrast tooltips share the HUD surface finish.

use super::color::color_or;
use super::gfx::FontKey;
use super::layout::{El, Paint, Th};

pub fn default_tip(text: &str, settings: &crate::config::Settings) -> El {
    let dark = super::style::dark(settings);
    let (background, edge, ink) = if dark {
        ("#FC202128", "#40FFFFFF", "#FFF9FAFC")
    } else {
        ("#FEFBFBFD", "#260F1826", "#FF161920")
    };
    let font = FontKey { family: "Segoe UI".into(), size_x100: 1200, weight: 400, wrap: true, trim: false, center: false };
    El::border(Paint::Solid(color_or(background, "")), Paint::Solid(color_or(edge, "")), 1.0, 6.0)
        .finish(super::finish::Finish::Shell { dark, intensity: 175, shadow: 0 })
        .p(Th::new(5.0, 2.0, 5.0, 3.0))
        .max_w(600.0)
        .child(El::text(text, font, Paint::Solid(color_or(ink, ""))))
}

/// The settings window's tooltip (`Style TargetType=ToolTip` in SettingsWindow.xaml).
pub fn settings_tip(text: &str) -> El {
    let font = FontKey { family: super::hud::UI_FAMILY.into(), size_x100: 1200, weight: 400, wrap: true, trim: false, center: false };
    El::border(Paint::Solid(color_or("#FB202128", "")), Paint::Solid(color_or("#40FFFFFF", "")), 1.0, 11.0)
        .finish(super::finish::Finish::Shell { dark: true, intensity: 175, shadow: 0 })
        .p(Th::new(13.0, 10.0, 13.0, 10.0))
        .max_w(390.0)
        .fx(super::hud::fx_key("settings.tooltip"))
        .child(El::text(text, font, Paint::Solid(color_or("#FFF5FAFF", ""))))
}
