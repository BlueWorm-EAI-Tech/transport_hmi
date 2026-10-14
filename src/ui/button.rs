use eframe::egui::{
    self, Color32, IntoAtoms, Response, Shape, Stroke, Ui, Widget,
    epaint::{Mesh, Shadow},
    text::{LayoutJob, TextFormat},
};

const TEXT: Color32 = Color32::from_rgb(244, 246, 251);
const FOCUS: Color32 = Color32::from_rgb(110, 168, 254);
const RADIUS: u8 = 12;

#[derive(Clone, Copy, Default)]
pub enum Tone {
    #[default]
    Neutral,
    Primary,
    Danger,
}

pub struct Button<'a> {
    native: egui::Button<'a>,
    tone: Tone,
    selected: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: impl IntoAtoms<'a>) -> Self {
        Self {
            native: egui::Button::new(label),
            tone: Tone::Neutral,
            selected: false,
        }
    }

    pub fn wrap(mut self) -> Self {
        self.native = self.native.wrap();
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self.native = self.native.selected(selected);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        ui.scope(|ui| {
            let style = ui.style_mut();
            style.visuals.override_text_color = Some(TEXT);
            for visuals in [
                &mut style.visuals.widgets.noninteractive,
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                visuals.expansion = 0.0;
                visuals.bg_stroke = Stroke::NONE;
            }
            let background = ui.painter().add(Shape::Noop);
            let first_text_shape = ui.ctx().graphics(|graphics| {
                graphics
                    .get(ui.layer_id())
                    .expect("button paint layer exists")
                    .next_idx()
            });
            let response = ui.add(
                self.native
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(RADIUS),
            );
            let last_text_shape = ui.ctx().graphics(|graphics| {
                graphics
                    .get(ui.layer_id())
                    .expect("button paint layer exists")
                    .next_idx()
            });
            let enabled = ui.is_enabled();
            let pressed = enabled && (response.is_pointer_button_down_on() || response.clicked());
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("button-hover"),
                enabled && response.hovered() && !pressed,
                0.18,
            );
            let lift = if pressed || !enabled {
                0.0
            } else {
                -2.0 * hover
            };
            let offset = egui::vec2(0.0, lift);
            ui.ctx().graphics_mut(|graphics| {
                let list = graphics.entry(ui.layer_id());
                for index in first_text_shape.0..last_text_shape.0 {
                    list.mutate_shape(egui::layers::ShapeIdx(index), |shape| {
                        if let Shape::Text(text) = &mut shape.shape {
                            // AtomLayout 按左上角放置, 居中 Galley 的原点却在文本中心.
                            text.pos -= text.galley.rect.min.to_vec2();
                        }
                        shape
                            .shape
                            .transform(egui::emath::TSTransform::from_translation(offset));
                    });
                }
            });
            let tone = if self.selected {
                Tone::Primary
            } else {
                self.tone
            };
            let rect = response.rect.translate(offset);
            if ui.is_rect_visible(response.rect) {
                let state = PaintState {
                    tone,
                    hover,
                    pressed,
                    enabled,
                    selected: self.selected,
                    focused: response.has_focus(),
                };
                ui.painter().set(
                    background,
                    paint_background(rect, &state, ui.pixels_per_point()),
                );
            }
            if enabled && response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            response
        })
        .inner
    }
}

pub fn command_label(command: crate::protocol::Command, width: f32) -> LayoutJob {
    let mut label = LayoutJob {
        halign: egui::Align::Center,
        wrap: egui::text::TextWrapping {
            max_width: width,
            ..Default::default()
        },
        ..Default::default()
    };
    label.append(
        &format!("0x{:02X}\n", command.code()),
        0.0,
        TextFormat {
            font_id: egui::FontId::monospace(22.0),
            color: TEXT,
            line_height: Some(27.0),
            extra_letter_spacing: 0.44,
            ..Default::default()
        },
    );
    label.append(
        command.name(),
        0.0,
        TextFormat {
            font_id: egui::FontId::proportional(16.0),
            color: TEXT.gamma_multiply(0.68),
            line_height: Some(20.0),
            extra_letter_spacing: 0.4,
            ..Default::default()
        },
    );
    label
}

struct PaintState {
    tone: Tone,
    hover: f32,
    pressed: bool,
    enabled: bool,
    selected: bool,
    focused: bool,
}

