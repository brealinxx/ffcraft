use crate::activity::{data_dir, save_preference};
use serde::{Deserialize, Serialize};
use std::{fs, io};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct DesktopOptions {
    pub confirm: bool,
    pub notify_done: bool,
    pub notify_failed: bool,
    pub notify_cancelled: bool,
    pub font: String,
    pub scale: u16,
}

impl Default for DesktopOptions {
    fn default() -> Self {
        Self {
            confirm: true,
            notify_done: true,
            notify_failed: true,
            notify_cancelled: true,
            font: String::new(),
            scale: 100,
        }
    }
}

impl DesktopOptions {
    pub fn load() -> Self {
        let mut options: Self = data_dir()
            .ok()
            .and_then(|dir| fs::read(dir.join("desktop.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if ![80, 90, 100, 110, 125].contains(&options.scale) {
            options.scale = 100;
        }
        options
    }

    pub fn save(&self) -> io::Result<()> {
        save_preference("desktop.json", &serde_json::to_vec(self)?)
    }
}
