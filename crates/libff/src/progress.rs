use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ProgressPhase {
    Queued,
    Initializing,
    Probing,
    Decoding,
    Filtering,
    Encoding,
    Muxing,
    Finalizing,
    Completed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Progress {
    pub phase: ProgressPhase,
    pub fraction: Option<f64>,
    pub processed_seconds: Option<f64>,
    pub total_seconds: Option<f64>,
    pub speed: Option<f64>,
    pub message: Option<String>,
}

impl Progress {
    pub fn phase(phase: ProgressPhase) -> Self {
        Self {
            phase,
            fraction: None,
            processed_seconds: None,
            total_seconds: None,
            speed: None,
            message: None,
        }
    }
}
