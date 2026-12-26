//! Haptics: one generator of each kind, kept, so the second tap does not
//! wait for the Taptic Engine to start.

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_ui_kit::{
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator, UINotificationFeedbackType, UISelectionFeedbackGenerator,
    UIView,
};
use secant::Haptic;

#[derive(Default)]
pub(crate) struct Haptics {
    selection: Option<Retained<UISelectionFeedbackGenerator>>,
    notification: Option<Retained<UINotificationFeedbackGenerator>>,
    impact: [Option<Retained<UIImpactFeedbackGenerator>>; 4],
}

impl Haptics {
    pub fn play(&mut self, haptic: Haptic, view: &UIView) {
        let mtm = view.mtm();
        let (slot, style) = match haptic {
            Haptic::Light => (0, UIImpactFeedbackStyle::Light),
            Haptic::Medium => (1, UIImpactFeedbackStyle::Medium),
            Haptic::Rigid => (2, UIImpactFeedbackStyle::Rigid),
            Haptic::Soft => (3, UIImpactFeedbackStyle::Soft),
            Haptic::Selection => {
                let generator = self.selection.get_or_insert_with(|| UISelectionFeedbackGenerator::new(mtm));
                generator.selectionChanged();
                return generator.prepare();
            }
            Haptic::Success | Haptic::Warning | Haptic::Error => {
                let kind = match haptic {
                    Haptic::Success => UINotificationFeedbackType::Success,
                    Haptic::Warning => UINotificationFeedbackType::Warning,
                    _ => UINotificationFeedbackType::Error,
                };
                return self.notification.get_or_insert_with(|| UINotificationFeedbackGenerator::new(mtm)).notificationOccurred(kind);
            }
        };
        let generator = self.impact[slot].get_or_insert_with(|| UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(style, view));
        generator.impactOccurred();
        // The next one, if it comes soon (a drag over detents), is on time.
        generator.prepare();
    }
}
