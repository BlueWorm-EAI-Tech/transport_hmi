use eframe::egui::{self, RichText, Ui};

use super::{
    button::{self, Button, Tone},
    theme,
};
use crate::{
    model::{CommandProgress, CommandStage, LinkState, LogKind, Snapshot},
    protocol::{Command, RECEIVE_TIMEOUT, status_name},
};

#[derive(Default)]
pub(super) struct HeaderAction {
    pub settings: bool,
    pub connection: bool,
}

pub fn header(
    ui: &mut Ui,
    snapshot: &Snapshot,
    busy: bool,
    connection_enabled: bool,
) -> HeaderAction {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::hover());
    let connection_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(176.0, 56.0));
    let title_rect = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(connection_rect.left() - 12.0, rect.bottom()),
    );
    let title = egui::Label::new(RichText::new("搬运机器人控制端").heading()).truncate();
    ui.place(title_rect, title)
        .on_hover_text("搬运机器人控制端");
    let (label, color) = if busy {
        ("正在启动", theme::WARNING)
    } else {
        match snapshot.link {
            LinkState::Stopped => ("启动连接", theme::ACCENT),
            LinkState::Listening(_) => ("停止监听", theme::WARNING),
            LinkState::Connected { .. } => ("断开连接", theme::WARNING),
        }
    };
    let connection = ui
        .add_enabled_ui(connection_enabled && !busy, |ui| {
            ui.place(
                connection_rect,
                Button::new(RichText::new(label).strong().color(color)),
            )
        })
        .inner
        .clicked();
    let settings_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 56.0, rect.top()),
        egui::vec2(56.0, 56.0),
    );
    let response = ui
        .place(
            settings_rect,
            Button::new(
                RichText::new("\u{2699}")
                    .family(egui::FontFamily::Name("hmi-icons".into()))
                    .size(28.0),
            ),
        )
        .on_hover_text("设置");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "设置")
    });
    HeaderAction {
        settings: response.clicked(),
        connection,
    }
}

pub fn connection_info(
    ui: &mut Ui,
    snapshot: &Snapshot,
    saved_listen: &str,
    peer: &str,
    compact: bool,
) {
    let address = match snapshot.link {
        LinkState::Stopped => saved_listen.to_owned(),
        LinkState::Listening(address)
        | LinkState::Connected {
            listen: address, ..
        } => address.to_string(),
    };
    let label = if matches!(snapshot.link, LinkState::Stopped) {
        "监听配置 (未启动)"
    } else {
        "当前监听"
    };
    let allowed = if peer.is_empty() {
        "任意来源 (未限制)"
    } else {
        peer
    };
    if compact {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(RichText::new(format!("{label}: {address} | 允许 IP: {allowed}")).small());
            let device = snapshot.heartbeat.as_ref().map_or_else(
                || "等待有效心跳".to_owned(),
                |beat| {
                    format!(
                        "{} | 心跳 {:.1}s | {}ms",
                        status_name(beat.state),
                        beat.received_at.elapsed().as_secs_f32(),
                        beat.rtt.as_millis()
                    )
                },
            );
            let robot = match snapshot.link {
                LinkState::Connected { peer, .. } => peer.to_string(),
                _ => "未连接".into(),
            };
            ui.label(RichText::new(format!("机器人: {robot} | {device}")).small());
            ui.label(
                RichText::new(format!("阶段 (本端推断): {}", snapshot.phase.name()))
                    .small()
                    .color(theme::MUTED),
            );
        });
    } else {
        ui.heading("连接信息");
        ui.label(RichText::new(label).small().color(theme::MUTED));
        ui.monospace(address);
        ui.label(RichText::new("允许机器人 IP").small().color(theme::MUTED));
        ui.monospace(allowed);
        if let LinkState::Connected { peer, .. } = snapshot.link {
            ui.label(RichText::new("实际连接地址").small().color(theme::MUTED));
            ui.monospace(peer.to_string());
        }
        ui.separator();
        status(ui, snapshot);
    }
}

fn status(ui: &mut Ui, snapshot: &Snapshot) {
    theme::card().show(ui, |ui| {
        ui.heading("设备反馈");
        if let Some(beat) = &snapshot.heartbeat {
            let age = beat.received_at.elapsed();
            let color = if age >= RECEIVE_TIMEOUT || beat.state == 0x45 {
                theme::ERROR
            } else {
                theme::ACCENT
            };
            ui.label(
                RichText::new(format!("{}  0x{:02X}", status_name(beat.state), beat.state))
                    .strong()
                    .color(color),
            );
            ui.label(format!("心跳新鲜度: {:.1}s", age.as_secs_f32()));
            ui.label(format!("心跳往返: {}ms", beat.rtt.as_millis()));
        } else {
            ui.label(RichText::new("等待有效心跳").color(theme::WARNING));
        }
        ui.separator();
        ui.label(RichText::new("作业阶段 (本端推断)").color(theme::MUTED));
        ui.label(snapshot.phase.name());
        if snapshot.paused {
            ui.label(RichText::new("已收到暂停反馈").color(theme::WARNING));
        }
        ui.label(
            RichText::new("阶段由本端命令反馈推断, 不是真实位置遥测.")
                .small()
                .color(theme::MUTED),
        );
    });
}

