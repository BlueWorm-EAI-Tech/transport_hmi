use std::time::Instant;

use crate::{
    model::{CommandProgress, CommandStage, LogKind, SharedState, TaskPhase},
    protocol::{Command, Frame, REPLY_TIMEOUT},
};

struct Pending {
    progress: CommandProgress,
    last_sent: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Transactions {
    pending: Vec<Pending>,
}

impl Transactions {
    pub fn enqueue(
        &mut self,
        command: Command,
        cursor: &mut u8,
        shared: &SharedState,
    ) -> Result<(), String> {
        let sequence = (0..=u8::MAX)
            .find_map(|_| {
                let candidate = *cursor;
                *cursor = cursor.wrapping_add(1);
                (!self
                    .pending
                    .iter()
                    .any(|item| item.progress.sequence == candidate))
                .then_some(candidate)
            })
            .ok_or("没有可用的在途命令序号")?;

        if command == Command::Stop {
            self.interrupt_where(shared, |item| item.command.is_control());
        }
        self.pending.push(Pending {
            progress: CommandProgress {
                command,
                sequence,
                stage: CommandStage::Queued,
                attempts: 0,
                queued_at: Instant::now(),
                finished_at: None,
            },
            last_sent: None,
        });
        shared.update(|state| {
            state.notice = None;
            state.log(
                LogKind::Info,
                format!(
                    "已排队: {} CMD=0x{:02X} SEQ={sequence}",
                    command.name(),
                    command.code()
                ),
            );
        });
        self.publish(shared);
        Ok(())
    }

    pub fn due(&self, now: Instant) -> Option<Frame> {
        let stopping = self
            .pending
            .iter()
            .any(|item| item.progress.command == Command::Stop);
        self.pending
            .iter()
            .filter(|item| !stopping || item.progress.command == Command::Stop)
            .filter(|item| {
                matches!(
                    item.progress.stage,
                    CommandStage::Queued | CommandStage::WaitingReply
                )
            })
            .filter(|item| {
                item.last_sent
                    .is_none_or(|sent| now.duration_since(sent) >= REPLY_TIMEOUT)
            })
            .min_by_key(|item| {
                if item.progress.command.is_control() {
                    0
                } else {
                    1
                }
            })
            .map(|item| Frame::request(item.progress.command.code(), item.progress.sequence))
    }

    pub fn sent(&mut self, frame: Frame, shared: &SharedState) {
        if let Some(item) = self
            .pending
            .iter_mut()
            .find(|item| matches_frame(&item.progress, frame))
        {
            item.last_sent = Some(Instant::now());
            item.progress.attempts = item.progress.attempts.saturating_add(1);
            item.progress.stage = CommandStage::WaitingReply;
        }
        self.publish(shared);
    }

    pub fn reply(&mut self, frame: Frame, shared: &SharedState) -> bool {
        let Some(index) = self
            .pending
            .iter()
            .position(|item| matches_frame(&item.progress, frame))
        else {
            return false;
        };
        if self.pending[index].last_sent.is_none() {
            return false;
        }
        let command = self.pending[index].progress.command;
        let terminal = frame.state == 0x04
            || (frame.state == 0x02 && command == Command::Pause)
            || frame.state == 0x05
            || frame.state >= 0x0F;
        let stage = match frame.state {
            0x01 => CommandStage::Acknowledged,
            0x02 if command == Command::Pause => CommandStage::Succeeded(0x02),
            0x02 => CommandStage::Paused,
            0x03 => CommandStage::Executing,
            0x04 => CommandStage::Succeeded(0x04),
            state => CommandStage::Failed(state),
        };
        self.pending[index].progress.stage = stage;
        let finished = terminal.then(|| self.pending.remove(index).progress);
        let succeeded = matches!(stage, CommandStage::Succeeded(_));
        if command == Command::Resume && succeeded {
            for item in &mut self.pending {
                if item.progress.stage == CommandStage::Paused {
                    item.progress.stage = CommandStage::Executing;
                }
            }
        }
        if command == Command::Stop && terminal {
            self.interrupt_where(shared, |_| true);
        }
        shared.update(|state| {
            if frame.state == 0x02 {
                state.paused = true;
            }
            if succeeded {
                if command == Command::Resume || command == Command::Stop {
                    state.paused = false;
                }
                state.phase.advance(command);
            } else if matches!(stage, CommandStage::Failed(_)) {
                if !command.is_control() || command == Command::Stop {
                    state.phase = TaskPhase::NeedsStart;
                }
                state.notice = Some(format!(
                    "{}失败: {} (0x{:02X}). 状态异常时请软件停止后重新开始任务.",
                    command.name(),
                    crate::protocol::status_name(frame.state),
                    frame.state,
                ));
            }
            if let Some(progress) = finished {
                state.finish(progress);
            }
        });
        self.publish(shared);
        true
    }

    pub fn interrupt(&mut self, shared: &SharedState) {
        self.interrupt_where(shared, |_| true);
        self.publish(shared);
    }

    fn interrupt_where(
        &mut self,
        shared: &SharedState,
        matches: impl Fn(&CommandProgress) -> bool,
    ) {
        let mut retained = Vec::new();
        let mut interrupted = Vec::new();
        for mut item in self.pending.drain(..) {
            if matches(&item.progress) {
                item.progress.stage = CommandStage::Interrupted;
                interrupted.push(item.progress);
            } else {
                retained.push(item);
            }
        }
        self.pending = retained;
        shared.update(|state| {
            for progress in interrupted {
                state.finish(progress);
            }
        });
    }

    fn publish(&self, shared: &SharedState) {
        let progress = self
            .pending
            .iter()
            .map(|item| item.progress.clone())
            .collect();
        shared.update(|state| state.pending = progress);
    }
}

fn matches_frame(progress: &CommandProgress, frame: Frame) -> bool {
    progress.command.code() == frame.command && progress.sequence == frame.sequence
}
