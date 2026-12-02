mod button;
mod panels;
mod settings;
mod theme;

pub(super) use theme::MIN_WINDOW_SIZE;

use std::{io, time::Duration};

use eframe::egui::{self, RichText, Ui};

use crate::{
    model::{LinkState, Snapshot},
    network::{Bridge, Control, ListenerConfig},
    protocol::Command,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Controls,
    Records,
    Logs,
}

#[derive(Clone, Copy)]
struct Confirmation {
    command: Command,
    session_id: u64,
}

pub struct HmiApp {
    bridge: Bridge,
    listen: String,
    peer: String,
    tab: Tab,
    confirmation: Option<Confirmation>,
    stop_service: bool,
    exit_requested: bool,
    allow_exit: bool,
    error: Option<String>,
    settings: settings::Settings,
    start_marker: Option<Duration>,
}

impl HmiApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> io::Result<Self> {
        theme::configure(&cc.egui_ctx);
        Ok(Self {
            bridge: Bridge::new()?,
            listen: "0.0.0.0:9099".into(),
            peer: "192.168.254.10".into(),
            tab: Tab::Controls,
            confirmation: None,
            stop_service: false,
            exit_requested: false,
            allow_exit: false,
            error: None,
            settings: settings::Settings::default(),
            start_marker: None,
        })
    }

    fn submit(&mut self, control: Control) {
        self.error = self.bridge.submit(control).err();
    }

    fn toggle_connection(&mut self) {
        let snapshot = self.bridge.snapshot();
        if self.start_marker.is_some() {
            return;
        }
        self.cancel_confirmation();
        if matches!(snapshot.link, LinkState::Stopped) {
            match ListenerConfig::parse(&self.listen, &self.peer) {
                Ok(config) => {
                    let marker = snapshot
                        .logs
                        .back()
                        .map(|entry| entry.elapsed)
                        .unwrap_or_default();
                    match self.bridge.submit(Control::StartListener(config)) {
                        Ok(()) => {
                            self.start_marker = Some(marker);
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                Err(error) => self.error = Some(error),
            }
        } else {
            self.settings.open = false;
            self.stop_service = true;
        }
    }

    fn choose(&mut self, command: Command, snapshot: &Snapshot) {
        let Some(session_id) = snapshot.session_id() else {
            return;
        };
        self.cancel_confirmation();
        self.settings.open = false;
        if matches!(command, Command::Pause | Command::Stop) {
            self.send_command(Confirmation {
                command,
                session_id,
            });
        } else {
            self.confirmation = Some(Confirmation {
                command,
                session_id,
            });
            self.tab = Tab::Controls;
        }
    }

    fn send_command(&mut self, confirmation: Confirmation) {
        let latest = self.bridge.snapshot();
        if latest.session_id() != Some(confirmation.session_id) {
            self.error = Some("连接已变化, 请求未提交, 请重新确认".into());
        } else if let Some(reason) = latest.disabled_reason(confirmation.command) {
            self.error = Some(format!("请求未提交: {reason}"));
        } else {
            self.submit(Control::Send {
                session_id: confirmation.session_id,
                command: confirmation.command,
            });
        }
    }

    fn cancel_confirmation(&mut self) {
        self.confirmation = None;
        self.stop_service = false;
        self.exit_requested = false;
    }

    fn confirmation_card(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        if !self.exit_requested && !self.stop_service && self.confirmation.is_none() {
            return;
        }
        theme::card().show(ui, |ui| {
            if self.exit_requested || self.stop_service {
                ui.heading(if self.exit_requested {
                    "确认退出应用?"
                } else {
                    "确认断开服务?"
                });
                ui.label("此操作将关闭 TCP 连接, 不会发送硬件急停或保证设备失能.");
                ui.label(RichText::new("当前动作结果可能无法确认.").color(theme::WARNING));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            button::Button::new(if self.exit_requested {
                                "确认退出"
                            } else {
                                "确认断开"
                            })
                            .tone(button::Tone::Danger),
                        )
                        .clicked()
                    {
                        if self.exit_requested {
                            self.allow_exit = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            self.submit(Control::StopListener);
                        }
                        self.cancel_confirmation();
                    }
                    if ui.add(button::Button::new("取消")).clicked() {
                        self.cancel_confirmation();
                    }
                });
            } else if let Some(confirmation) = self.confirmation {
                ui.heading(format!("确认发送: {}?", confirmation.command.name()));
                ui.label(confirmation.command.description());
                if let LinkState::Connected { peer, .. } = snapshot.link {
                    ui.label(format!("目标机器人: {peer}"));
                }
                ui.label(format!(
                    "CMD=0x{:02X} | 阶段: {} (本端推断)",
                    confirmation.command.code(),
                    snapshot.phase.name()
                ));
                let allowed = snapshot.session_id() == Some(confirmation.session_id)
                    && snapshot.can_send(confirmation.command);
                if !allowed {
                    ui.label(
                        RichText::new("发送条件已改变, 请取消后重新选择.").color(theme::WARNING),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            allowed,
                            button::Button::new("确认发送").tone(button::Tone::Primary),
                        )
                        .clicked()
                    {
                        self.send_command(confirmation);
                        self.confirmation = None;
                    }
                    if ui.add(button::Button::new("取消")).clicked() {
                        self.cancel_confirmation();
                    }
                });
            }
        });
    }

    fn navigation(&mut self, ui: &mut Ui) {
        let tabs = [
            (Tab::Controls, "作业控制"),
            (Tab::Records, "执行记录"),
            (Tab::Logs, "通信日志"),
        ];
        let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
        ui.horizontal(|ui| {
            for (tab, label) in tabs {
                if ui
                    .add_sized(
                        [width, 56.0],
                        button::Button::new(label).selected(self.tab == tab),
                    )
                    .clicked()
                {
                    self.cancel_confirmation();
                    self.tab = tab;
                }
            }
        });
    }

    fn content(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        if self.exit_requested || self.stop_service || self.confirmation.is_some() {
            self.confirmation_card(ui, snapshot);
            return;
        }
        let error = self.error.as_deref().or(snapshot.notice.as_deref());
        if self.tab == Tab::Controls {
            if let Some(command) = panels::task_control(ui, snapshot, error) {
                self.choose(command, snapshot);
            }
            return;
        }
        if let Some(error) = error {
            ui.label(RichText::new(error).small().color(theme::ERROR));
        }
        match self.tab {
            Tab::Records => {
                egui::ScrollArea::vertical()
                    .id_salt("records")
                    .show(ui, |ui| {
                        panels::records(ui, snapshot);
                    });
            }
            Tab::Logs => panels::logs(ui, snapshot),
            Tab::Controls => unreachable!("controls rendered above"),
        }
    }
}