pub fn workflow(ui: &mut Ui, snapshot: &Snapshot, error: Option<&str>) -> Option<Command> {
    let (message, color) = if let Some(error) = error {
        (error, theme::ERROR)
    } else if snapshot.session_id().is_none() {
        ("启动服务并等待机器人连接后才能操作.", theme::WARNING)
    } else if !snapshot
        .heartbeat
        .as_ref()
        .is_some_and(|beat| beat.received_at.elapsed() < RECEIVE_TIMEOUT)
    {
        ("等待新鲜有效的心跳, 普通操作暂不可用.", theme::WARNING)
    } else if !snapshot.pending.is_empty() {
        ("等待当前请求反馈, 暂停和软件停止仍可使用.", theme::WARNING)
    } else {
        ("按现场条件逐步操作, 不自动推进作业.", theme::MUTED)
    };
    ui.add(egui::Label::new(RichText::new(message).small().color(color)).truncate())
        .on_hover_text(message);

    let note_height = ui.text_style_height(&egui::TextStyle::Small);
    let available = egui::vec2(
        ui.available_width(),
        (ui.available_height() - note_height - ui.spacing().item_spacing.y).max(0.0),
    );
    let Some(grid) = workflow_grid(ui, available) else {
        ui.label(
            RichText::new("空间不足以完整显示作业按钮. 请扩大窗口或降低界面缩放.")
                .color(theme::WARNING),
        );
        return None;
    };
    let mut selected = None;
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.y = grid.padding_y;
        for (commands, labels) in Command::WORKFLOW
            .chunks(grid.columns)
            .zip(grid.labels.chunks(grid.columns))
        {
            ui.horizontal(|ui| {
                for (&command, label) in commands.iter().zip(labels) {
                    let response = ui
                        .add_enabled_ui(snapshot.can_send(command), |ui| {
                            ui.add_sized(grid.button_size, Button::new(label.clone()).wrap())
                        })
                        .inner;
                    if response.clicked() {
                        selected = Some(command);
                    }
                }
            });
        }
    });
    ui.add(
        egui::Label::new(
            RichText::new("液压板需现场确认. 0x03 / 0x06 只发送通知.")
                .small()
                .color(theme::MUTED),
        )
        .truncate(),
    );
    selected
}

struct WorkflowGrid {
    columns: usize,
    button_size: egui::Vec2,
    padding_y: f32,
    labels: Vec<egui::text::LayoutJob>,
}

pub fn zoom_limit(ui: &Ui, native_size: egui::Vec2) -> f32 {
    let small = ui.text_style_height(&egui::TextStyle::Small);
    let fits = |scale: f32| {
        let size = native_size / scale;
        let wide = size.x >= 1100.0;
        let width = size.x - 32.0 - if wide { 320.0 } else { 0.0 };
        let header = 56.0 + 16.0 + 2.0;
        let navigation = 56.0 + 16.0 + 2.0;
        let safety =
            56.0 + 12.0 + small + 32.0 + 2.0 + if size.x - 32.0 < 600.0 { 68.0 } else { 0.0 };
        let summary = if wide { 0.0 } else { 3.0 * small + 18.0 };
        let notes = 2.0 * small + 2.0 * ui.spacing().item_spacing.y;
        let height = size.y - header - navigation - safety - summary - 32.0 - notes;
        workflow_grid(ui, egui::vec2(width, height.max(0.0))).is_some()
    };
    // 侧栏和列数切换使可用空间不连续, 按百分比逐档检查而非假设单调.
    (75..=160u8)
        .rev()
        .map(|percent| f32::from(percent) / 100.0)
        .find(|&scale| fits(scale))
        .unwrap_or(0.75)
}

fn workflow_grid(ui: &Ui, available: egui::Vec2) -> Option<WorkflowGrid> {
    let spacing = ui.spacing();
    let max_columns = if available.x >= 600.0 { 3u8 } else { 2u8 };
    let count = u8::try_from(Command::WORKFLOW.len()).expect("workflow fits in u8");
    for padding_y in [spacing.button_padding.y, 6.0, 4.0] {
        for columns in (2..=max_columns).rev() {
            let width = (available.x - spacing.item_spacing.x * f32::from(columns - 1))
                / f32::from(columns);
            let wrap_width = width - 2.0 * spacing.button_padding.x - 2.0;
            if wrap_width < 160.0 {
                continue;
            }
            let labels: Vec<_> = Command::WORKFLOW
                .iter()
                .map(|command| button::command_label(*command, wrap_width))
                .collect();
            let text_height = ui.fonts_mut(|fonts| {
                labels
                    .iter()
                    .map(|label| fonts.layout_job(label.clone()).size().y)
                    .fold(0.0_f32, f32::max)
            });
            let rows = f32::from(count.div_ceil(columns));
            let height = (text_height + 2.0 * padding_y + 2.0).ceil().max(56.0);
            if rows * height + (rows - 1.0) * spacing.item_spacing.y <= available.y {
                return Some(WorkflowGrid {
                    columns: usize::from(columns),
                    button_size: egui::vec2(
                        width,
                        height
                            .max(72.0)
                            .min((available.y - (rows - 1.0) * spacing.item_spacing.y) / rows),
                    ),
                    padding_y,
                    labels,
                });
            }
        }
    }
    None
}

