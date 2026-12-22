use eframe::egui::{self, RichText, Ui};

use super::{
    button::{self, Button, Tone},
    theme,
};
use crate::{
    model::{CommandProgress, CommandStage, LinkState, LogKind, Snapshot, TaskPhase},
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
                    let rtt = beat.rtt.map_or_else(
                        || "主动上报".to_owned(),
                        |rtt| format!("{}ms", rtt.as_millis()),
                    );
                    format!(
                        "{} | 心跳 {:.1}s | {rtt}",
                        status_name(beat.state),
                        beat.received_at.elapsed().as_secs_f32(),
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
            } else if beat.state == 0x02 {
                theme::WARNING
            } else {
                theme::ACCENT
            };
            ui.label(
                RichText::new(format!("{}  0x{:02X}", status_name(beat.state), beat.state))
                    .strong()
                    .color(color),
            );
            ui.label(format!("心跳新鲜度: {:.1}s", age.as_secs_f32()));
            if let Some(rtt) = beat.rtt {
                ui.label(format!("心跳往返: {}ms", rtt.as_millis()));
            } else {
                ui.label(
                    RichText::new("当前心跳为机器人主动上报")
                        .small()
                        .color(theme::MUTED),
                );
            }
        } else {
            ui.label(RichText::new("等待有效心跳").color(theme::WARNING));
        }
        ui.separator();
        ui.label(RichText::new("作业阶段 (本端推断)").color(theme::MUTED));
        ui.label(snapshot.phase.name());
        ui.label(
            RichText::new(snapshot.phase.guidance())
                .small()
                .color(theme::MUTED),
        );
    });
}

pub fn task_control(ui: &mut Ui, snapshot: &Snapshot, error: Option<&str>) -> Option<Command> {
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
    } else {
        (snapshot.phase.guidance(), theme::MUTED)
    };
    ui.add(egui::Label::new(RichText::new(message).small().color(color)).truncate())
        .on_hover_text(message);

    let mut selected = None;
    theme::card().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("任务状态");
            ui.label(
                RichText::new("CMD=0x01 自主流程")
                    .small()
                    .color(theme::MUTED),
            );
        });
        let color = match snapshot.phase {
            TaskPhase::Running => theme::ACCENT,
            TaskPhase::Paused | TaskPhase::Completed => theme::WARNING,
            TaskPhase::NeedsStart | TaskPhase::Stopped => theme::MUTED,
        };
        ui.label(RichText::new(snapshot.phase.name()).heading().color(color));
        if let Some(elapsed) = snapshot.task_elapsed() {
            let label = if snapshot.phase == TaskPhase::Completed {
                "任务耗时"
            } else {
                "已运行"
            };
            ui.label(format!("{label}: {:.1}s", elapsed.as_secs_f32()));
        }
        if let Some(activity) = snapshot.last_activity {
            ui.label(
                RichText::new(format!(
                    "最后执行反馈: {:.1}s 前",
                    activity.elapsed().as_secs_f32()
                ))
                .small()
                .color(theme::MUTED),
            );
        }
        if let Some(beat) = &snapshot.heartbeat {
            ui.label(
                RichText::new(format!(
                    "设备状态: {} (0x{:02X})",
                    status_name(beat.state),
                    beat.state
                ))
                .small()
                .color(theme::MUTED),
            );
        }
        ui.separator();
        ui.label(
            RichText::new("开始任务 -> 机器人自主搬运四箱 -> 执行完成 -> 可直接重新发送开始任务或发送停止")
                .small()
                .color(theme::MUTED),
        );
        let width = ui.available_width().min(420.0);
        let wrap = width - 2.0 * ui.spacing().button_padding.x - 2.0;
        if ui
            .add_enabled_ui(snapshot.can_send(Command::Start), |ui| {
                ui.add_sized(
                    [width, 84.0],
                    Button::new(button::command_label(Command::Start, wrap)).tone(Tone::Primary),
                )
            })
            .inner
            .clicked()
        {
            selected = Some(Command::Start);
        }
        ui.label(
            RichText::new("机器人完成流程后可直接再次发送开始任务, 或发送停止使机器人失能; 停止后再次作业也必须重新开始任务.")
                .small()
                .color(theme::MUTED),
        );
    });
    selected
}

pub fn zoom_limit(native_size: egui::Vec2) -> f32 {
    // 侧栏 320 加作业区最小宽度, 以及头部, 导航, 安全区和状态卡的最小高度.
    let required = egui::vec2(860.0, 680.0);
    (native_size.x / required.x)
        .min(native_size.y / required.y)
        .clamp(0.75, 1.6)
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
        RichText::new("软件停止请求机器人失能, 不代替硬件急停. 断线后不会自动恢复作业.")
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
