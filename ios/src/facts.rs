//! What the system says about the person, the screen and the phone, for the
//! `Ui`.

use objc2::runtime::AnyClass;
use objc2::{msg_send, sel};
use objc2_foundation::{NSBundle, NSProcessInfo, NSProcessInfoThermalState};
use objc2_ui_kit::{
    UIAccessibilityButtonShapesEnabled, UIAccessibilityContrast, UIAccessibilityIsInvertColorsEnabled, UIAccessibilityIsOnOffSwitchLabelsEnabled,
    UIAccessibilityIsReduceMotionEnabled, UIAccessibilityIsReduceTransparencyEnabled, UIAccessibilityPrefersCrossFadeTransitions,
    UIAccessibilityShouldDifferentiateWithoutColor, UIDisplayGamut, UIFont, UIFontMetrics, UIFontTextStyle, UIFontTextStyleBody,
    UIFontTextStyleCallout, UIFontTextStyleCaption1, UIFontTextStyleCaption2, UIFontTextStyleFootnote, UIFontTextStyleHeadline,
    UIFontTextStyleLargeTitle, UIFontTextStyleSubheadline, UIFontTextStyleTitle1, UIFontTextStyleTitle2, UIFontTextStyleTitle3, UILegibilityWeight,
    UITraitEnvironment, UIUserInterfaceLayoutDirection, UIUserInterfaceStyle, UIView,
};
use secant::{Preferences, TextKind, Ui};

fn style_of(kind: TextKind) -> &'static UIFontTextStyle {
    // SAFETY: constants of UIKit.
    unsafe {
        match kind {
            TextKind::LargeTitle => UIFontTextStyleLargeTitle,
            TextKind::Title1 => UIFontTextStyleTitle1,
            TextKind::Title2 => UIFontTextStyleTitle2,
            TextKind::Title3 => UIFontTextStyleTitle3,
            TextKind::Headline => UIFontTextStyleHeadline,
            TextKind::Body => UIFontTextStyleBody,
            TextKind::Callout => UIFontTextStyleCallout,
            TextKind::Subheadline => UIFontTextStyleSubheadline,
            TextKind::Footnote => UIFontTextStyleFootnote,
            TextKind::Caption1 => UIFontTextStyleCaption1,
            TextKind::Caption2 => UIFontTextStyleCaption2,
        }
    }
}

/// What an app picks its theme by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    /// Increase Contrast is on.
    pub contrast: bool,
    /// Reduce Transparency is on: glass is solid.
    pub solid: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    pub look: Look,
    /// Body text's size over its default (Dynamic Type).
    pub text_scale: f32,
    /// The size of each kind of text.
    pub text_sizes: [f32; TextKind::ALL.len()],
    pub reduced_motion: bool,
    /// Top, right, bottom, left.
    pub safe_area: [f32; 4],
    pub preferences: Preferences,
}

impl Facts {
    pub fn read(view: &UIView) -> Facts {
        let traits = view.traitCollection();
        let edges = view.safeAreaInsets();
        let body = 17.0;
        // SAFETY: reading traits on the main thread.
        let (style, contrast, weight, gamut) =
            unsafe { (traits.userInterfaceStyle(), traits.accessibilityContrast(), traits.legibilityWeight(), traits.displayGamut()) };
        let scaled = UIFontMetrics::defaultMetrics().scaledValueForValue_compatibleWithTraitCollection(body, Some(&traits));
        let mut preferences = Preferences::default();
        preferences.bold_text = weight == UILegibilityWeight::Bold;
        preferences.differentiate_without_color = UIAccessibilityShouldDifferentiateWithoutColor();
        // Deprecated since iOS 26.1 for a function of the same meaning that
        // 26.0, which this runs on, does not have.
        preferences.button_shapes = UIAccessibilityButtonShapesEnabled();
        preferences.switch_labels = UIAccessibilityIsOnOffSwitchLabelsEnabled();
        preferences.inverted_colors = UIAccessibilityIsInvertColorsEnabled();
        preferences.cross_fades = UIAccessibilityPrefersCrossFadeTransitions();
        preferences.save_power = saves_power(view);
        preferences.right_to_left = view.effectiveUserInterfaceLayoutDirection() == UIUserInterfaceLayoutDirection::RightToLeft;
        preferences.wide_gamut = gamut == UIDisplayGamut::P3;
        // The language of the app's own strings, which is the first of the
        // person's that it has.
        preferences.language = NSBundle::mainBundle().preferredLocalizations().firstObject().map(|tag| tag.to_string()).unwrap_or_default();
        Facts {
            look: Look {
                dark: style == UIUserInterfaceStyle::Dark,
                contrast: contrast == UIAccessibilityContrast::High,
                solid: UIAccessibilityIsReduceTransparencyEnabled(),
            },
            text_scale: (scaled / body) as f32,
            text_sizes: TextKind::ALL.map(|kind| {
                let font = UIFont::preferredFontForTextStyle_compatibleWithTraitCollection(style_of(kind), Some(&traits));
                // SAFETY: reading a font's size.
                unsafe { font.pointSize() as f32 }
            }),
            reduced_motion: UIAccessibilityIsReduceMotionEnabled(),
            safe_area: [edges.top as f32, edges.right as f32, edges.bottom as f32, edges.left as f32],
            preferences,
        }
    }

    /// Hand them to the `Ui`, which rebuilds only what reads a changed one.
    pub fn tell(&self, ui: &mut Ui) {
        ui.set_safe_area(self.safe_area);
        ui.set_text_scale(self.text_scale);
        ui.set_text_sizes(self.text_sizes);
        ui.set_reduced_motion(self.reduced_motion);
        ui.set_reduced_transparency(self.look.solid);
        ui.set_increased_contrast(self.look.contrast);
        ui.set_preferences(self.preferences.clone());
    }
}

/// Low Power Mode, a phone too hot to go on like this, or the system asking
/// for less in general (iOS 27).
fn saves_power(view: &UIView) -> bool {
    let process = NSProcessInfo::processInfo();
    let hot = process.thermalState();
    if process.isLowPowerModeEnabled() || hot == NSProcessInfoThermalState::Serious || hot == NSProcessInfoThermalState::Critical {
        return true;
    }
    let traits = view.traitCollection();
    // SAFETY: a boolean property of UITraitCollection since iOS 27, asked
    // for only where it is.
    unsafe {
        let has: bool = msg_send![&*traits, respondsToSelector: sel!(systemPrefersReducedResourceUsage)];
        has && msg_send![&*traits, systemPrefersReducedResourceUsage]
    }
}

/// The trait behind the last of those, where the system has it.
pub(crate) fn resource_trait() -> Option<&'static AnyClass> {
    AnyClass::get(c"UITraitSystemPrefersReducedResourceUsage")
}
