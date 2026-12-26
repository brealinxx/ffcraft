use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MediaChapter {
    pub title: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ProbeReport {
    pub path: String,
    pub format: MediaFormat,
    pub duration_seconds: Option<f64>,
    pub bit_rate: Option<u64>,
    pub streams: Vec<MediaStream>,
    pub metadata: BTreeMap<String, String>,
    #[serde(default)]
    pub chapter_count: usize,
    #[serde(default)]
    pub chapters: Vec<MediaChapter>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MediaFormat {
    pub name: String,
    pub description: String,
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MediaStream {
    pub index: usize,
    #[serde(default)]
    pub attached_picture: bool,
    pub kind: MediaStreamKind,
    pub codec: String,
    pub duration_seconds: Option<f64>,
    pub time_base: Option<TimeBase>,
    pub frames: Option<u64>,
    pub bit_rate: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    #[serde(default)]
    pub frame_rate: Option<f64>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pixel_format: Option<String>,
    #[serde(default)]
    pub bit_depth: Option<u8>,
    #[serde(default)]
    pub color_space: Option<String>,
    #[serde(default)]
    pub color_primaries: Option<String>,
    #[serde(default)]
    pub color_transfer: Option<String>,
    #[serde(default)]
    pub color_range: Option<String>,
    #[serde(default)]
    pub sample_format: Option<String>,
    #[serde(default)]
    pub channel_layout: Option<String>,
    #[serde(default)]
    pub sample_aspect_ratio: Option<String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

impl Default for MediaStream {
    fn default() -> Self {
        Self {
            index: 0,
            attached_picture: false,
            kind: MediaStreamKind::Unknown,
            codec: String::new(),
            duration_seconds: None,
            time_base: None,
            frames: None,
            bit_rate: None,
            width: None,
            height: None,
            sample_rate: None,
            channels: None,
            frame_rate: None,
            language: None,
            title: None,
            pixel_format: None,
            bit_depth: None,
            color_space: None,
            color_primaries: None,
            color_transfer: None,
            color_range: None,
            sample_format: None,
            channel_layout: None,
            sample_aspect_ratio: None,
            metadata: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct TimeBase {
    pub numerator: i32,
    pub denominator: i32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum MediaStreamKind {
    Video,
    Audio,
    Subtitle,
    Data,
    Attachment,
    Unknown,
}
