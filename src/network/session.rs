use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, tcp::OwnedWriteHalf},
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval, timeout},
};

use super::{Control, notice, transactions::Transactions};
use crate::{
    model::{Heartbeat, LogKind, SharedState},
    protocol::{
        Command, Frame, FrameParser, HEARTBEAT, HEARTBEAT_PERIOD, PROGRESS, RECEIVE_TIMEOUT,
        SEND_INTERVAL, command_reply_is_valid, heartbeat_reply_is_valid,
    },
};

pub(super) enum SessionEnd {
    Disconnected(String),
    StopListener,
    Shutdown,
}

pub(super) async fn run(
    stream: TcpStream,
    listener: &TcpListener,
    control: &mut mpsc::Receiver<Control>,
    shutdown: &mut watch::Receiver<bool>,
    shared: &SharedState,
    sequence: &mut u8,
    session_id: u64,
) -> SessionEnd {
    if let Err(error) = stream.set_nodelay(true) {
        return SessionEnd::Disconnected(format!("无法设置 TCP_NODELAY: {error}"));
    }
    let (mut reader, mut writer) = stream.into_split();
    let mut parser = FrameParser::default();
    let mut transactions = Transactions::default();
    let mut tick = interval(Duration::from_millis(25));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut buffer = [0u8; 2048];
    let mut last_reply = Instant::now();
    let mut last_write: Option<Instant> = None;
    let mut last_heartbeat: Option<Instant> = None;
    let mut heartbeat_sequence = 0u8;
    let mut heartbeats: VecDeque<(u8, Instant)> = VecDeque::new();

    let end = loop {
        tokio::select! {
            biased;
            _ = shutdown.changed() => break SessionEnd::Shutdown,
            request = control.recv() => {
                match request {
                    Some(Control::StopListener) => break SessionEnd::StopListener,
                    None => break SessionEnd::Shutdown,
                    Some(Control::StartListener(_)) => notice(shared, "服务已经启动, 修改配置前请先停止服务"),
                    Some(Control::Send { session_id: requested_session, command }) => {
                        let snapshot = shared.snapshot();
                        if requested_session != session_id {
                            notice(shared, "连接已变化, 旧会话操作已丢弃, 请重新确认");
                        } else if let Some(reason) = snapshot.disabled_reason(command) {
                            notice(shared, format!("{}未发送: {reason}", command.name()));
                        } else if let Err(error) = transactions.enqueue(command, sequence, shared) {
                            notice(shared, error);
                        }
                    }
                }
            }
            _ = tick.tick() => {
                let now = Instant::now();
                if now.duration_since(last_reply) >= RECEIVE_TIMEOUT {
                    break SessionEnd::Disconnected("连续 3 秒未收到有效协议回复".into());
                }
                if last_write.is_some_and(|sent| now.duration_since(sent) < SEND_INTERVAL) {
                    continue;
                }
                let due = transactions.due(now);
                let heartbeat_due = last_heartbeat.is_none_or(|sent| now.duration_since(sent) >= HEARTBEAT_PERIOD);
                let frame = match due {
                    Some(frame) if frame.command == Command::Stop.code() => Some(frame),
                    _ if heartbeat_due => Some(Frame::request(HEARTBEAT, heartbeat_sequence)),
                    frame => frame,
                };
                if let Some(frame) = frame {
                    if let Err(error) = send(&mut writer, frame).await {
                        break SessionEnd::Disconnected(error);
                    }
                    let sent_at = Instant::now();
                    last_write = Some(sent_at);
                    shared.log(LogKind::Tx, format!("CMD={:02X} STATE={:02X} SEQ={} | {frame}", frame.command, frame.state, frame.sequence));
                    if frame.command == HEARTBEAT {
                        last_heartbeat = Some(sent_at);
                        heartbeats.push_back((heartbeat_sequence, sent_at));
                        heartbeat_sequence = heartbeat_sequence.wrapping_add(1);
                        while heartbeats.front().is_some_and(|(_, sent)| sent.elapsed() >= RECEIVE_TIMEOUT) {
                            heartbeats.pop_front();
                        }
                    } else {
                        transactions.sent(frame, shared);
                    }
                }
            }
            received = reader.read(&mut buffer) => {
                let size = match received {
                    Ok(0) => break SessionEnd::Disconnected("机器人关闭了连接".into()),
                    Ok(size) => size,
                    Err(error) => break SessionEnd::Disconnected(format!("接收失败: {error}")),
                };
                let (frames, discarded) = parser.feed(&buffer[..size]);
                if discarded > 0 {
                    shared.log(LogKind::Warning, format!("丢弃 {discarded} 个无效协议字节"));
                }
                for frame in frames {
                    shared.log(LogKind::Rx, format!("CMD={:02X} STATE={:02X} SEQ={} | {frame}", frame.command, frame.state, frame.sequence));
                    last_reply = Instant::now();
                    if frame.command == HEARTBEAT {
                        if !heartbeat_reply_is_valid(frame.state) {
                            shared.log(LogKind::Warning, format!("忽略状态无效的心跳反馈: STATE=0x{:02X}", frame.state));
                            continue;
                        }
                        let rtt = heartbeats
                            .iter()
                            .position(|(seq, _)| *seq == frame.sequence)
                            .and_then(|index| heartbeats.remove(index))
                            .map(|(_, sent_at)| sent_at.elapsed());
                        shared.update(|state| {
                            state.heartbeat = Some(Heartbeat {
                                state: frame.state,
                                received_at: Instant::now(),
                                rtt,
                            });
                            state.observe_heartbeat(frame.state);
                        });
                    } else if frame.command == PROGRESS {
                        if !command_reply_is_valid(frame.state) {
                            shared.log(LogKind::Warning, format!("忽略状态无效的执行反馈: STATE=0x{:02X}", frame.state));
                            continue;
                        }
                        if frame.state == 0x03 {
                            shared.update(|state| state.observe_executing());
                        }
                    } else if !command_reply_is_valid(frame.state) {
                        shared.log(LogKind::Warning, format!("忽略状态无效的回复: CMD=0x{:02X} STATE=0x{:02X}", frame.command, frame.state));
                    } else if !transactions.reply(frame, shared) {
                        shared.log(LogKind::Warning, format!("忽略无对应在途请求的回复: CMD=0x{:02X} SEQ={}", frame.command, frame.sequence));
                    }
                }
            }
            extra = listener.accept() => {
                match extra {
                    Ok((stream, peer)) => {
                        drop(stream);
                        shared.log(LogKind::Warning, format!("拒绝额外连接: {peer}, 已有活动机器人"));
                    }
                    Err(error) => shared.log(LogKind::Warning, format!("拒绝额外连接时发生错误: {error}")),
                }
            }
        }
    };
    transactions.interrupt(shared);
    end
}

async fn send(writer: &mut OwnedWriteHalf, frame: Frame) -> Result<(), String> {
    match timeout(
        Duration::from_millis(250),
        writer.write_all(&frame.encode()),
    )
    .await
    {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(format!("发送失败: {error}")),
        Err(_) => Err("发送超时, 连接已关闭".into()),
    }
}
