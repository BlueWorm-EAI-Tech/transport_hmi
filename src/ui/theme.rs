use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

pub const MIN_WINDOW_SIZE: egui::Vec2 = egui::vec2(640.0, 720.0);

pub const BACKGROUND: Color32 = Color32::from_rgb(18, 26, 35);
pub const PANEL: Color32 = Color32::from_rgb(27, 38, 51);
pub const BORDER: Color32 = Color32::from_rgb(55, 72, 90);
pub const TEXT: Color32 = Color32::from_rgb(232, 238, 245);
pub const MUTED: Color32 = Color32::from_rgb(178, 190, 205);
pub const ACCENT: Color32 = Color32::from_rgb(100, 196, 164);
pub const WARNING: Color32 = Color32::from_rgb(255, 204, 117);
pub const ERROR: Color32 = Color32::from_rgb(255, 112, 124);
pub const STOP: Color32 = Color32::from_rgb(165, 39, 52);

pub fn configure(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "hmi-cjk".into(),
        FontData::from_static(include_bytes!("../../assets/NotoSansSC-Subset.otf")).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "hmi-cjk".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("hmi-cjk".into());
    fonts.families.insert(
        FontFamily::Name("hmi-icons".into()),
        vec!["emoji-icon-font".into()],
    );
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);

    let mut style = egui::Style {
        visuals: egui::Visuals::dark(),
        text_styles: [
            (TextStyle::Heading, FontId::proportional(26.0)),
            (TextStyle::Body, FontId::proportional(20.0)),
            (TextStyle::Button, FontId::proportional(20.0)),
            (TextStyle::Small, FontId::proportional(16.0)),
            (TextStyle::Monospace, FontId::monospace(16.0)),
        ]
        .into(),
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(12.0, 12.0);
    style.spacing.button_padding = egui::vec2(12.0, 12.0);
    style.spacing.interact_size = egui::vec2(112.0, 56.0);
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.weak_text_color = Some(MUTED);
    style.visuals.panel_fill = BACKGROUND;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = BACKGROUND;
    style.visuals.widgets.inactive.bg_fill = PANEL;
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(40, 59, 76);
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(39, 102, 96);
    style.visuals.selection.bg_fill = Color32::from_rgb(39, 102, 96);
    style.visuals.warn_fg_color = WARNING;
    style.visuals.error_fg_color = ERROR;
    ctx.set_global_style(style);
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(8)
        .inner_margin(16)
}