impl eframe::App for HmiApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(250));
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(
            theme::MIN_WINDOW_SIZE / ctx.zoom_factor(),
        ));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let native_size = ui.max_rect().size() * ui.ctx().zoom_factor();
        let zoom_limit = panels::zoom_limit(native_size);
        let zoom = ui.ctx().zoom_factor();
        if !(0.75..=zoom_limit).contains(&zoom) {
            ui.ctx().set_zoom_factor(zoom.clamp(0.75, zoom_limit));
        }
        let snapshot = self.bridge.snapshot();
        if let Some(marker) = self.start_marker
            && (self.bridge.is_closed()
                || !matches!(snapshot.link, LinkState::Stopped)
                || snapshot
                    .logs
                    .back()
                    .is_some_and(|entry| entry.elapsed != marker))
        {
            self.start_marker = None;
        }
        if self.bridge.is_closed() {
            self.error = Some("通信线程已退出, 请重启应用".into());
        }
        if self
            .confirmation
            .is_some_and(|confirmation| snapshot.session_id() != Some(confirmation.session_id))
        {
            self.confirmation = None;
            self.error = Some("连接已变化, 已取消待确认操作".into());
        }
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            if self.settings.open {
                self.settings.open = false;
            } else {
                self.cancel_confirmation();
            }
        }
        if !self.allow_exit
            && ui.input(|input| input.viewport().close_requested())
            && !matches!(snapshot.link, LinkState::Stopped)
        {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirmation = None;
            self.stop_service = false;
            self.exit_requested = true;
            self.settings.open = false;
        }
        let footer = egui::Panel::bottom("safety-controls")
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(16))
            .show(ui, |ui| panels::safety_controls(ui, &snapshot))
            .inner;
        if let Some(command) = footer {
            self.choose(command, &snapshot);
        }
        let popup_bounds = ui.available_rect_before_wrap().shrink(8.0);
        let wide = ui.available_width() >= 1100.0;
        egui::Panel::bottom("page-navigation")
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                ui.add_enabled_ui(footer.is_none() && !self.settings.open, |ui| {
                    self.navigation(ui)
                });
            });
        let header = egui::Panel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 8)),
            )
            .show(ui, |ui| {
                panels::header(
                    ui,
                    &snapshot,
                    self.start_marker.is_some(),
                    footer.is_none() && !self.settings.open && !self.bridge.is_closed(),
                )
            })
            .inner;
        if header.connection {
            self.toggle_connection();
        }
        if header.settings && footer.is_none() {
            if self.settings.open {
                self.settings.open = false;
            } else {
                self.open_settings();
            }
        }
        if wide {
            egui::Panel::left("connection")
                .exact_size(320.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(theme::BACKGROUND).inner_margin(16))
                .show(ui, |ui| {
                    panels::connection_info(ui, &snapshot, &self.listen, &self.peer, false);
                });
        } else {
            egui::Panel::top("connection-summary")
                .frame(
                    egui::Frame::new()
                        .fill(theme::BACKGROUND)
                        .inner_margin(egui::Margin::symmetric(16, 4)),
                )
                .show(ui, |ui| {
                    panels::connection_info(ui, &snapshot, &self.listen, &self.peer, true);
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BACKGROUND).inner_margin(16))
            .show(ui, |ui| {
                ui.add_enabled_ui(footer.is_none() && !self.settings.open, |ui| {
                    self.content(ui, &snapshot)
                });
            });
        let ctx = ui.ctx().clone();
        self.settings_popup(&ctx, popup_bounds, zoom_limit);
    }
}