pub fn safety_controls(ui: &mut Ui, snapshot: &Snapshot) -> Option<Command> {
    let mut selected = None;
    let width = ui.available_width();
    let narrow = width < 600.0;
    ui.horizontal(|ui| {
        let small_width = if narrow { (width - 12.0) / 2.0 } else { 152.0 };
        for command in [Command::Pause, Command::Resume] {
            if ui
                .add_enabled_ui(snapshot.can_send(command), |ui| {
                    ui.add_sized(
                        [small_width, 56.0],
                        Button::new(format!("{} 0x{:02X}", command.name(), command.code())),
                    )
                })
                .inner
                .clicked()
            {
                selected = Some(command);
            }
        }
        if !narrow && stop_button(ui, snapshot, (width - 328.0).max(200.0)) {
            selected = Some(Command::Stop);
        }
    });
    if narrow && stop_button(ui, snapshot, width) {
        selected = Some(Command::Stop);
    }
    ui.label(
        RichText::new("软件停止不代替硬件急停. 断线后不会自动恢复作业.")
            .small()
            .color(theme::WARNING),
    );
    selected
}

fn stop_button(ui: &mut Ui, snapshot: &Snapshot, width: f32) -> bool {
    ui.add_enabled_ui(snapshot.can_send(Command::Stop), |ui| {
        ui.add_sized(
            [width, 56.0],
            Button::new(RichText::new("软件停止 0x0D").strong()).tone(Tone::Danger),
        )
    })
    .inner
    .clicked()
}

pub fn records(ui: &mut Ui, snapshot: &Snapshot) {
    ui.heading("当前请求");
    if snapshot.pending.is_empty() {
        ui.label("暂无在途命令");
    }
    for progress in &snapshot.pending {
        progress_card(ui, progress);
    }
    ui.separator();
    ui.heading("执行记录");
    ui.label(
        RichText::new("保留最近 32 条结果; 动作结果仅依据协议反馈.")
            .small()
            .color(theme::MUTED),
    );
    if snapshot.history.is_empty() {
        ui.label("暂无执行记录");
    }
    for progress in &snapshot.history {
        progress_card(ui, progress);
    }
}

fn progress_card(ui: &mut Ui, progress: &CommandProgress) {
    theme::card().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(progress.command.name());
            ui.monospace(format!(
                "CMD={:02X} SEQ={}",
                progress.command.code(),
                progress.sequence
            ));
        });
        let color = match progress.stage {
            CommandStage::Succeeded(_) => theme::ACCENT,
            CommandStage::Failed(_) | CommandStage::Interrupted => theme::ERROR,
            _ => theme::WARNING,
        };
        ui.label(RichText::new(progress.stage.name()).color(color));
        if let CommandStage::Succeeded(state) | CommandStage::Failed(state) = progress.stage {
            ui.label(format!("STATE=0x{state:02X}: {}", status_name(state)));
        }
        ui.label(
            RichText::new(format!(
                "发送 {} 次 | 耗时 {:.1}s",
                progress.attempts,
                progress.elapsed().as_secs_f32()
            ))
            .small()
            .color(theme::MUTED),
        );
    });
}

pub fn logs(ui: &mut Ui, snapshot: &Snapshot) {
    ui.heading("通信日志");
    ui.label(
        RichText::new("最近 256 条记录, 时间为应用启动后的经过时间.")
            .small()
            .color(theme::MUTED),
    );
    if ui.add(Button::new("复制日志")).clicked() {
        let text = snapshot
            .logs
            .iter()
            .map(log_line)
            .collect::<Vec<_>>()
            .join("\n");
        ui.ctx().copy_text(text);
    }
    egui::ScrollArea::both()
        .id_salt("wire-log")
        .stick_to_bottom(true)
        .max_height(ui.available_height().max(100.0))
        .show(ui, |ui| {
            for entry in &snapshot.logs {
                let color = match entry.kind {
                    LogKind::Warning => theme::WARNING,
                    LogKind::Tx => theme::ACCENT,
                    LogKind::Rx => theme::TEXT,
                    LogKind::Info => theme::MUTED,
                };
                ui.label(RichText::new(log_line(entry)).monospace().color(color));
            }
        });
}

fn log_line(entry: &crate::model::LogEntry) -> String {
    let seconds = entry.elapsed.as_secs();
    let kind = match entry.kind {
        LogKind::Info => "INFO",
        LogKind::Warning => "WARN",
        LogKind::Tx => "TX",
        LogKind::Rx => "RX",
    };
    format!(
        "{:02}:{:02}.{:03} {kind:4} {}",
        seconds / 60,
        seconds % 60,
        entry.elapsed.subsec_millis(),
        entry.message
    )
}
