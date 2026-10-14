use eframe::egui::{self, RichText, Ui};

use super::{
    HmiApp,
    button::{Button, Tone},
    theme,
};
use crate::{
    model::{LinkState, Snapshot},
    network::ListenerConfig,
};

#[derive(Default)]
pub(super) struct Settings {
    pub open: bool,
    ip: String,
    port: String,
    peer: String,
    error: Option<String>,
    message: Option<String>,
}

enum Action {
    Save,
    Zoom(f32),
    Close,
}

impl Settings {
    fn form(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        starting: bool,
        zoom_limit: f32,
    ) -> Option<Action> {
        let stopped = matches!(snapshot.link, LinkState::Stopped);
        let editable = stopped && !starting;
        let mut action = None;
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(RichText::new("机器人主动连接本机, 请填写本机监听 IP 和端口.").small());
        ui.add_enabled_ui(editable, |ui| {
            ui.label("监听 IPv4 / 端口");
            let ip_width = (ui.available_width() - 132.0).max(160.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ip_width, 56.0],
                    egui::TextEdit::singleline(&mut self.ip).hint_text("0.0.0.0"),
                );
                ui.add_sized(
                    [120.0, 56.0],
                    egui::TextEdit::singleline(&mut self.port).hint_text("9099"),
                );
            });
            ui.label("允许机器人 IP (留空允许任意来源)");
            ui.add_sized(
                [ui.available_width(), 56.0],
                egui::TextEdit::singleline(&mut self.peer),
            );
        });
        if starting {
            ui.label(
                RichText::new("正在启动服务, 请等待通信线程反馈.")
                    .small()
                    .color(theme::WARNING),
            );
        } else if !stopped {
            ui.label(
                RichText::new("服务运行中, 停止服务后才能修改网络配置.")
                    .small()
                    .color(theme::WARNING),
            );
        }
        ui.label(
            RichText::new("来源 IP 不是身份认证, 仅在可信隔离局域网使用.")
                .small()
                .color(theme::WARNING),
        );
        ui.separator();
        let mut scale = ui.ctx().zoom_factor().clamp(0.75, zoom_limit);
        let label = ui.label("全局界面缩放");
        ui.scope(|ui| {
            let width = (ui.available_width() - 96.0).max(160.0);
            let style = ui.style_mut();
            style.spacing.slider_width = width;
            style.spacing.slider_rail_height = 8.0;
            style.spacing.interact_size.y = 56.0;
            style.visuals.selection.bg_fill = theme::ACCENT;
            style.visuals.widgets.inactive.bg_fill = theme::BORDER;
            style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(4);
            style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(2.0, theme::ACCENT);
            style.visuals.widgets.hovered.bg_fill = theme::TEXT;
            style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(2.0, theme::ACCENT);
            style.visuals.widgets.active.bg_fill = theme::ACCENT;
            style.visuals.widgets.active.fg_stroke = egui::Stroke::new(2.0, theme::TEXT);
            ui.horizontal(|ui| {
                let response = ui
                    .add(
                        egui::Slider::new(&mut scale, 0.75..=zoom_limit)
                            .handle_shape(egui::style::HandleShape::Circle)
                            .trailing_fill(true)
                            .show_value(false)
                            .fixed_decimals(2),
                    )
                    .labelled_by(label.id);
                if response.changed() {
                    action = Some(Action::Zoom(scale));
                }
                ui.label(
                    RichText::new(format!("{:.0}%", scale * 100.0))
                        .strong()
                        .color(theme::ACCENT),
                );
            });
        });
        ui.label(
            RichText::new(format!(
                "当前主窗口允许最大缩放: {zoom_limit:.2}. 不改变窗口尺寸."
            ))
            .small(),
        );
        if ui.add(Button::new("恢复默认比例")).clicked() {
            action = Some(Action::Zoom(1.0_f32.min(zoom_limit)));
        }
        ui.label(
            RichText::new("缩放即时生效; 网络配置仅保存于本次运行, 关闭不保存草稿.")
                .small()
                .color(theme::MUTED),
        );
        if let Some(error) = self.error.as_deref().or(snapshot.notice.as_deref()) {
            ui.label(RichText::new(error).small().color(theme::ERROR));
        } else if let Some(message) = &self.message {
            ui.label(RichText::new(message).small().color(theme::ACCENT));
        }
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(editable, Button::new("保存配置").tone(Tone::Primary))
                .clicked()
            {
                action = Some(Action::Save);
            }
            if ui.add(Button::new("关闭")).clicked() {
                action = Some(Action::Close);
            }
        });
        ui.label(
            RichText::new("关闭设置后, 使用顶部居中的按钮启动或断开连接.")
                .small()
                .color(theme::MUTED),
        );
        action
    }
}

impl HmiApp {
    pub(super) fn open_settings(&mut self) {
        self.cancel_confirmation();
        let (ip, port) = self
            .listen
            .rsplit_once(':')
            .expect("saved listener has a port");
        self.settings.ip = ip.into();
        self.settings.port = port.into();
        self.settings.peer = self.peer.clone();
        self.settings.error = None;
        self.settings.message = None;
        self.settings.open = true;
    }

    pub(super) fn settings_popup(
        &mut self,
        ctx: &egui::Context,
        bounds: egui::Rect,
        zoom_limit: f32,
    ) {
        if !self.settings.open {
            return;
        }
        let snapshot = self.bridge.snapshot();
        let mut open = self.settings.open;
        let result = egui::Window::new("设置")
            .id(egui::Id::new("hmi-settings"))
            .open(&mut open)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .stroke(egui::Stroke::new(2.0, theme::ACCENT)),
            )
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(bounds.center())
            .constrain_to(bounds)
            .fixed_size(egui::vec2(
                bounds.width().min(560.0),
                bounds.height().min(560.0),
            ))
            .resizable(false)
            .collapsible(false)
            .fade_in(false)
            .fade_out(false)
            .vscroll(true)
            .show(ctx, |ui| {
                self.settings
                    .form(ui, &snapshot, self.start_marker.is_some(), zoom_limit)
            });
        self.settings.open = open;
        let Some(action) = result.and_then(|result| result.inner.flatten()) else {
            return;
        };
        match action {
            Action::Close => self.settings.open = false,
            Action::Zoom(scale) => ctx.set_zoom_factor(scale),
            Action::Save => self.save_settings(),
        }
    }

    fn save_settings(&mut self) {
        let snapshot = self.bridge.snapshot();
        if !matches!(snapshot.link, LinkState::Stopped) || self.start_marker.is_some() {
            self.settings.error = Some("服务状态已变化, 网络配置未保存. 请先停止服务.".into());
            return;
        }
        let address = format!("{}:{}", self.settings.ip.trim(), self.settings.port.trim());
        let config = match ListenerConfig::parse(&address, &self.settings.peer) {
            Ok(config) => config,
            Err(error) => {
                self.settings.error = Some(error);
                return;
            }
        };
        let address = config.bind.to_string();
        let peer = config
            .expected_peer
            .map(|ip| ip.to_string())
            .unwrap_or_default();
        self.listen = address;
        self.peer = peer;
        self.settings.error = None;
        self.settings.message = Some("网络配置已保存, 请关闭设置后在顶部启动连接.".into());
    }
}
