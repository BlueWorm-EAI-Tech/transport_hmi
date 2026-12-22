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
    /// 机器人处于锁止状态, 有效命令必须从开始任务开始.
    #[default]
    NeedsStart,
    /// 已受理开始任务, 机器人正在自主执行四箱搬运.
    Running,
    /// 机器人已暂停并保持当前动作.
    Paused,
    /// 机器人已回复执行完成, 可直接重新发送开始任务, 也可发送停止使机器人失能.
    Completed,
    /// 已收到停止确认, 机器人已失能.
    Stopped,
}

impl TaskPhase {
    pub fn name(self) -> &'static str {
        match self {
            Self::NeedsStart => "未开始, 等待开始任务",
            Self::Running => "任务执行中",
            Self::Paused => "作业已暂停",
            Self::Completed => "任务完成, 可重新发送或停止",
            Self::Stopped => "已停止并失能",
        }
    }

    pub fn guidance(self) -> &'static str {
        match self {
            Self::NeedsStart => "机器人处于锁止状态, 有效命令必须从开始任务开始.",
            Self::Running => "机器人正在自主搬运四箱, 完成后回复执行完成, 请勿重复发送开始任务.",
            Self::Paused => "机器人已暂停并保持当前动作, 可继续或停止.",
            Self::Completed => "机器人已返回 INIT, 可直接重新发送开始任务, 或发送停止使机器人失能.",
            Self::Stopped => "机器人已失能并可被外力推动, 再次作业必须重新发送开始任务.",
        }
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
    /// 仅当心跳回复的 SEQ 与本端在途心跳匹配时可得往返时间.
    pub rtt: Option<Duration>,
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
    pub heartbeat: Option<Heartbeat>,
    pub pending: Vec<CommandProgress>,
    pub history: VecDeque<CommandProgress>,
    pub logs: VecDeque<LogEntry>,
    pub notice: Option<String>,
    /// 最近一次机器人执行反馈的时间, 用于界面显示.
    pub last_activity: Option<Instant>,
    task_started_at: Option<Instant>,
    task_finished_at: Option<Instant>,
    started_at: Instant,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            link: LinkState::Stopped,
            phase: TaskPhase::NeedsStart,
            heartbeat: None,
            pending: Vec::new(),
            history: VecDeque::new(),
            logs: VecDeque::new(),
            notice: None,
            last_activity: None,
            task_started_at: None,
            task_finished_at: None,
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

    pub fn task_elapsed(&self) -> Option<Duration> {
        let started = self.task_started_at?;
        Some(
            self.task_finished_at
                .unwrap_or_else(Instant::now)
                .saturating_duration_since(started),
        )
    }

    /// 连接变化后清除任务推断, 动作结果一律以新连接上的反馈为准.
    pub fn reset_task(&mut self) {
        self.phase = TaskPhase::NeedsStart;
        self.task_started_at = None;
        self.task_finished_at = None;
        self.last_activity = None;
    }

    /// 收到执行中反馈: 记录活动时间, 首次反馈时补全任务阶段.
    pub fn observe_executing(&mut self) {
        let now = Instant::now();
        self.last_activity = Some(now);
        if self.phase == TaskPhase::NeedsStart {
            self.phase = TaskPhase::Running;
            self.task_started_at.get_or_insert(now);
        }
    }

    /// 心跳状态可用来纠正断线重连后丢失的作业阶段.
    pub fn observe_heartbeat(&mut self, state: u8) {
        match state {
            0x03 => self.observe_executing(),
            0x02 if matches!(self.phase, TaskPhase::NeedsStart | TaskPhase::Running) => {
                self.phase = TaskPhase::Paused;
                self.task_started_at.get_or_insert_with(Instant::now);
            }
            _ => {}
        }
    }

    pub fn on_command_accepted(&mut self, command: Command) {
        if command != Command::Start {
            return;
        }
        if matches!(self.phase, TaskPhase::NeedsStart | TaskPhase::Stopped | TaskPhase::Completed) {
            let now = Instant::now();
            self.phase = TaskPhase::Running;
            self.task_started_at = Some(now);
            self.task_finished_at = None;
            self.last_activity = Some(now);
        }
    }

    pub fn on_command_paused(&mut self) {
        if matches!(self.phase, TaskPhase::NeedsStart | TaskPhase::Running) {
            let now = Instant::now();
            self.phase = TaskPhase::Paused;
            self.task_started_at.get_or_insert(now);
            self.last_activity = Some(now);
        }
    }

    pub fn on_command_succeeded(&mut self, command: Command) {
        let now = Instant::now();
        match command {
            Command::Start => {
                self.phase = TaskPhase::Completed;
                self.task_started_at.get_or_insert(now);
                self.task_finished_at = Some(now);
                self.last_activity = Some(now);
            }
            Command::Pause => {
                if self.phase != TaskPhase::Stopped {
                    self.phase = TaskPhase::Paused;
                    self.task_started_at.get_or_insert(now);
                }
            }
            Command::Resume => {
                self.phase = TaskPhase::Running;
                self.task_started_at.get_or_insert(now);
                self.task_finished_at = None;
                self.last_activity = Some(now);
            }
            Command::Stop => {
                self.phase = TaskPhase::Stopped;
                self.task_started_at = None;
                self.task_finished_at = None;
                self.last_activity = None;
            }
        }
    }

    pub fn on_command_failed(&mut self, command: Command, state: u8) {
        match command {
            Command::Start => {
                self.phase = TaskPhase::NeedsStart;
                self.task_started_at = None;
                self.task_finished_at = None;
                self.last_activity = None;
            }
            Command::Pause => self.phase = TaskPhase::Running,
            Command::Resume => self.phase = TaskPhase::Paused,
            Command::Stop => {}
        }
        self.notice = Some(format!(
            "{}失败: {} (0x{:02X}). {}",
            command.name(),
            status_name(state),
            state,
            match command {
                Command::Start => "机器人可能仍处于锁止状态, 请检查现场后重新发送开始任务.",
                Command::Pause => "机器人可能仍在执行, 可重试暂停或直接停止.",
                Command::Resume => "机器人仍处于暂停状态, 可重试继续或直接停止.",
                Command::Stop => "停止未确认, 请重试停止或使用独立硬件安全措施.",
            }
        ));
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
            return Some("停止请求正在处理");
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
        if self.pending.iter().any(|item| item.command.is_control()) {
            return Some("等待上一条控制请求的回复");
        }
        match command {
            Command::Pause => match self.phase {
                TaskPhase::Running => None,
                TaskPhase::Paused => Some("作业已暂停"),
                TaskPhase::Completed => Some("任务已完成, 可重新发送开始任务"),
                TaskPhase::NeedsStart | TaskPhase::Stopped => Some("当前没有可暂停的作业"),
            },
            Command::Resume => match self.phase {
                TaskPhase::Paused => None,
                TaskPhase::Running => Some("作业未处于暂停状态"),
                TaskPhase::Completed => Some("任务已完成, 可重新发送开始任务"),
                TaskPhase::NeedsStart | TaskPhase::Stopped => Some("当前没有已确认的暂停状态"),
            },
            Command::Start => {
                if self.pending.iter().any(|item| !item.command.is_control()) {
                    return Some("等待当前任务结束");
                }
                match self.phase {
                    TaskPhase::NeedsStart | TaskPhase::Stopped => None,
                    TaskPhase::Running => Some("任务正在执行, 无需重复发送开始任务"),
                    TaskPhase::Paused => Some("作业已暂停, 请继续或停止"),
                    TaskPhase::Completed => None,
                }
            }
            Command::Stop => None,
        }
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
