//! The APT panel's registration point for the asset viewer's framework (round AV-CORE builds the framework: the
//! asset-type dispatch, the panel tabs, the Compare toggle, `bfbc2 assetview --panel --json`). The framework holds
//! panels as [`ViewerPanel`]s; when both rounds are merged it registers this one with a single line
//! (`panels.push(Box::new(AptPanel::default()))`, or by adapting [`ViewerPanel`] to its own trait), nothing else.

use bc2_menu::common::Members;
use eframe::egui;

use super::AptPanel;
use crate::theme::Palette;

/// A panel of the asset viewer, as the APT panel offers itself.
pub trait ViewerPanel {
    /// The panel's id (`--panel <id>`).
    fn id(&self) -> &'static str;
    /// The panel's title.
    fn title(&self) -> &'static str;
    /// Whether it shows this asset: the bundle entry's type and name.
    fn accepts(&self, type_name: &str, name: &str) -> bool;
    /// Open an asset from a resource's members (a BIGF archive's files).
    fn open_members(&mut self, label: &str, members: &Members);
    /// Open the asset to compare with (Compare's second side), by name as `bfbc2 aptview` names one.
    fn open_compare(&mut self, spec: &str);
    /// Draw the panel.
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette);
    /// The panel's data as JSON (the headless dump).
    fn json(&self) -> serde_json::Value;
}

/// The asset types the APT panel shows: `SwfMovie` entries, `.res` movie archives, `.apt` files.
#[must_use]
pub fn accepts(type_name: &str, name: &str) -> bool {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    type_name.eq_ignore_ascii_case("SwfMovie")
        || ext.eq_ignore_ascii_case("apt")
        || (type_name.is_empty() && ext.eq_ignore_ascii_case("res"))
}

impl ViewerPanel for AptPanel {
    fn id(&self) -> &'static str {
        "apt"
    }
    fn title(&self) -> &'static str {
        "Menus & HUD (APT)"
    }
    fn accepts(&self, type_name: &str, name: &str) -> bool {
        accepts(type_name, name)
    }
    fn open_members(&mut self, label: &str, members: &Members) {
        Self::open_members(self, label, members);
    }
    fn open_compare(&mut self, spec: &str) {
        self.open_other(spec);
    }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        Self::ui(self, ui, p);
    }
    fn json(&self) -> serde_json::Value {
        Self::json(self)
    }
}
