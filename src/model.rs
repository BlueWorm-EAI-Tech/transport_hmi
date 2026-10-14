use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::protocol::{Command, RECEIVE_TIMEOUT, status_name};

const LOG_LIMIT: usize = 256;
const HISTORY_LIMIT: usize = 32;

#[derive(Clone, Debug)]
pub enum LinkState {
    Stopped,
    Listening(SocketAddr),
    Connected {
        listen: SocketAddr,
        peer: SocketAddr,
        session_id: u64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskPhase {
    #[default]
    NeedsStart,
    Started,
    Released,
    AtPlate,
    BoxPlaced,
    ReturnedToPlate,
    AtVehicle,
    Parked,
    Finished,
    Stopped,
}

impl TaskPhase {
    pub fn name(self) -> &'static str {
        match self {
            Self::NeedsStart => "未同步, 需开始任务",
            Self::Started => "任务已开始",
            Self::Released => "已解除驻车",
            Self::AtPlate => "已到液压板",
            Self::BoxPlaced => "已放置箱体",
            Self::ReturnedToPlate => "已返回液压板",
            Self::AtVehicle => "已返回车厢",
            Self::Parked => "已驻车锁止",
            Self::Finished => "任务已结束",
            Self::Stopped => "已收到软件停止确认",
        }
    }

    pub fn allows(self, command: Command) -> bool {
        match self {
            Self::NeedsStart | Self::Finished | Self::Stopped => command == Command::Start,
            Self::Started => command == Command::ReleaseParking,
            Self::Released => command == Command::MoveBox,
            Self::AtPlate => matches!(command, Command::PlateLanded | Command::PlaceBox),
            Self::BoxPlaced => command == Command::ReturnToPlate,
            Self::ReturnedToPlate => {
                matches!(command, Command::PlateRaised | Command::ReturnToVehicle)
            }
            Self::AtVehicle => command == Command::Park,
            Self::Parked => command == Command::Finish,
        }
    }

    pub fn advance(&mut self, command: Command) {
        *self = match command {
            Command::Start => Self::Started,
            Command::ReleaseParking => Self::Released,
            Command::MoveBox | Command::PlateLanded => Self::AtPlate,
            Command::PlaceBox => Self::BoxPlaced,
            Command::ReturnToPlate | Command::PlateRaised => Self::ReturnedToPlate,
            Command::ReturnToVehicle => Self::AtVehicle,
            Command::Park => Self::Parked,
            Command::Finish => Self::Finished,
            Command::Stop => Self::Stopped,
            Command::Pause | Command::Resume => *self,
        };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandStage {
    Queued,
    WaitingReply,
    Acknowledged,
    Executing,
    Paused,
    Succeeded(u8),
    Failed(u8),
    Interrupted,
}

impl CommandStage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Queued => "等待发送",
            Self::WaitingReply => "等待应答",
            Self::Acknowledged => "已应答, 等待结果",
            Self::Executing => "执行中",
            Self::Paused => "已暂停",
            Self::Succeeded(_) => "请求已完成",
            Self::Failed(state) => status_name(state),
            Self::Interrupted => "已中断, 动作结果未确认",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CommandProgress {
    pub command: Command,
    pub sequence: u8,
    pub stage: CommandStage,
    pub attempts: u64,
    pub queued_at: Instant,
    pub finished_at: Option<Instant>,
}

impl CommandProgress {
    pub fn elapsed(&self) -> Duration {
        self.finished_at
            .unwrap_or_else(Instant::now)
            .duration_since(self.queued_at)
    }
}

#[derive(Clone, Debug)]
pub struct Heartbeat {
    pub state: u8,
    pub received_at: Instant,
    pub rtt: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Info,
    Warning,
    Tx,
    Rx,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub elapsed: Duration,
    pub kind: LogKind,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub link: LinkState,
    pub phase: TaskPhase,
    pub paused: bool,
    pub heartbeat: Option<Heartbeat>,
    pub pending: Vec<CommandProgress>,
    pub history: VecDeque<CommandProgress>,
    pub logs: VecDeque<LogEntry>,
    pub notice: Option<String>,
    started_at: Instant,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            link: LinkState::Stopped,
            phase: TaskPhase::NeedsStart,
            paused: false,
            heartbeat: None,
            pending: Vec::new(),
            history: VecDeque::new(),
            logs: VecDeque::new(),
            notice: None,
            started_at: Instant::now(),
        }
    }
}

impl Snapshot {
    pub fn session_id(&self) -> Option<u64> {
        match self.link {
            LinkState::Connected { session_id, .. } => Some(session_id),
            _ => None,
        }
    }

    pub fn disabled_reason(&self, command: Command) -> Option<&'static str> {
        if self.session_id().is_none() {
            return Some("未连接机器人");
        }
        if self
            .pending
            .iter()
            .any(|item| item.command == Command::Stop)
        {
            return Some("软件停止请求正在处理");
        }
        if command == Command::Stop {
            return None;
        }
        if !self
            .heartbeat
            .as_ref()
            .is_some_and(|beat| beat.received_at.elapsed() < RECEIVE_TIMEOUT)
        {
            return Some("等待有效心跳, 暂不允许作业操作");
        }
        if self
            .heartbeat
            .as_ref()
            .is_some_and(|beat| beat.state == 0x45)
        {
            return Some("设备报告故障, 请检查现场并使用软件停止或独立硬件安全措施");
        }
        if command.is_control() {
            if self.pending.iter().any(|item| item.command.is_control()) {
                return Some("等待上一条控制请求的回复");
            }
            return match command {
                Command::Resume if !self.paused => Some("当前没有已确认的暂停状态"),
                Command::Pause if self.paused => Some("作业已暂停"),
                Command::Pause
                    if matches!(
                        self.phase,
                        TaskPhase::NeedsStart | TaskPhase::Finished | TaskPhase::Stopped
                    ) =>
                {
                    Some("当前阶段没有可暂停的作业")
                }
                _ => None,
            };
        }
        if self.pending.iter().any(|item| item.command.is_control()) {
            return Some("等待控制请求完成");
        }
        if self.paused {
            return Some("作业已暂停, 请继续或停止");
        }
        if self.pending.iter().any(|item| !item.command.is_control()) {
            return Some("等待当前作业完成, 暂停和停止仍可使用");
        }
        if !self.phase.allows(command) {
            return Some("当前推断阶段不允许此命令");
        }
        None
    }

    pub fn can_send(&self, command: Command) -> bool {
        self.session_id().is_some() && self.disabled_reason(command).is_none()
    }

    pub fn log(&mut self, kind: LogKind, message: impl Into<String>) {
        self.logs.push_back(LogEntry {
            elapsed: self.started_at.elapsed(),
            kind,
            message: message.into(),
        });
        if self.logs.len() > LOG_LIMIT {
            self.logs.pop_front();
        }
    }

    pub fn finish(&mut self, mut progress: CommandProgress) {
        progress.finished_at = Some(Instant::now());
        self.history.push_front(progress);
        if self.history.len() > HISTORY_LIMIT {
            self.history.pop_back();
        }
    }
}

#[derive(Clone, Default)]
pub struct SharedState(Arc<Mutex<Snapshot>>);

impl SharedState {
    pub fn snapshot(&self) -> Snapshot {
        self.0.lock().expect("HMI state lock poisoned").clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        change(&mut self.0.lock().expect("HMI state lock poisoned"));
    }

    pub fn log(&self, kind: LogKind, message: impl Into<String>) {
        self.update(|state| state.log(kind, message));
    }
}
