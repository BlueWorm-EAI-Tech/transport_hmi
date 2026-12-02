use std::{fmt, time::Duration};

pub const HEARTBEAT: u8 = 0xF0;
/// 机器人任务执行中的进展反馈命令码, 仅由机器人上报.
pub const PROGRESS: u8 = 0x02;
pub const HEARTBEAT_PERIOD: Duration = Duration::from_secs(1);
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(1);
pub const RECEIVE_TIMEOUT: Duration = Duration::from_secs(3);
pub const SEND_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    Start = 0x01,
    Pause = 0x0B,
    Resume = 0x0C,
    Stop = 0x0D,
}

impl Command {
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "开始任务",
            Self::Pause => "暂停",
            Self::Resume => "继续",
            Self::Stop => "停止",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Start => "请求机器人开始四箱搬运作业, 机器人将自主执行整个流程",
            Self::Pause => "请求机器人暂停当前作业并保持不动",
            Self::Resume => "请求机器人继续已暂停的作业",
            Self::Stop => "请求机器人停止并失能, 可被外力推动; 不代替硬件急停",
        }
    }

    pub fn is_control(self) -> bool {
        matches!(self, Self::Pause | Self::Resume | Self::Stop)
    }
}

pub fn status_name(state: u8) -> &'static str {
    match state {
        0x00 => "命令",
        0x01 => "空闲",
        0x02 => "暂停",
        0x03 => "正在执行",
        0x04 => "执行完成",
        0x05 => "执行失败",
        0x0F => "当前状态不能执行",
        0x19 => "障碍物",
        0x23 => "抓取或放置失败",
        0x2D => "机器人故障",
        0x37 => "急停状态",
        0x45 => "设备故障",
        _ => "未知状态",
    }
}

pub fn command_reply_is_valid(state: u8) -> bool {
    matches!(state, 0x01..=0x05 | 0x0F | 0x19 | 0x23 | 0x2D | 0x37)
}

pub fn heartbeat_reply_is_valid(state: u8) -> bool {
    matches!(state, 0x01..=0x03 | 0x45)
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub command: u8,
    pub state: u8,
    pub sequence: u8,
}

impl Frame {
    pub fn request(command: u8, sequence: u8) -> Self {
        Self {
            command,
            state: 0,
            sequence,
        }
    }

    pub fn encode(self) -> [u8; 8] {
        [
            0xAA,
            0x55,
            self.command,
            self.state,
            self.sequence,
            self.command ^ self.state ^ self.sequence,
            0x0D,
            0x0A,
        ]
    }

    fn decode(bytes: [u8; 8]) -> Option<Self> {
        if bytes[..2] != [0xAA, 0x55]
            || bytes[6..] != [0x0D, 0x0A]
            || bytes[5] != bytes[2] ^ bytes[3] ^ bytes[4]
        {
            return None;
        }
        Some(Self {
            command: bytes[2],
            state: bytes[3],
            sequence: bytes[4],
        })
    }
}

impl fmt::Display for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.encode().iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{byte:02X}")?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct FrameParser {
    bytes: [u8; 8],
    length: usize,
}

impl FrameParser {
    pub fn feed(&mut self, data: &[u8]) -> (Vec<Frame>, usize) {
        let mut frames = Vec::new();
        let mut discarded = 0;
        for &byte in data {
            self.bytes[self.length] = byte;
            self.length += 1;
            discarded += self.align();
            if self.length == 8 {
                if let Some(frame) = Frame::decode(self.bytes) {
                    frames.push(frame);
                    self.length = 0;
                } else {
                    self.bytes.copy_within(1..8, 0);
                    self.length = 7;
                    discarded += 1 + self.align();
                }
            }
        }
        (frames, discarded)
    }

    fn align(&mut self) -> usize {
        let mut discarded = 0;
        while self.length > 0
            && (self.bytes[0] != 0xAA || (self.length > 1 && self.bytes[1] != 0x55))
        {
            self.bytes.copy_within(1..self.length, 0);
            self.length -= 1;
            discarded += 1;
        }
        discarded
    }
}
