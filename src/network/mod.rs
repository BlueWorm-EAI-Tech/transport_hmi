mod session;
mod transactions;

use std::{
    io,
    net::{IpAddr, SocketAddr},
    thread,
};

use tokio::{
    net::TcpListener,
    runtime::Builder,
    sync::{mpsc, watch},
};

use crate::{
    model::{LinkState, LogKind, SharedState, Snapshot, TaskPhase},
    protocol::Command,
};
use session::SessionEnd;

#[derive(Clone)]
pub struct ListenerConfig {
    pub bind: SocketAddr,
    pub expected_peer: Option<IpAddr>,
}

impl ListenerConfig {
    pub fn parse(bind: &str, peer: &str) -> Result<Self, String> {
        let bind: SocketAddr = bind
            .trim()
            .parse()
            .map_err(|_| "监听地址格式应为 IPv4:端口, 例如 0.0.0.0:9099")?;
        if !bind.is_ipv4() || bind.port() == 0 {
            return Err("请使用 IPv4 和 1 至 65535 的监听端口".into());
        }
        let expected_peer = if peer.trim().is_empty() {
            None
        } else {
            let ip: IpAddr = peer
                .trim()
                .parse()
                .map_err(|_| "允许机器人 IP 必须是 IPv4 地址")?;
            if !ip.is_ipv4() {
                return Err("当前机器人使用 IPv4, 请填写 IPv4 地址".into());
            }
            Some(ip)
        };
        Ok(Self {
            bind,
            expected_peer,
        })
    }
}

pub enum Control {
    StartListener(ListenerConfig),
    StopListener,
    Send { session_id: u64, command: Command },
}

pub struct Bridge {
    shared: SharedState,
    control: mpsc::Sender<Control>,
    shutdown: watch::Sender<bool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Bridge {
    pub fn new() -> io::Result<Self> {
        let shared = SharedState::default();
        let (control, receiver) = mpsc::channel(32);
        let (shutdown, shutdown_rx) = watch::channel(false);
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let worker_state = shared.clone();
        let worker = thread::Builder::new()
            .name("transport-tcp".into())
            .spawn(move || {
                runtime.block_on(service(receiver, shutdown_rx, worker_state));
            })?;
        Ok(Self {
            shared,
            control,
            shutdown,
            worker: Some(worker),
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.snapshot()
    }

    pub fn submit(&self, control: Control) -> Result<(), String> {
        self.control.try_send(control).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => "操作队列已满, 请求未提交, 请等待后重试".into(),
            mpsc::error::TrySendError::Closed(_) => "通信线程已退出, 请求未提交, 请重启应用".into(),
        })
    }

    pub fn is_closed(&self) -> bool {
        self.control.is_closed()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if self.shutdown.send(true).is_err() {
            eprintln!("通信线程已退出");
        }
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("通信线程异常退出");
        }
    }
}

async fn service(
    mut control: mpsc::Receiver<Control>,
    mut shutdown: watch::Receiver<bool>,
    shared: SharedState,
) {
    let mut sequence = 1u8;
    let mut generation = 0u64;
    loop {
        let request = tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            request = control.recv() => request,
        };
        let Some(request) = request else {
            break;
        };
        let config = match request {
            Control::StartListener(config) => config,
            Control::StopListener => continue,
            Control::Send { .. } => {
                notice(&shared, "没有活动连接, 操作未发送");
                continue;
            }
        };
        let listener = match TcpListener::bind(config.bind).await {
            Ok(listener) => listener,
            Err(error) => {
                notice(&shared, format!("无法监听 {}: {error}", config.bind));
                continue;
            }
        };
        shared.update(|state| {
            state.link = LinkState::Listening(config.bind);
            state.notice = None;
            state.log(
                LogKind::Info,
                format!("服务已启动: {}, 等待机器人连接", config.bind),
            );
            if config.expected_peer.is_none() {
                state.log(LogKind::Warning, "来源 IP 未限制, 仅允许在可信隔离网络使用");
            }
        });
        listen(
            &listener,
            &config,
            &mut control,
            &mut shutdown,
            &shared,
            &mut sequence,
            &mut generation,
        )
        .await;
        shared.update(|state| {
            state.link = LinkState::Stopped;
            state.heartbeat = None;
            state.phase = TaskPhase::NeedsStart;
            state.paused = false;
            state.log(LogKind::Info, "服务已停止, 未发送硬件急停或失能指令");
        });
        if *shutdown.borrow() {
            break;
        }
    }
}

async fn listen(
    listener: &TcpListener,
    config: &ListenerConfig,
    control: &mut mpsc::Receiver<Control>,
    shutdown: &mut watch::Receiver<bool>,
    shared: &SharedState,
    sequence: &mut u8,
    generation: &mut u64,
) {
    loop {
        let accepted = tokio::select! {
            biased;
            _ = shutdown.changed() => return,
            request = control.recv() => {
                match request {
                    Some(Control::StopListener) | None => return,
                    Some(Control::StartListener(_)) => notice(shared, "服务已经启动, 修改配置前请先停止服务"),
                    Some(Control::Send { .. }) => notice(shared, "机器人未连接, 操作未发送"),
                }
                continue;
            }
            accepted = listener.accept() => accepted,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                notice(shared, format!("接受连接失败: {error}"));
                return;
            }
        };
        if config.expected_peer.is_some_and(|ip| ip != peer.ip()) {
            shared.log(LogKind::Warning, format!("拒绝非授权来源 IP: {peer}"));
            drop(stream);
            continue;
        }
        let Some(next_generation) = generation.checked_add(1) else {
            notice(shared, "内部连接编号耗尽, 请重启应用");
            return;
        };
        *generation = next_generation;
        shared.update(|state| {
            state.link = LinkState::Connected {
                listen: config.bind,
                peer,
                session_id: *generation,
            };
            state.phase = TaskPhase::NeedsStart;
            state.paused = false;
            state.heartbeat = None;
            state.notice = None;
            state.log(
                LogKind::Info,
                format!("机器人已连接: {peer}. 等待心跳确认, 不自动恢复作业"),
            );
        });
        let end = session::run(
            stream,
            listener,
            control,
            shutdown,
            shared,
            sequence,
            *generation,
        )
        .await;
        shared.update(|state| {
            state.link = LinkState::Listening(config.bind);
            state.heartbeat = None;
            state.phase = TaskPhase::NeedsStart;
            state.paused = false;
        });
        match end {
            SessionEnd::StopListener | SessionEnd::Shutdown => return,
            SessionEnd::Disconnected(reason) => notice(
                shared,
                format!("{reason}. 动作结果未确认, 等待机器人重新连接"),
            ),
        }
    }
}

pub(super) fn notice(shared: &SharedState, message: impl Into<String>) {
    let message = message.into();
    shared.update(|state| {
        state.log(LogKind::Warning, message.clone());
        state.notice = Some(message);
    });
}
