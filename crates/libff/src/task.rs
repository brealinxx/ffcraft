use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, Sender},
};

use crate::{Error, Progress, Result};

pub type TaskId = u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub state: TaskState,
    pub progress: Progress,
    pub error: Option<Error>,
}

#[derive(Debug)]
pub enum TaskEvent<T> {
    State(TaskState),
    Progress(Progress),
    Completed(T),
    Failed(Error),
    Cancelled,
}

#[derive(Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::cancelled())
        } else {
            Ok(())
        }
    }
}

pub struct TaskHandle<T> {
    id: TaskId,
    cancel: CancellationToken,
    events: Receiver<TaskEvent<T>>,
    snapshot: Arc<Mutex<TaskSnapshot>>,
}

impl<T> TaskHandle<T> {
    pub(crate) fn new(
        id: TaskId,
        cancel: CancellationToken,
        events: Receiver<TaskEvent<T>>,
        snapshot: Arc<Mutex<TaskSnapshot>>,
    ) -> Self {
        Self {
            id,
            cancel,
            events,
            snapshot,
        }
    }

    pub fn id(&self) -> TaskId {
        self.id
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn snapshot(&self) -> TaskSnapshot {
        self.snapshot
            .lock()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_else(|_| TaskSnapshot {
                id: self.id,
                state: TaskState::Failed,
                progress: Progress::phase(crate::ProgressPhase::Queued),
                error: Some(Error::new(
                    crate::ErrorKind::Internal,
                    "任务状态不可用 / Task snapshot unavailable",
                )),
            })
    }

    pub fn recv(&mut self) -> Result<TaskEvent<T>> {
        self.events.recv().map_err(|_| {
            Error::new(
                crate::ErrorKind::Internal,
                "任务事件通道已关闭 / Task event channel closed",
            )
        })
    }

    pub fn try_recv(&mut self) -> std::result::Result<TaskEvent<T>, std::sync::mpsc::TryRecvError> {
        self.events.try_recv()
    }

    /// Waits for resource cleanup even after the caller requests cancellation.
    pub fn wait_with(
        self,
        cancelled: impl Fn() -> bool,
        mut progress: impl FnMut(Progress),
    ) -> Result<T> {
        use std::{sync::mpsc::RecvTimeoutError, time::Duration};
        loop {
            if cancelled() {
                self.cancel();
            }
            match self.events.recv_timeout(Duration::from_millis(25)) {
                Ok(TaskEvent::Completed(value)) => return Ok(value),
                Ok(TaskEvent::Cancelled) => return Err(Error::cancelled()),
                Ok(TaskEvent::Failed(error)) => return Err(error),
                Ok(TaskEvent::Progress(update)) => progress(update),
                Ok(TaskEvent::State(_)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::internal("任务通道已关闭 / Task channel closed"));
                }
            }
        }
    }

    pub fn wait(mut self) -> Result<T> {
        loop {
            match self.recv()? {
                TaskEvent::Completed(value) => return Ok(value),
                TaskEvent::Failed(error) => return Err(error),
                TaskEvent::Cancelled => return Err(Error::cancelled()),
                TaskEvent::State(_) | TaskEvent::Progress(_) => {}
            }
        }
    }
}

pub(crate) struct TaskReporter<T> {
    pub(crate) sender: Sender<TaskEvent<T>>,
    pub(crate) snapshot: Arc<Mutex<TaskSnapshot>>,
}

impl<T> TaskReporter<T> {
    pub(crate) fn state(&self, state: TaskState) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.state = state;
        }
        let _ = self.sender.send(TaskEvent::State(state));
    }

    pub(crate) fn progress(&self, progress: Progress) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.progress = progress.clone();
        }
        let _ = self.sender.send(TaskEvent::Progress(progress));
    }

    pub(crate) fn complete(&self, value: T) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.state = TaskState::Completed;
            snapshot.progress = Progress::phase(crate::ProgressPhase::Completed);
        }
        let _ = self.sender.send(TaskEvent::Completed(value));
    }

    pub(crate) fn fail(&self, error: Error) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.state = TaskState::Failed;
            snapshot.error = Some(error.clone());
        }
        let _ = self.sender.send(TaskEvent::Failed(error));
    }

    pub(crate) fn cancel(&self) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.state = TaskState::Cancelled;
        }
        let _ = self.sender.send(TaskEvent::Cancelled);
    }
}