fn paint_background(rect: egui::Rect, state: &PaintState, pixels_per_point: f32) -> Shape {
    let (mut top, mut bottom) = match state.tone {
        Tone::Neutral => (Color32::from_rgb(59, 66, 82), Color32::from_rgb(38, 44, 56)),
        Tone::Primary => (
            Color32::from_rgb(52, 124, 116),
            Color32::from_rgb(34, 83, 79),
        ),
        Tone::Danger => (
            super::theme::STOP.lerp_to_gamma(Color32::WHITE, 0.08),
            super::theme::STOP.lerp_to_gamma(Color32::BLACK, 0.25),
        ),
    };
    let brightness = if state.pressed { 0.06 } else { 0.0 };
    top = top.lerp_to_gamma(Color32::BLACK, brightness);
    bottom = bottom.lerp_to_gamma(Color32::BLACK, brightness);
    let mut shapes = Vec::with_capacity(5);
    if state.enabled {
        let (offset, blur, inset, alpha) = if state.pressed {
            (4, 10, 4.0, 102)
        } else if state.hover > 0.5 {
            (14, 28, 8.0, 128)
        } else {
            (8, 20, 6.0, 115)
        };
        shapes.push(
            Shadow {
                offset: [0, offset],
                blur,
                spread: 0,
                color: Color32::from_black_alpha(alpha),
            }
            .as_shape(rect.shrink(inset), RADIUS.saturating_sub(4))
            .into(),
        );
        shapes.push(
            Shadow {
                offset: [0, 1],
                blur: 2,
                spread: 0,
                color: Color32::from_black_alpha(77),
            }
            .as_shape(rect, RADIUS)
            .into(),
        );
    }
    shapes.push(Shape::mesh(rounded_gradient(
        rect,
        top,
        bottom,
        pixels_per_point,
    )));
    if state.selected {
        shapes.push(Shape::rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0, super::theme::ACCENT),
            egui::StrokeKind::Inside,
        ));
    }
    if state.enabled && state.focused {
        shapes.push(Shape::rect_stroke(
            rect.expand(2.0),
            RADIUS + 2,
            Stroke::new(2.0, FOCUS),
            egui::StrokeKind::Outside,
        ));
    }
    Shape::Vec(shapes)
}

fn rounded_gradient(
    rect: egui::Rect,
    top: Color32,
    bottom: Color32,
    pixels_per_point: f32,
) -> Mesh {
    let feather = 0.5 / pixels_per_point.max(0.1);
    let inner = outline(rect.shrink(feather), (f32::from(RADIUS) - feather).max(0.0));
    let outer = outline(rect.expand(feather), f32::from(RADIUS) + feather);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), top.lerp_to_gamma(bottom, 0.5));
    for (&point, &edge) in inner.iter().zip(&outer) {
        let ratio = ((point.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        mesh.colored_vertex(point, top.lerp_to_gamma(bottom, ratio));
        mesh.colored_vertex(edge, Color32::TRANSPARENT);
    }
    let count = u32::try_from(inner.len()).expect("rounded button outline fits u32");
    for index in 0..count {
        let next = (index + 1) % count;
        let point = 1 + 2 * index;
        let next_point = 1 + 2 * next;
        mesh.add_triangle(0, point, next_point);
        mesh.add_triangle(point, point + 1, next_point);
        mesh.add_triangle(point + 1, next_point + 1, next_point);
    }
    mesh
}

fn outline(rect: egui::Rect, radius: f32) -> Vec<egui::Pos2> {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut points = Vec::with_capacity(36);
    for (center, start) in [
        (
            egui::pos2(rect.left() + radius, rect.top() + radius),
            std::f32::consts::PI,
        ),
        (
            egui::pos2(rect.right() - radius, rect.top() + radius),
            1.5 * std::f32::consts::PI,
        ),
        (
            egui::pos2(rect.right() - radius, rect.bottom() - radius),
            0.0,
        ),
        (
            egui::pos2(rect.left() + radius, rect.bottom() - radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ] {
        for step in 0..=8u8 {
            let angle = start + f32::from(step) / 8.0 * std::f32::consts::FRAC_PI_2;
            points.push(center + egui::vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    points
}
