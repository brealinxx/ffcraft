use std::sync::{Arc, Condvar, Mutex};

use crate::{Error, Result, task::CancellationToken};

pub(crate) struct Scheduler {
    permits: Mutex<usize>,
    changed: Condvar,
}

pub(crate) struct Permit {
    scheduler: Arc<Scheduler>,
}

impl Scheduler {
    pub(crate) fn new(max_tasks: usize) -> Self {
        Self {
            permits: Mutex::new(max_tasks),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn acquire(self: &Arc<Self>, cancel: &CancellationToken) -> Result<Permit> {
        let mut permits = self.permits.lock().map_err(|_| {
            Error::new(
                crate::ErrorKind::Internal,
                "调度器锁已损坏 / Scheduler lock poisoned",
            )
        })?;
        while *permits == 0 {
            if cancel.is_cancelled() {
                return Err(Error::cancelled());
            }
            let result = self
                .changed
                .wait_timeout(permits, std::time::Duration::from_millis(50))
                .map_err(|_| {
                    Error::new(
                        crate::ErrorKind::Internal,
                        "调度器等待失败 / Scheduler wait failed",
                    )
                })?;
            permits = result.0;
        }
        *permits -= 1;
        Ok(Permit {
            scheduler: Arc::clone(self),
        })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Ok(mut permits) = self.scheduler.permits.lock() {
            *permits += 1;
            self.scheduler.changed.notify_one();
        }
    }
}
