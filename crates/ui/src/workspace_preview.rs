use std::{
    borrow::Cow,
    cell::Cell,
    hash::{Hash, Hasher},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use ffcraft_core::{self as core, Format, Mode, Settings};
use gpui_kit::base::{Disableable, ElementExt};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Image, ImageFormat, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels,
    Point, RenderImage, Styled, StyledImage, Task, Window, canvas, div, fill, img, point,
    prelude::FluentBuilder, quad, relative, size, transparent_black, white,
};

use crate::{
    design_tokens::{Radius, Space, WorkspaceText, scaled_px as px},
    motion,
    ui_button::{self, Treatment},
};

use super::TrialWorkspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewKind {
    Video,
    Audio,
    Image,
    Pdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScrubTarget {
    Playhead,
    TrimStart,
    TrimEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CropDragHandle {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Move,
}

#[derive(Clone, Debug)]
pub(super) struct CompareOutputState {
    pub path: PathBuf,
    pub bytes: u64,
    /// When playing video/audio in Compare mode: `true` plays the exported output, `false` plays original.
    pub play_output: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum ChannelView {
    #[default]
    Color,
    AlphaChecker,
    AlphaGray,
    Red,
    Green,
    Blue,
}

impl ChannelView {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Color => Self::AlphaChecker,
            Self::AlphaChecker => Self::AlphaGray,
            Self::AlphaGray => Self::Red,
            Self::Red => Self::Green,
            Self::Green => Self::Blue,
            Self::Blue => Self::Color,
        }
    }

    pub(super) fn label(self, english: bool) -> &'static str {
        match self {
            Self::Color => "RGB",
            Self::AlphaChecker => {
                if english {
                    "Alpha Grid"
                } else {
                    "透明棋盘"
                }
            }
            Self::AlphaGray => {
                if english {
                    "Alpha Mask"
                } else {
                    "Alpha 灰度"
                }
            }
            Self::Red => "R",
            Self::Green => "G",
            Self::Blue => "B",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct PlaybackOverride {
    pub path: PathBuf,
    pub duration: f64,
    pub has_audio: bool,
    pub is_test_clip: bool,
}

pub(super) struct PreviewState {
    pub expanded: bool,
    pub target_row: Option<u64>,
    pub target_path: Option<PathBuf>,
    pub target_file_exists: bool,
    pub signature: u64,
    pub stream_settings_sig: u64,
    pub audio_waveform_sig: u64,
    pub request_serial: u64,
    pub audio_serial: u64,
    pub cancel: Option<core::libff::CancellationToken>,
    pub stream_cancel: Option<core::libff::CancellationToken>,
    pub audio_cancel: Option<core::libff::CancellationToken>,
    pub audio_waveform_cancel: Option<core::libff::CancellationToken>,
    pub debounce_task: Option<Task<()>>,
    pub audio_waveform_task: Option<Task<()>>,
    pub play_task: Option<Task<()>>,
    pub timestamp: f64,
    pub duration: f64,
    pub raw_image: Option<Arc<RenderImage>>,
    pub filtered_image: Option<Arc<RenderImage>>,
    pub raw_size: (u32, u32),
    pub filtered_size: (u32, u32),
    pub source_size: (u32, u32),
    pub image_source_bytes: Option<u64>,
    pub image_encoded_bytes: Option<u64>,
    pub image_zoom: bool,
    pub channel_view: ChannelView,
    pub audio_waveform: Option<core::libff::AudioWaveformSummary>,
    pub audio_muted: Arc<AtomicBool>,
    pub audio_ab_original: Arc<AtomicBool>,
    pub audio_flush_req: Arc<AtomicBool>,
    pub audio_clock_ts: Arc<Mutex<Option<f64>>>,
    pub audio_error: Option<String>,
    /// `true` when playing original media directly in Theater (e.g. from queue ▶ or test clip).
    pub playback_raw_only: bool,
    /// Optional temporary media override (such as an encoded 5s test clip) played inside Theater.
    pub playback_override: Option<PlaybackOverride>,
    /// `None` = auto-enable Before/After split when edits exist (always on for Image); `Some(v)` = user override.
    pub split_override: Option<bool>,
    pub split_ratio: f32,
    pub dragging_split: bool,
    pub dragging_timeline: Option<ScrubTarget>,
    /// Interactive visual crop overlay on the preview stage (syncs live to `settings.crop`).
    pub crop_edit_mode: bool,
    /// Action/Title safe frame (90% / 80%) & rule-of-thirds overlay on the preview stage.
    pub safe_frame: bool,
    pub dragging_crop: Option<CropDragHandle>,
    pub crop_drag_origin: Option<(Point<Pixels>, core::Crop)>,
    /// Built-in Source vs Exported Output A/B compare mode in Theater preview.
    pub compare_output: Option<CompareOutputState>,
    pub playing: bool,
    pub loading_since: Option<Instant>,
    pub crop_detecting: bool,
    pub test_clip_busy: bool,
    pub test_clip_path: Option<PathBuf>,
    pub test_clip_info: Option<String>,
    pub error: Option<String>,
    /// Separate `[inline, theater]` measured bounds so opening Theater modal never ping-pongs with the background preview stage.
    pub stage_bounds: [Rc<Cell<Bounds<Pixels>>>; 2],
    pub timeline_bounds: [Rc<Cell<Bounds<Pixels>>>; 2],
}

impl Default for PreviewState {
    fn default() -> Self {
        Self {
            expanded: true,
            target_row: None,
            target_path: None,
            target_file_exists: false,
            signature: 0,
            stream_settings_sig: 0,
            audio_waveform_sig: 0,
            request_serial: 0,
            audio_serial: 0,
            cancel: None,
            stream_cancel: None,
            audio_cancel: None,
            audio_waveform_cancel: None,
            debounce_task: None,
            audio_waveform_task: None,
            play_task: None,
            timestamp: 0.,
            duration: 0.,
            raw_image: None,
            filtered_image: None,
            raw_size: (0, 0),
            filtered_size: (0, 0),
            source_size: (0, 0),
            image_source_bytes: None,
            image_encoded_bytes: None,
            image_zoom: false,
            channel_view: ChannelView::Color,
            audio_waveform: None,
            audio_muted: Arc::new(AtomicBool::new(false)),
            audio_ab_original: Arc::new(AtomicBool::new(false)),
            audio_flush_req: Arc::new(AtomicBool::new(false)),
            audio_clock_ts: Arc::new(Mutex::new(None)),
            audio_error: None,
            playback_raw_only: false,
            playback_override: None,
            split_override: None,
            split_ratio: 0.5,
            dragging_split: false,
            dragging_timeline: None,
            crop_edit_mode: false,
            safe_frame: false,
            dragging_crop: None,
            crop_drag_origin: None,
            compare_output: None,
            playing: false,
            loading_since: None,
            crop_detecting: false,
            test_clip_busy: false,
            test_clip_path: None,
            test_clip_info: None,
            error: None,
            stage_bounds: [
                Rc::new(Cell::new(Bounds::default())),
                Rc::new(Cell::new(Bounds::default())),
            ],
            timeline_bounds: [
                Rc::new(Cell::new(Bounds::default())),
                Rc::new(Cell::new(Bounds::default())),
            ],
        }
    }
}

/// Encode tightly packed top-down BGRA pixels into a 32-bit uncompressed Windows BMP buffer.
/// Takes microseconds with zero external dependencies and decodes cleanly via GPUI's `Image`.
pub(super) fn bmp_bytes_from_bgra(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || bgra.len() < expected {
        return None;
    }
    let file_size = 54u32.checked_add(expected as u32)?;
    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(expected as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&bgra[..expected]);
    Some(out)
}

fn apply_channel_view_bgra<'a>(
    width: u32,
    height: u32,
    bgra: &'a [u8],
    view: ChannelView,
) -> Cow<'a, [u8]> {
    if view == ChannelView::Color {
        return Cow::Borrowed(bgra);
    }
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let p = (y * w + x) * 4;
            if p + 3 >= bgra.len() {
                continue;
            }
            let (b, g, r, a) = (bgra[p], bgra[p + 1], bgra[p + 2], bgra[p + 3]);
            match view {
                ChannelView::Color => {
                    out[p] = b;
                    out[p + 1] = g;
                    out[p + 2] = r;
                    out[p + 3] = a;
                }
                ChannelView::AlphaChecker => {
                    let tile = ((x / 10) + (y / 10)) & 1;
                    let bg = if tile == 0 { 222u16 } else { 176u16 };
                    let av = u16::from(a);
                    let inv = 255 - av;
                    out[p] = ((u16::from(b) * av + bg * inv) / 255) as u8;
                    out[p + 1] = ((u16::from(g) * av + bg * inv) / 255) as u8;
                    out[p + 2] = ((u16::from(r) * av + bg * inv) / 255) as u8;
                    out[p + 3] = 255;
                }
                ChannelView::AlphaGray => {
                    out[p] = a;
                    out[p + 1] = a;
                    out[p + 2] = a;
                    out[p + 3] = 255;
                }
                ChannelView::Red => {
                    out[p] = r;
                    out[p + 1] = r;
                    out[p + 2] = r;
                    out[p + 3] = 255;
                }
                ChannelView::Green => {
                    out[p] = g;
                    out[p + 1] = g;
                    out[p + 2] = g;
                    out[p + 3] = 255;
                }
                ChannelView::Blue => {
                    out[p] = b;
                    out[p + 1] = b;
                    out[p + 2] = b;
                    out[p + 3] = 255;
                }
            }
        }
    }
    Cow::Owned(out)
}

fn render_image_from_frame_with_svg(
    frame: &core::libff::PreviewFrame,
    view: ChannelView,
    svg_renderer: gpui_kit::SvgRenderer,
) -> Option<Arc<RenderImage>> {
    let mapped = apply_channel_view_bgra(frame.width, frame.height, &frame.bgra, view);
    let bytes = bmp_bytes_from_bgra(frame.width, frame.height, &mapped)?;
    let image = Image::from_bytes(ImageFormat::Bmp, bytes);
    image.to_image_data(svg_renderer).ok()
}

fn render_image_from_frame(
    frame: &core::libff::PreviewFrame,
    view: ChannelView,
    cx: &App,
) -> Option<Arc<RenderImage>> {
    render_image_from_frame_with_svg(frame, view, cx.svg_renderer())
}

struct RenderedPreviewPair {
    raw_image: Option<Arc<RenderImage>>,
    filtered_image: Option<Arc<RenderImage>>,
    raw_size: (u32, u32),
    filtered_size: (u32, u32),
    source_size: (u32, u32),
    timestamp_seconds: f64,
}

#[derive(Clone, Copy)]
struct AudioClockAnchor {
    loop_epoch: u64,
    tail_pts: f64,
    tail_pushed_frames: u64,
    speed: f64,
}

#[derive(Default)]
struct LiveAudioClockState {
    anchor: Option<AudioClockAnchor>,
    #[cfg(windows)]
    wasapi: Option<ffcraft_windows_process::WasapiClock>,
    sample_rate: u32,
}

impl LiveAudioClockState {
    fn sample(&self) -> Option<core::libff::AudioClockSample> {
        let anchor = self.anchor?;
        #[cfg(windows)]
        if let Some(ref clock) = self.wasapi {
            let rate = self.sample_rate.max(8_000) as f64;
            let unplayed_frames =
                (anchor.tail_pushed_frames as f64 - clock.played_frames()).max(0.0);
            let unplayed_media = (unplayed_frames / rate) * anchor.speed;
            return Some(core::libff::AudioClockSample {
                loop_epoch: anchor.loop_epoch,
                audible_seconds: (anchor.tail_pts - unplayed_media).max(0.0),
            });
        }
        Some(core::libff::AudioClockSample {
            loop_epoch: anchor.loop_epoch,
            audible_seconds: anchor.tail_pts.max(0.0),
        })
    }
}

fn has_visual_edits(s: &Settings) -> bool {
    !s.stream_copy && (s.has_dimension_edits() || s.has_filter_edits())
}

fn has_audio_edits(s: &Settings) -> bool {
    !s.stream_copy
        && s.audio != core::Audio::Remove
        && s.audio != core::Audio::Copy
        && (s.audio_gain_db.abs() > 0.05
            || s.audio_normalize
            || s.audio_compress
            || s.audio_remove_vocals
            || s.audio_delay_ms != 0
            || s.audio_mixdown != core::AudioMixdown::Original
            || s.audio_sample_rate != 0
            || (s.speed - 1.0).abs() > 0.005
            || s.audio_fade_in > 0.01
            || s.audio_fade_out > 0.01
            || s.audio_trim_silence)
}

fn audio_settings_signature(path: &std::path::Path, s: &Settings) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    s.stream_copy.hash(&mut h);
    std::mem::discriminant(&s.audio).hash(&mut h);
    (s.audio_gain_db * 100.).round().to_bits().hash(&mut h);
    s.audio_normalize.hash(&mut h);
    s.audio_compress.hash(&mut h);
    s.audio_remove_vocals.hash(&mut h);
    s.audio_delay_ms.hash(&mut h);
    std::mem::discriminant(&s.audio_mixdown).hash(&mut h);
    s.audio_sample_rate.hash(&mut h);
    (s.speed * 100.).round().to_bits().hash(&mut h);
    (s.audio_fade_in * 100.).round().to_bits().hash(&mut h);
    (s.audio_fade_out * 100.).round().to_bits().hash(&mut h);
    s.audio_trim_silence.hash(&mut h);
    (s.audio_silence_threshold_db * 10.)
        .round()
        .to_bits()
        .hash(&mut h);
    h.finish()
}

fn visual_settings_signature(path: &std::path::Path, s: &Settings, max_dim: u32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    max_dim.hash(&mut h);
    s.stream_copy.hash(&mut h);
    if matches!(s.format, Format::Jpeg | Format::Png | Format::Webp) {
        std::mem::discriminant(&s.format).hash(&mut h);
        s.png_level.hash(&mut h);
        if let core::Goal::Quality(q) = s.goal {
            q.hash(&mut h);
        }
    }
    s.max_width.hash(&mut h);
    s.max_height.hash(&mut h);
    s.crop.top.hash(&mut h);
    s.crop.bottom.hash(&mut h);
    s.crop.left.hash(&mut h);
    s.crop.right.hash(&mut h);
    std::mem::discriminant(&s.rotation).hash(&mut h);
    s.flip_h.hash(&mut h);
    s.flip_v.hash(&mut h);
    std::mem::discriminant(&s.deinterlace).hash(&mut h);
    std::mem::discriminant(&s.denoise).hash(&mut h);
    std::mem::discriminant(&s.sharpen).hash(&mut h);
    s.deband.hash(&mut h);
    s.grayscale.hash(&mut h);
    (s.brightness * 1000.).round().to_bits().hash(&mut h);
    (s.contrast * 1000.).round().to_bits().hash(&mut h);
    (s.saturation * 1000.).round().to_bits().hash(&mut h);
    (s.trim_start * 20.).round().to_bits().hash(&mut h);
    s.trim_end.map(|e| (e * 20.).round().to_bits()).hash(&mut h);
    std::mem::discriminant(&s.subtitles).hash(&mut h);
    s.subtitle_burn_in.hash(&mut h);
    s.subtitle_font_size.hash(&mut h);
    s.subtitle_margin_v.hash(&mut h);
    s.subtitle_force_style.hash(&mut h);
    s.watermark_path.hash(&mut h);
    std::mem::discriminant(&s.watermark_position).hash(&mut h);
    s.watermark_margin_px.hash(&mut h);
    (s.watermark_opacity * 100.).round().to_bits().hash(&mut h);
    s.watermark_scale_percent.hash(&mut h);
    s.text_watermark.hash(&mut h);
    std::mem::discriminant(&s.text_watermark_position).hash(&mut h);
    s.text_watermark_font_size.hash(&mut h);
    s.text_watermark_color.hash(&mut h);
    (s.text_watermark_opacity * 100.)
        .round()
        .to_bits()
        .hash(&mut h);
    s.text_watermark_margin_px.hash(&mut h);
    std::mem::discriminant(&s.aspect_ratio).hash(&mut h);
    std::mem::discriminant(&s.aspect_fit_mode).hash(&mut h);
    if let Some(r) = s.blur_region {
        (r.x, r.y, r.width, r.height, r.strength, r.mosaic).hash(&mut h);
    }
    (s.video_fade_in * 100.).round().to_bits().hash(&mut h);
    (s.video_fade_out * 100.).round().to_bits().hash(&mut h);
    (s.speed * 100.).round().to_bits().hash(&mut h);
    std::mem::discriminant(&s.alpha_split).hash(&mut h);
    s.vfr_to_cfr.hash(&mut h);
    std::mem::discriminant(&s.hdr_tonemap).hash(&mut h);
    std::mem::discriminant(&s.builtin_look).hash(&mut h);
    s.lut_path.hash(&mut h);
    (s.lut_intensity * 100.).round().to_bits().hash(&mut h);
    std::mem::discriminant(&s.texture.pot_align).hash(&mut h);
    (
        s.texture.max_dimension,
        s.texture.flip_normal_y,
        s.texture.renormalize_normal,
        s.texture.premultiply_alpha,
        s.texture.unpremultiply_alpha,
        s.texture.alpha_dilation_px,
    )
        .hash(&mut h);
    // Include audio settings so active streaming playback restarts cleanly when audio filters change.
    audio_settings_signature(path, s).hash(&mut h);
    h.finish()
}

fn preview_signature(path: &std::path::Path, time_seconds: f64, s: &Settings, max_dim: u32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    visual_settings_signature(path, s, max_dim).hash(&mut h);
    ((time_seconds * 20.).round() as i64).hash(&mut h);
    h.finish()
}

fn fit_size_in_box(img_w: u32, img_h: u32, box_w: f32, box_h: f32) -> (f32, f32) {
    if img_w == 0 || img_h == 0 || box_w <= 1. || box_h <= 1. {
        return (box_w.max(1.), box_h.max(1.));
    }
    let scale = (box_w / img_w as f32).min(box_h / img_h as f32);
    (
        (img_w as f32 * scale).floor().max(1.),
        (img_h as f32 * scale).floor().max(1.),
    )
}

fn format_timecode(seconds: f64) -> String {
    let s = seconds.max(0.);
    let total_tenths = (s * 10.).round() as u64;
    let tenths = total_tenths % 10;
    let total_secs = total_tenths / 10;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}.{tenths}")
    } else {
        format!("{mins:02}:{secs:02}.{tenths}")
    }
}

fn format_bytes(bytes: u64) -> String {
    for (unit, div) in [("GiB", 1u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
        if bytes >= div {
            return format!("{:.2} {unit}", bytes as f64 / div as f64);
        }
    }
    format!("{bytes} B")
}

impl TrialWorkspace {
    fn stop_playback_stream(&mut self) {
        self.preview.playing = false;
        self.preview.play_task = None;
        if let Some(cancel) = self.preview.stream_cancel.take() {
            cancel.cancel();
        }
        if let Some(cancel) = self.preview.audio_cancel.take() {
            cancel.cancel();
        }
        self.preview.stream_settings_sig = 0;
    }

    pub(super) fn stop_preview_workers(&mut self, window: Option<&mut Window>) {
        self.stop_playback_stream();
        self.preview.debounce_task = None;
        self.preview.audio_waveform_task = None;
        if let Some(cancel) = self.preview.cancel.take() {
            cancel.cancel();
        }
        if let Some(cancel) = self.preview.audio_waveform_cancel.take() {
            cancel.cancel();
        }
        self.preview.loading_since = None;
        let old_raw = self.preview.raw_image.take();
        let old_flt = self.preview.filtered_image.take();
        if let Some(window) = window {
            let shared = match (&old_raw, &old_flt) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if let Some(old) = old_raw {
                let _ = window.drop_image(old);
            }
            if !shared && let Some(old) = old_flt {
                let _ = window.drop_image(old);
            }
        }
    }

    pub(super) fn cleanup_test_clip(&mut self) {
        if let Some(path) = self.preview.test_clip_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn selected_preview_row(&self) -> Option<(u64, PathBuf, core::MediaInfo, Mode, PreviewKind)> {
        let id = self.selected?;
        let row = self
            .rows
            .iter()
            .find(|r| r.id == id && r.mode == self.mode)?;
        let kind = if row.mode == Mode::Pdf {
            PreviewKind::Pdf
        } else if row.mode == Mode::Image {
            PreviewKind::Image
        } else if row.mode == Mode::Audio || !row.info.has_video {
            if row.info.has_audio || row.mode == Mode::Audio {
                PreviewKind::Audio
            } else {
                return None;
            }
        } else {
            PreviewKind::Video
        };
        Some((row.id, row.input.clone(), row.info.clone(), row.mode, kind))
    }

    fn preview_is_theater_open(&self) -> bool {
        self.sheet.as_ref().is_some_and(|s| s.is_preview_theater())
    }

    fn apply_preview_pair(
        &mut self,
        pair: &core::libff::PreviewPair,
        window: &mut Window,
        cx: &App,
    ) {
        let ch = self.preview.channel_view;
        let raw_img = render_image_from_frame(&pair.raw, ch, cx);
        let flt_img = if pair.filtered.bgra.is_empty()
            || (pair.raw.width == pair.filtered.width
                && pair.raw.height == pair.filtered.height
                && pair.raw.bgra == pair.filtered.bgra)
        {
            raw_img.clone()
        } else {
            render_image_from_frame(&pair.filtered, ch, cx)
        };
        let old_raw = self.preview.raw_image.replace_opt(raw_img);
        let old_flt = self.preview.filtered_image.replace_opt(flt_img);
        let shared = match (&old_raw, &old_flt) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if let Some(old) = old_raw {
            let _ = window.drop_image(old);
        }
        if !shared && let Some(old) = old_flt {
            let _ = window.drop_image(old);
        }
        self.preview.raw_size = (pair.raw.width, pair.raw.height);
        self.preview.filtered_size = (pair.filtered.width, pair.filtered.height);
        self.preview.source_size = (pair.raw.source_width, pair.raw.source_height);
        if pair.source_bytes.is_some() {
            self.preview.image_source_bytes = pair.source_bytes;
        }
        if pair.encoded_bytes.is_some() {
            self.preview.image_encoded_bytes = pair.encoded_bytes;
        }
        self.preview.error = None;
    }

    /// Synchronize preview state with the currently selected row and active settings.
    pub(super) fn sync_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row_id, path, info, _mode, kind)) = self.selected_preview_row() else {
            if self.preview.target_row.is_some() {
                self.stop_preview_workers(Some(window));
                self.preview.target_row = None;
                self.preview.target_path = None;
                self.preview.target_file_exists = false;
                self.preview.signature = 0;
                self.preview.audio_waveform_sig = 0;
                self.preview.audio_waveform = None;
                self.preview.image_source_bytes = None;
                self.preview.image_encoded_bytes = None;
                self.preview.duration = 0.;
                self.preview.timestamp = 0.;
                self.preview.error = None;
                self.preview.audio_error = None;
            }
            return;
        };

        let settings = self.current().clone();
        let row_changed = self.preview.target_row != Some(row_id)
            || self.preview.target_path.as_ref() != Some(&path);
        if row_changed {
            self.stop_preview_workers(Some(window));
            self.preview.target_row = Some(row_id);
            self.preview.target_path = Some(path.clone());
            self.preview.duration = info.duration.max(0.);
            self.preview.timestamp = if info.duration > 0.2 {
                settings
                    .trim_start
                    .clamp(0., (info.duration - 0.05).max(0.))
            } else {
                0.
            };
            self.preview.source_size = (info.width, info.height);
            self.preview.raw_size = (0, 0);
            self.preview.filtered_size = (0, 0);
            self.preview.image_source_bytes = None;
            self.preview.image_encoded_bytes = None;
            self.preview.image_zoom = false;
            self.preview.audio_waveform = None;
            self.preview.audio_waveform_sig = 0;
            self.preview.signature = 0;
            self.preview.error = None;
            self.preview.audio_error = None;
            self.preview.test_clip_info = None;
            self.preview.compare_output = None;
            self.preview.crop_edit_mode = false;
            self.preview.dragging_crop = None;
            self.preview.crop_drag_origin = None;
            self.preview.target_file_exists = path.is_file();
        } else if info.duration > 0. && (self.preview.duration - info.duration).abs() > 0.05 {
            self.preview.duration = info.duration;
        }

        let visible = self.preview.expanded || self.preview_is_theater_open();
        if !visible {
            if self.preview.playing {
                self.stop_playback_stream();
            }
            return;
        }
        if !self.preview.target_file_exists {
            return;
        }

        if kind == PreviewKind::Audio {
            let wf_sig = audio_settings_signature(&path, &settings);
            if wf_sig != self.preview.audio_waveform_sig {
                self.preview.audio_waveform_sig = wf_sig;
                let delay = if row_changed {
                    Duration::from_millis(0)
                } else {
                    Duration::from_millis(90)
                };
                self.schedule_audio_waveform(path.clone(), settings.clone(), delay, window, cx);
            }
            if self.preview.playing {
                if let Some(cmp) = self.preview.compare_output.clone() {
                    let play_path = if cmp.play_output && cmp.path.is_file() {
                        cmp.path
                    } else {
                        path.clone()
                    };
                    let cmp_settings = Settings::new(Mode::Media);
                    let sig = visual_settings_signature(&play_path, &cmp_settings, 0);
                    if sig != self.preview.stream_settings_sig && play_path.is_file() {
                        let dur = self.preview.duration.max(info.duration).max(0.5);
                        self.start_playback_stream(
                            play_path,
                            cmp_settings,
                            kind,
                            info.has_audio,
                            0,
                            true,
                            dur,
                            window,
                            cx,
                        );
                    }
                    return;
                }
                let sig = visual_settings_signature(&path, &settings, 0);
                if sig != self.preview.stream_settings_sig {
                    let dur = self.preview.duration;
                    self.start_playback_stream(
                        path,
                        settings,
                        kind,
                        info.has_audio,
                        0,
                        true,
                        dur,
                        window,
                        cx,
                    );
                }
            }
            return;
        }

        // During smooth streaming playback, only restart the stream if visual/audio settings or theater changed.
        if self.preview.playing {
            if let Some(cmp) = self.preview.compare_output.clone() {
                let play_path = if cmp.play_output && cmp.path.is_file() {
                    cmp.path
                } else {
                    path.clone()
                };
                if kind != PreviewKind::Image && kind != PreviewKind::Pdf && play_path.is_file() {
                    let cmp_settings = Settings::new(Mode::Media);
                    let stream_dim = 1280;
                    let sig = visual_settings_signature(&play_path, &cmp_settings, stream_dim);
                    if sig != self.preview.stream_settings_sig {
                        let dur = self.preview.duration.max(info.duration).max(0.5);
                        self.start_playback_stream(
                            play_path,
                            cmp_settings,
                            kind,
                            info.has_audio,
                            stream_dim,
                            true,
                            dur,
                            window,
                            cx,
                        );
                    }
                }
                return;
            }
            if let Some(ov) = self.preview.playback_override.clone() {
                let ov_settings = Settings::new(Mode::Media);
                let stream_dim = 1280;
                let sig = visual_settings_signature(&ov.path, &ov_settings, stream_dim);
                if sig != self.preview.stream_settings_sig {
                    self.start_playback_stream(
                        ov.path,
                        ov_settings,
                        PreviewKind::Video,
                        ov.has_audio,
                        stream_dim,
                        true,
                        ov.duration,
                        window,
                        cx,
                    );
                }
                return;
            }
            let raw_only = self.preview.playback_raw_only || !has_visual_edits(&settings);
            let stream_dim = if self.preview_is_theater_open() {
                if raw_only { 1280 } else { 960 }
            } else {
                640
            };
            let settings_sig = visual_settings_signature(&path, &settings, stream_dim);
            if settings_sig != self.preview.stream_settings_sig {
                let dur = self.preview.duration;
                self.start_playback_stream(
                    path,
                    settings,
                    kind,
                    info.has_audio,
                    stream_dim,
                    raw_only,
                    dur,
                    window,
                    cx,
                );
            }
            return;
        }

        let max_dim = if kind == PreviewKind::Image && self.preview.image_zoom {
            1440
        } else if self.preview_is_theater_open() {
            1120
        } else {
            760
        };
        let compare_path = self
            .preview
            .compare_output
            .as_ref()
            .filter(|c| c.path.is_file())
            .map(|c| c.path.clone());
        let mut sig = preview_signature(&path, self.preview.timestamp, &settings, max_dim);
        if let Some(cmp_p) = &compare_path {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            sig.hash(&mut h);
            "compare".hash(&mut h);
            cmp_p.hash(&mut h);
            sig = h.finish();
        }
        if sig == self.preview.signature {
            return;
        }
        self.preview.signature = sig;
        let delay = if row_changed || compare_path.is_some() {
            Duration::from_millis(0)
        } else if kind == PreviewKind::Image {
            Duration::from_millis(120)
        } else {
            Duration::from_millis(65)
        };
        self.schedule_preview_render(
            path,
            self.preview.timestamp,
            settings,
            max_dim,
            delay,
            window,
            cx,
        );
    }

    fn schedule_audio_waveform(
        &mut self,
        path: PathBuf,
        settings: Settings,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        if let Some(prev) = self.preview.audio_waveform_cancel.take() {
            prev.cancel();
        }
        self.preview.audio_serial += 1;
        let serial = self.preview.audio_serial;
        let cancel = core::libff::CancellationToken::default();
        self.preview.audio_waveform_cancel = Some(cancel.clone());
        self.preview.loading_since = Some(Instant::now());

        self.preview.audio_waveform_task = Some(cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            if cancel.is_cancelled() {
                return;
            }
            let cancel_bg = cancel.clone();
            let analyzed = cx
                .background_executor()
                .spawn(async move {
                    core::analyze_audio_preview(&engine, &path, &settings, 120, &cancel_bg)
                })
                .await;
            if cancel.is_cancelled() {
                return;
            }
            let _ = this.update_in(cx, |this, _, cx| {
                if this.preview.audio_serial != serial {
                    return;
                }
                this.preview.loading_since = None;
                match analyzed {
                    Ok(summary) => {
                        if summary.duration_seconds > 0.1 {
                            this.preview.duration = summary.duration_seconds;
                        }
                        this.preview.audio_waveform = Some(summary);
                        this.preview.error = None;
                    }
                    Err(err) => {
                        this.preview.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_preview_render(
        &mut self,
        path: PathBuf,
        timestamp: f64,
        settings: Settings,
        max_dim: u32,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        if let Some(prev) = self.preview.cancel.take() {
            prev.cancel();
        }
        self.preview.request_serial += 1;
        let serial = self.preview.request_serial;
        let cancel = core::libff::CancellationToken::default();
        self.preview.cancel = Some(cancel.clone());
        self.preview.loading_since = Some(Instant::now());

        self.preview.debounce_task = Some(cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            if cancel.is_cancelled() {
                return;
            }
            let compare_target = this
                .read_with(cx, |this, _| this.preview.compare_output.clone())
                .ok()
                .flatten()
                .filter(|c| c.path.is_file());
            let cancel_bg = cancel.clone();
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    if let Some(cmp) = compare_target {
                        let decode_one = |p: &std::path::Path| -> std::result::Result<
                            core::libff::PreviewFrame,
                            String,
                        > {
                            let ext = p
                                .extension()
                                .and_then(|s| s.to_str())
                                .map(|s| s.to_ascii_lowercase())
                                .unwrap_or_default();
                            if ext == "pdf" {
                                engine
                                    .render_pdf_preview(p, 1, max_dim)
                                    .map_err(|e| e.to_string())
                            } else if matches!(
                                ext.as_str(),
                                "svg"
                                    | "icns"
                                    | "ico"
                                    | "cur"
                                    | "qoi"
                                    | "dds"
                                    | "ktx2"
                                    | "dxt5lz4"
                                    | "tga"
                                    | "bmp"
                                    | "tiff"
                                    | "tif"
                                    | "avif"
                                    | "jxr"
                                    | "wdp"
                                    | "hdp"
                            ) {
                                core::ensure_platform_image_decoders();
                                core::libff::render_raster_preview(p, max_dim)
                                    .map_err(|e| e.to_string())
                            } else {
                                let mut pass = Settings::new(Mode::Media);
                                pass.format = Format::Mp4;
                                core::render_preview_pair(
                                    &engine, p, timestamp, &pass, max_dim, &cancel_bg,
                                )
                                .map(|pair| pair.raw)
                            }
                        };
                        let raw = decode_one(&path)?;
                        let filtered = decode_one(&cmp.path)?;
                        let source_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
                        return Ok(core::libff::PreviewPair {
                            raw,
                            filtered,
                            source_bytes,
                            encoded_bytes: Some(cmp.bytes),
                        });
                    }
                    let ext = path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    if ext == "pdf" {
                        let frame = engine
                            .render_pdf_preview(&path, 1, max_dim)
                            .map_err(|e| e.to_string())?;
                        let source_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
                        Ok(core::libff::PreviewPair {
                            raw: frame.clone(),
                            filtered: frame,
                            source_bytes,
                            encoded_bytes: None,
                        })
                    } else if matches!(
                        ext.as_str(),
                        "svg"
                            | "icns"
                            | "ico"
                            | "cur"
                            | "qoi"
                            | "tga"
                            | "dds"
                            | "ktx2"
                            | "dxt5lz4"
                            | "jxr"
                            | "wdp"
                            | "hdp"
                    ) {
                        core::ensure_platform_image_decoders();
                        let raw = core::libff::render_raster_preview(&path, max_dim)
                            .map_err(|e| e.to_string())?;
                        let source_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
                        // For image exports, also encode a temporary preview copy so Before/After
                        // split and real byte-size comparison work natively for JXR/SVG/TGA/DDS/etc.
                        let mut filtered = raw.clone();
                        let mut encoded_bytes = None;
                        if settings.format.mode() == Mode::Image
                            && !matches!(settings.format, Format::Ico | Format::Icns)
                        {
                            let tmp_dir = std::env::temp_dir();
                            let out_ext = settings.format.extension();
                            let uniq = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_nanos())
                                .unwrap_or(0);
                            let tmp_out = tmp_dir.join(format!("ffcraft-rprev-{uniq}.{out_ext}"));
                            let cancel_core = core::Cancellation::default();
                            if let Ok(core::Outcome::Completed { bytes, .. }) =
                                core::process_raster_image_native(
                                    &engine,
                                    &path,
                                    &tmp_out,
                                    &settings,
                                    &cancel_core,
                                    |_| {},
                                )
                            {
                                encoded_bytes = Some(bytes);
                                if let Ok(dec) =
                                    core::libff::render_raster_preview(&tmp_out, max_dim)
                                {
                                    filtered = dec;
                                }
                            }
                            let _ = std::fs::remove_file(&tmp_out);
                        }
                        Ok(core::libff::PreviewPair {
                            raw,
                            filtered,
                            source_bytes,
                            encoded_bytes,
                        })
                    } else if matches!(
                        settings.format,
                        Format::Ico
                            | Format::Icns
                            | Format::Avif
                            | Format::Jxr
                            | Format::Bmp
                            | Format::Tiff
                            | Format::Tga
                            | Format::Qoi
                            | Format::Dds
                            | Format::Ktx2
                    ) {
                        core::ensure_platform_image_decoders();
                        if let Ok(raw) = core::libff::render_raster_preview(&path, max_dim) {
                            let source_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
                            let mut filtered = raw.clone();
                            let mut encoded_bytes = None;
                            if !matches!(settings.format, Format::Ico | Format::Icns) {
                                let tmp_dir = std::env::temp_dir();
                                let out_ext = settings.format.extension();
                                let uniq = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_nanos())
                                    .unwrap_or(0);
                                let tmp_out =
                                    tmp_dir.join(format!("ffcraft-rprev-{uniq}.{out_ext}"));
                                let cancel_core = core::Cancellation::default();
                                if let Ok(core::Outcome::Completed { bytes, .. }) =
                                    core::process_raster_image_native(
                                        &engine,
                                        &path,
                                        &tmp_out,
                                        &settings,
                                        &cancel_core,
                                        |_| {},
                                    )
                                {
                                    encoded_bytes = Some(bytes);
                                    if let Ok(dec) =
                                        core::libff::render_raster_preview(&tmp_out, max_dim)
                                    {
                                        filtered = dec;
                                    }
                                }
                                let _ = std::fs::remove_file(&tmp_out);
                            }
                            Ok(core::libff::PreviewPair {
                                raw,
                                filtered,
                                source_bytes,
                                encoded_bytes,
                            })
                        } else {
                            let mut passthrough = settings.clone();
                            passthrough.format = Format::Png;
                            core::render_preview_pair(
                                &engine,
                                &path,
                                0.0,
                                &passthrough,
                                max_dim,
                                &cancel_bg,
                            )
                        }
                    } else if settings.format == Format::Pdf {
                        // In PDF mode, image inputs (for FromImages / Merge) preview directly as
                        // untouched JPEG frames instead of falling through to MP4 video encoding.
                        let mut passthrough = Settings::new(Mode::Image);
                        passthrough.format = Format::Jpeg;
                        passthrough.goal = core::Goal::Quality(92);
                        core::render_preview_pair(
                            &engine,
                            &path,
                            0.0,
                            &passthrough,
                            max_dim,
                            &cancel_bg,
                        )
                    } else {
                        core::render_preview_pair(
                            &engine, &path, timestamp, &settings, max_dim, &cancel_bg,
                        )
                    }
                })
                .await;
            if cancel.is_cancelled() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if this.preview.request_serial != serial {
                    return;
                }
                this.preview.loading_since = None;
                match rendered {
                    Ok(pair) => {
                        this.apply_preview_pair(&pair, window, cx);
                    }
                    Err(err) => {
                        this.preview.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn start_playback_stream(
        &mut self,
        path: PathBuf,
        settings: Settings,
        kind: PreviewKind,
        has_audio: bool,
        max_dim: u32,
        raw_only: bool,
        media_duration: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        if let Some(prev) = self.preview.stream_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.preview.audio_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.preview.cancel.take() {
            prev.cancel();
        }
        self.preview.debounce_task = None;
        self.preview.loading_since = None;
        self.preview.audio_error = None;
        self.preview.audio_flush_req.store(true, Ordering::Relaxed);

        let dur = media_duration.max(0.1);
        let (trim_in, trim_out) = if raw_only && self.preview.playback_raw_only {
            (0.0, dur)
        } else {
            let t_in = settings.trim_start.clamp(0., (dur - 0.1).max(0.));
            let t_out = settings.trim_end.unwrap_or(dur).clamp(t_in + 0.1, dur);
            (t_in, t_out)
        };
        let start = if self.preview.timestamp >= trim_in && self.preview.timestamp < trim_out - 0.1
        {
            self.preview.timestamp
        } else {
            trim_in
        };

        let cancel = core::libff::CancellationToken::default();
        self.preview.stream_cancel = Some(cancel.clone());
        self.preview.stream_settings_sig = visual_settings_signature(&path, &settings, max_dim);
        self.preview.playing = true;
        if let Ok(mut clock) = self.preview.audio_clock_ts.lock() {
            *clock = None;
        }

        // Start native WASAPI audio playback thread when media contains audio and audio is not removed.
        let want_audio = (kind == PreviewKind::Audio || has_audio)
            && (raw_only && self.preview.playback_raw_only
                || (settings.audio != core::Audio::Remove && settings.format != Format::Gif));
        let audio_done = Arc::new(AtomicBool::new(!want_audio));
        let live_audio_clock = Arc::new(Mutex::new(LiveAudioClockState {
            anchor: None,
            #[cfg(windows)]
            wasapi: None,
            sample_rate: 48_000,
        }));
        let clock_reader = live_audio_clock.clone();
        let sync_bridge = want_audio.then(|| {
            Arc::new(core::libff::PreviewSyncBridge::with_audio_clock(
                move || clock_reader.lock().ok().and_then(|g| g.sample()),
            ))
        });

        if want_audio {
            let audio_cancel = core::libff::CancellationToken::default();
            self.preview.audio_cancel = Some(audio_cancel.clone());
            let engine_a = engine.clone();
            let path_a = path.clone();
            let settings_a = if raw_only && self.preview.playback_raw_only {
                Settings::new(Mode::Media)
            } else {
                settings.clone()
            };
            let muted_flag = self.preview.audio_muted.clone();
            let ab_orig_flag = self.preview.audio_ab_original.clone();
            let flush_flag = self.preview.audio_flush_req.clone();
            let clock_ts = self.preview.audio_clock_ts.clone();
            let clock_state = live_audio_clock.clone();
            let bridge_a = sync_bridge.clone();
            let is_audio_only = kind == PreviewKind::Audio;
            let audio_done_w = audio_done.clone();
            let _ = thread::Builder::new()
                .name("libff-preview-wasapi".into())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    #[cfg(windows)]
                    let player = ffcraft_windows_process::WasapiPlayer::open(48_000, 2).ok();
                    #[cfg(windows)]
                    if let Some(ref p) = player
                        && let Ok(mut st) = clock_state.lock()
                    {
                        st.wasapi = Some(p.clock());
                        st.sample_rate = p.sample_rate();
                    }
                    let stop_atomic = Arc::new(AtomicBool::new(false));
                    let mut current_epoch = 0u64;
                    let _ = core::stream_audio_preview(
                        &engine_a,
                        &path_a,
                        start,
                        Some(trim_out),
                        &settings_a,
                        &audio_cancel,
                        &mut |chunk| {
                            if audio_cancel.is_cancelled() {
                                stop_atomic.store(true, Ordering::Relaxed);
                                return false;
                            }
                            if chunk.loop_epoch != current_epoch {
                                // Before starting a new loop iteration, let the tail of the previous
                                // loop finish draining from the WASAPI buffer cleanly.
                                #[cfg(windows)]
                                if current_epoch > 0
                                    && let Some(ref p) = player
                                {
                                    let drain_start = Instant::now();
                                    while !audio_cancel.is_cancelled()
                                        && p.buffered_seconds() > 0.025
                                        && drain_start.elapsed() < Duration::from_millis(600)
                                    {
                                        thread::sleep(Duration::from_millis(4));
                                    }
                                    if audio_cancel.is_cancelled() {
                                        stop_atomic.store(true, Ordering::Relaxed);
                                        return false;
                                    }
                                }
                                current_epoch = chunk.loop_epoch;
                                if let Some(ref bridge) = bridge_a {
                                    bridge
                                        .audio_ready_epoch
                                        .store(current_epoch, Ordering::Release);
                                    if !is_audio_only {
                                        let barrier_start = Instant::now();
                                        while !audio_cancel.is_cancelled()
                                            && !bridge.video_ended.load(Ordering::Acquire)
                                            && bridge.video_ready_epoch.load(Ordering::Acquire)
                                                < current_epoch
                                            && barrier_start.elapsed() < Duration::from_millis(1800)
                                        {
                                            thread::sleep(Duration::from_millis(4));
                                        }
                                        if audio_cancel.is_cancelled() {
                                            stop_atomic.store(true, Ordering::Relaxed);
                                            return false;
                                        }
                                    }
                                }
                            }
                            let use_orig = raw_only || ab_orig_flag.load(Ordering::Relaxed);
                            let pcm = if use_orig || chunk.filtered_f32.is_empty() {
                                &chunk.raw_f32
                            } else {
                                &chunk.filtered_f32
                            };
                            let speed = if use_orig
                                || settings_a.stream_copy
                                || !settings_a.speed.is_finite()
                            {
                                1.0
                            } else {
                                settings_a.speed.clamp(0.25, 4.0)
                            };
                            let ch = usize::from(chunk.channels.max(1));
                            let rate = f64::from(chunk.sample_rate.max(8_000));
                            #[cfg(windows)]
                            if let Some(ref p) = player {
                                p.set_muted(muted_flag.load(Ordering::Relaxed));
                                if flush_flag.swap(false, Ordering::Relaxed) {
                                    p.flush();
                                }
                                // Push in 20ms slices for tight A/V clock updates and instant seek/mute response.
                                let slice_len = 960 * ch;
                                let mut frames_so_far = 0u64;
                                for piece in pcm.chunks(slice_len) {
                                    if audio_cancel.is_cancelled() {
                                        stop_atomic.store(true, Ordering::Relaxed);
                                        return false;
                                    }
                                    p.set_muted(muted_flag.load(Ordering::Relaxed));
                                    if flush_flag.swap(false, Ordering::Relaxed) {
                                        p.flush();
                                    }
                                    if !p.push_interleaved_f32(piece, &stop_atomic) {
                                        return false;
                                    }
                                    frames_so_far += (piece.len() / ch) as u64;
                                    let tail_pts = chunk.timestamp_seconds
                                        + (frames_so_far as f64 / rate) * speed;
                                    let pushed_frames = p.pushed_frames();
                                    let audible = if let Ok(mut st) = clock_state.lock() {
                                        st.anchor = Some(AudioClockAnchor {
                                            loop_epoch: current_epoch,
                                            tail_pts,
                                            tail_pushed_frames: pushed_frames,
                                            speed,
                                        });
                                        st.sample().map(|s| s.audible_seconds)
                                    } else {
                                        None
                                    };
                                    if let Some(a_ts) = audible
                                        && let Ok(mut ts) = clock_ts.lock()
                                    {
                                        *ts = Some(a_ts);
                                    }
                                }
                            } else {
                                // Fallback timing if no active Windows audio endpoint exists
                                if let Ok(mut st) = clock_state.lock() {
                                    st.anchor = Some(AudioClockAnchor {
                                        loop_epoch: current_epoch,
                                        tail_pts: chunk.timestamp_seconds,
                                        tail_pushed_frames: 0,
                                        speed,
                                    });
                                }
                                if let Ok(mut ts) = clock_ts.lock() {
                                    *ts = Some(chunk.timestamp_seconds);
                                }
                                let dur_ms = (pcm.len() as f64 / (rate * ch as f64) * 1000.0)
                                    .max(5.0) as u64;
                                thread::sleep(Duration::from_millis(dur_ms.min(60)));
                            }
                            #[cfg(not(windows))]
                            {
                                let _ = (&muted_flag, &flush_flag, &stop_atomic);
                                if let Ok(mut st) = clock_state.lock() {
                                    st.anchor = Some(AudioClockAnchor {
                                        loop_epoch: current_epoch,
                                        tail_pts: chunk.timestamp_seconds,
                                        tail_pushed_frames: 0,
                                        speed,
                                    });
                                }
                                if let Ok(mut ts) = clock_ts.lock() {
                                    *ts = Some(chunk.timestamp_seconds);
                                }
                                let dur_ms = (pcm.len() as f64 / (rate * ch as f64) * 1000.0)
                                    .max(5.0) as u64;
                                thread::sleep(Duration::from_millis(dur_ms.min(60)));
                            }
                            !audio_cancel.is_cancelled()
                        },
                    );
                    if let Some(ref bridge) = bridge_a {
                        bridge.audio_ended.store(true, Ordering::Release);
                    }
                    audio_done_w.store(true, Ordering::Relaxed);
                });
        }

        if kind == PreviewKind::Audio {
            let clock_ui = live_audio_clock.clone();
            self.preview.play_task = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                    if cancel.is_cancelled() {
                        break;
                    }
                    let ts = clock_ui
                        .lock()
                        .ok()
                        .and_then(|g| g.sample().map(|s| s.audible_seconds))
                        .unwrap_or(start);
                    let done = audio_done.load(Ordering::Relaxed);
                    let keep = this
                        .update_in(cx, |this, _, cx| {
                            if !this.preview.playing || cancel.is_cancelled() {
                                return false;
                            }
                            this.preview.timestamp = ts;
                            if done {
                                this.preview.playing = false;
                                cx.notify();
                                return false;
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            }));
            return;
        }

        // Video streaming worker: convert BGRA -> RenderImage OFF the UI main thread and place
        // the freshest frame in a 1-slot mailbox so UI presentation is a <0.05ms pointer swap.
        let latest_mailbox: Arc<Mutex<Option<RenderedPreviewPair>>> = Arc::new(Mutex::new(None));
        let video_done = Arc::new(AtomicBool::new(false));
        let mailbox_worker = latest_mailbox.clone();
        let video_done_worker = video_done.clone();
        let cancel_worker = cancel.clone();
        let svg_renderer = cx.svg_renderer();
        let channel_view = self.preview.channel_view;
        let stream_opts = core::libff::StreamPreviewOptions {
            raw_only,
            audio_clock: want_audio.then(|| self.preview.audio_clock_ts.clone()),
            sync_bridge,
        };
        let _ = thread::Builder::new()
            .name("libff-preview-stream".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = core::stream_preview_with_options(
                    &engine,
                    &path,
                    start,
                    Some(trim_out),
                    &settings,
                    max_dim,
                    &stream_opts,
                    &cancel_worker,
                    &mut |pair| {
                        if cancel_worker.is_cancelled() {
                            return false;
                        }
                        let raw_image = render_image_from_frame_with_svg(
                            &pair.raw,
                            channel_view,
                            svg_renderer.clone(),
                        );
                        let filtered_image = if pair.filtered.bgra.is_empty()
                            || (pair.raw.width == pair.filtered.width
                                && pair.raw.height == pair.filtered.height
                                && pair.raw.bgra == pair.filtered.bgra)
                        {
                            raw_image.clone()
                        } else {
                            render_image_from_frame_with_svg(
                                &pair.filtered,
                                channel_view,
                                svg_renderer.clone(),
                            )
                        };
                        let rendered = RenderedPreviewPair {
                            raw_image,
                            filtered_image,
                            raw_size: (pair.raw.width, pair.raw.height),
                            filtered_size: (pair.filtered.width, pair.filtered.height),
                            source_size: (pair.raw.source_width, pair.raw.source_height),
                            timestamp_seconds: pair.raw.timestamp_seconds,
                        };
                        if let Ok(mut slot) = mailbox_worker.lock() {
                            *slot = Some(rendered);
                        }
                        !cancel_worker.is_cancelled()
                    },
                );
                video_done_worker.store(true, Ordering::Release);
            });

        self.preview.play_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(6))
                    .await;
                if cancel.is_cancelled() {
                    break;
                }
                let latest = latest_mailbox.lock().ok().and_then(|mut g| g.take());
                let disconnected = video_done.load(Ordering::Acquire);
                if latest.is_none() && !disconnected {
                    continue;
                }
                let keep = this
                    .update_in(cx, |this, window, cx| {
                        if !this.preview.playing || cancel.is_cancelled() {
                            return false;
                        }
                        if let Some(rendered) = latest {
                            this.preview.timestamp = rendered.timestamp_seconds;
                            let old_raw = this.preview.raw_image.replace_opt(rendered.raw_image);
                            let old_flt = this
                                .preview
                                .filtered_image
                                .replace_opt(rendered.filtered_image);
                            let shared = match (&old_raw, &old_flt) {
                                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                                _ => false,
                            };
                            if let Some(old) = old_raw {
                                let _ = window.drop_image(old);
                            }
                            if !shared && let Some(old) = old_flt {
                                let _ = window.drop_image(old);
                            }
                            this.preview.raw_size = rendered.raw_size;
                            this.preview.filtered_size = rendered.filtered_size;
                            this.preview.source_size = rendered.source_size;
                            this.preview.error = None;
                            cx.notify();
                        }
                        if disconnected {
                            this.stop_playback_stream();
                            cx.notify();
                            return false;
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    pub(super) fn on_preview_theater_closed(&mut self) {
        self.stop_playback_stream();
        self.preview.playback_raw_only = false;
        self.preview.compare_output = None;
        if self.preview.playback_override.take().is_some() {
            if let Some((_, _, info, _, _)) = self.selected_preview_row() {
                self.preview.duration = info.duration.max(0.);
                self.preview.timestamp = self
                    .preview
                    .timestamp
                    .clamp(0., (self.preview.duration - 0.05).max(0.));
            }
            self.preview.signature = 0;
        } else {
            self.preview.signature = 0;
        }
    }

    pub(super) fn open_compare_in_theater(
        &mut self,
        row_id: u64,
        output_path: PathBuf,
        output_bytes: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !output_path.is_file() {
            self.notice = crate::workspace::UiMessage::translated(
                "输出文件已移动或删除，无法对比",
                "Exported file no longer exists on disk",
            );
            cx.notify();
            return;
        }
        self.details = None;
        self.stop_preview_workers(Some(window));
        self.set_selected(Some(row_id), cx);
        if let Some((_, path, info, _, _)) = self.selected_preview_row() {
            self.preview.target_row = Some(row_id);
            self.preview.target_path = Some(path.clone());
            self.preview.target_file_exists = path.is_file();
            self.preview.duration = info.duration.max(0.);
            self.preview.timestamp = 0.;
            self.preview.source_size = (info.width, info.height);
            self.preview.raw_size = (0, 0);
            self.preview.filtered_size = (0, 0);
            self.preview.image_source_bytes = Some(info.bytes);
            self.preview.image_encoded_bytes = Some(output_bytes);
            self.preview.error = None;
            self.preview.audio_error = None;
        }
        self.preview.playback_override = None;
        self.preview.playback_raw_only = false;
        self.preview.crop_edit_mode = false;
        self.preview.compare_output = Some(CompareOutputState {
            path: output_path,
            bytes: output_bytes,
            play_output: true,
        });
        self.preview.split_override = Some(true);
        self.preview.split_ratio = 0.5;
        self.preview.signature = 0;
        self.show_preview_theater(window, cx);
        cx.notify();
    }

    pub(super) fn open_source_in_theater(
        &mut self,
        row_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.details = None;
        self.set_selected(Some(row_id), cx);
        self.preview.playback_override = None;
        self.preview.playback_raw_only = true;
        self.preview.split_override = Some(false);
        self.show_preview_theater(window, cx);
        if let Some((_, path, info, _, kind)) = self.selected_preview_row()
            && kind != PreviewKind::Image
            && kind != PreviewKind::Pdf
            && path.is_file()
            && info.duration > 0.1
        {
            self.preview.target_row = Some(row_id);
            self.preview.target_path = Some(path.clone());
            self.preview.target_file_exists = true;
            self.preview.duration = info.duration.max(0.1);
            self.preview.timestamp = 0.;
            let settings = Settings::new(Mode::Media);
            let stream_dim = if kind == PreviewKind::Audio { 0 } else { 1280 };
            self.start_playback_stream(
                path,
                settings,
                kind,
                info.has_audio,
                stream_dim,
                true,
                info.duration,
                window,
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn open_test_clip_in_theater(
        &mut self,
        clip_path: PathBuf,
        clip_duration: f64,
        has_audio: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !clip_path.is_file() {
            return;
        }
        self.preview.playback_override = Some(PlaybackOverride {
            path: clip_path.clone(),
            duration: clip_duration.max(0.5),
            has_audio,
            is_test_clip: true,
        });
        self.preview.playback_raw_only = true;
        self.preview.split_override = Some(false);
        self.preview.duration = clip_duration.max(0.5);
        self.preview.timestamp = 0.;
        self.show_preview_theater(window, cx);
        let settings = Settings::new(Mode::Media);
        self.start_playback_stream(
            clip_path,
            settings,
            PreviewKind::Video,
            has_audio,
            1280,
            true,
            clip_duration.max(0.5),
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn step_preview_time(
        &mut self,
        delta: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dur = self
            .preview
            .playback_override
            .as_ref()
            .map_or(self.preview.duration, |ov| ov.duration);
        if dur <= 0.1 {
            return;
        }
        let next = (self.preview.timestamp + delta).clamp(0., (dur - 0.05).max(0.));
        self.preview.timestamp = (next * 10.).round() / 10.;
        self.preview.audio_flush_req.store(true, Ordering::Relaxed);
        if self.preview.playing {
            self.preview.stream_settings_sig = 0; // seamlessly seek active stream
            if let Some(cmp) = self.preview.compare_output.clone() {
                let play_path = if cmp.play_output && cmp.path.is_file() {
                    cmp.path
                } else if let Some((_, path, _, _, _)) = self.selected_preview_row() {
                    path
                } else {
                    return;
                };
                if let Some((_, _, info, _, kind)) = self.selected_preview_row()
                    && kind != PreviewKind::Image
                    && kind != PreviewKind::Pdf
                    && play_path.is_file()
                {
                    let dur = self.preview.duration.max(info.duration).max(0.5);
                    let stream_dim = if kind == PreviewKind::Audio { 0 } else { 1280 };
                    self.start_playback_stream(
                        play_path,
                        Settings::new(Mode::Media),
                        kind,
                        info.has_audio,
                        stream_dim,
                        true,
                        dur,
                        window,
                        cx,
                    );
                    cx.notify();
                }
                return;
            }
            if let Some(ov) = self.preview.playback_override.clone() {
                self.start_playback_stream(
                    ov.path,
                    Settings::new(Mode::Media),
                    PreviewKind::Video,
                    ov.has_audio,
                    1280,
                    true,
                    ov.duration,
                    window,
                    cx,
                );
            } else if let Some((_, path, info, _, kind)) = self.selected_preview_row() {
                let settings = self.current().clone();
                let raw_only = self.preview.playback_raw_only || !has_visual_edits(&settings);
                let stream_dim = if kind == PreviewKind::Audio {
                    0
                } else if self.preview_is_theater_open() {
                    if raw_only { 1280 } else { 960 }
                } else {
                    640
                };
                self.start_playback_stream(
                    path,
                    settings,
                    kind,
                    info.has_audio,
                    stream_dim,
                    raw_only,
                    dur,
                    window,
                    cx,
                );
            }
        } else {
            self.preview.signature = 0;
        }
        cx.notify();
    }

    pub(super) fn toggle_preview_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.playing {
            self.stop_playback_stream();
            self.preview.signature = 0; // refresh crisp paused frame at current timestamp
            cx.notify();
            return;
        }
        if let Some(cmp) = self.preview.compare_output.clone() {
            let play_path = if cmp.play_output && cmp.path.is_file() {
                cmp.path
            } else if let Some((_, path, _, _, _)) = self.selected_preview_row() {
                path
            } else {
                return;
            };
            if let Some((_, _, info, _, kind)) = self.selected_preview_row()
                && kind != PreviewKind::Image
                && kind != PreviewKind::Pdf
                && play_path.is_file()
            {
                let dur = self.preview.duration.max(info.duration).max(0.5);
                let stream_dim = if kind == PreviewKind::Audio { 0 } else { 1280 };
                self.start_playback_stream(
                    play_path,
                    Settings::new(Mode::Media),
                    kind,
                    info.has_audio,
                    stream_dim,
                    true,
                    dur,
                    window,
                    cx,
                );
                cx.notify();
            }
            return;
        }
        if let Some(ov) = self.preview.playback_override.clone() {
            if ov.path.is_file() {
                self.start_playback_stream(
                    ov.path,
                    Settings::new(Mode::Media),
                    PreviewKind::Video,
                    ov.has_audio,
                    1280,
                    true,
                    ov.duration,
                    window,
                    cx,
                );
                cx.notify();
            }
            return;
        }
        if self.preview.duration <= 0.1 {
            return;
        }
        let Some((_id, path, info, _mode, kind)) = self.selected_preview_row() else {
            return;
        };
        if kind == PreviewKind::Image || kind == PreviewKind::Pdf || !path.is_file() {
            return;
        }
        let settings = self.current().clone();
        let raw_only = self.preview.playback_raw_only || !has_visual_edits(&settings);
        let stream_dim = if kind == PreviewKind::Audio {
            0
        } else if self.preview_is_theater_open() {
            if raw_only { 1280 } else { 960 }
        } else {
            640
        };
        let dur = self.preview.duration;
        self.start_playback_stream(
            path,
            settings,
            kind,
            info.has_audio,
            stream_dim,
            raw_only,
            dur,
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn run_auto_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.preview.crop_detecting {
            return;
        }
        let Some((_id, path, _info, _mode, kind)) = self.selected_preview_row() else {
            return;
        };
        if kind == PreviewKind::Audio {
            return;
        }
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        let sample = self.preview.timestamp;
        self.preview.crop_detecting = true;
        let cancel = core::libff::CancellationToken::default();
        cx.spawn_in(window, async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async move { core::detect_crop(&engine, &path, sample, &cancel) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.preview.crop_detecting = false;
                match detected {
                    Ok(crop) => {
                        if crop.is_empty() {
                            this.notice = super::UiMessage::translated(
                                "未检测到明显黑边",
                                "No black bars detected",
                            );
                        } else {
                            this.current_mut().crop = crop;
                            this.load_editor(window, cx);
                            this.notice = super::UiMessage::translated(
                                format!(
                                    "已自动填充裁切：上 {} / 下 {} / 左 {} / 右 {}",
                                    crop.top, crop.bottom, crop.left, crop.right
                                ),
                                format!(
                                    "Auto-crop applied: T {} / B {} / L {} / R {}",
                                    crop.top, crop.bottom, crop.left, crop.right
                                ),
                            );
                        }
                    }
                    Err(err) => {
                        this.notice = err.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn run_test_clip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.preview.test_clip_busy {
            return;
        }
        self.apply_editor(cx);
        if self.editor_error.is_some() {
            return;
        }
        let Some((_id, path, info, _mode, kind)) = self.selected_preview_row() else {
            return;
        };
        if kind == PreviewKind::Image {
            return;
        }
        let Some(engine) = self.libff_engine.clone() else {
            return;
        };
        let settings = self.current().clone();
        let clip_has_audio = info.has_audio && settings.audio != core::Audio::Remove;
        let start = self.preview.timestamp;
        self.preview.test_clip_busy = true;
        self.preview.test_clip_info = Some(
            self.text("正在试压 5 秒片段…", "Encoding 5s test clip…")
                .to_owned(),
        );
        let cancel = core::Cancellation::default();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    core::encode_test_clip(&engine, &path, &settings, &info, start, 5.0, &cancel)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.preview.test_clip_busy = false;
                match result {
                    Ok(clip) => {
                        this.cleanup_test_clip();
                        let clip_size = format_bytes(clip.clip_bytes);
                        let est = clip
                            .estimated_full_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "—".into());
                        this.preview.test_clip_info = Some(if this.english {
                            format!(
                                "{:.1}s test clip ready ({clip_size}) · Est. full output ~ {est}",
                                clip.clip_duration
                            )
                        } else {
                            format!(
                                "{:.1}s 试压完成（{clip_size}）· 预估全片约 {est}",
                                clip.clip_duration
                            )
                        });
                        let play_path = clip.path.clone();
                        this.preview.test_clip_path = Some(clip.path);
                        this.open_test_clip_in_theater(
                            play_path,
                            clip.clip_duration,
                            clip_has_audio,
                            window,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.preview.test_clip_info = None;
                        this.notice = err.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn update_split_from_pointer(&mut self, x: Pixels) {
        let slot = usize::from(self.preview_is_theater_open());
        let bounds = self.preview.stage_bounds[slot].get();
        let w = f32::from(bounds.size.width);
        if w > 10. {
            let rel = ((f32::from(x) - f32::from(bounds.origin.x)) / w).clamp(0.05, 0.95);
            self.preview.split_ratio = rel;
        }
    }

    /// Screen-space `(img_x, img_y, disp_w, disp_h)` of the uncropped raw frame inside the stage.
    fn preview_raw_image_screen_rect(&self, theater: bool) -> Option<(f32, f32, f32, f32)> {
        let slot = usize::from(theater);
        let bounds = self.preview.stage_bounds[slot].get();
        let inner_w = (f32::from(bounds.size.width) - 2.0).max(1.0);
        let inner_h = (f32::from(bounds.size.height) - 2.0).max(1.0);
        if inner_w < 16.0 || inner_h < 16.0 {
            return None;
        }
        let (rw, rh) = if self.preview.raw_size.0 > 0 && self.preview.raw_size.1 > 0 {
            self.preview.raw_size
        } else if self.preview.source_size.0 > 0 && self.preview.source_size.1 > 0 {
            self.preview.source_size
        } else {
            return None;
        };
        let (disp_w, disp_h) = fit_size_in_box(rw, rh, inner_w, inner_h);
        let img_x = f32::from(bounds.origin.x) + 1.0 + (inner_w - disp_w) * 0.5;
        let img_y = f32::from(bounds.origin.y) + 1.0 + (inner_h - disp_h) * 0.5;
        Some((img_x, img_y, disp_w, disp_h))
    }

    fn hit_test_crop_handle(&self, pos: Point<Pixels>, theater: bool) -> Option<CropDragHandle> {
        let (img_x, img_y, disp_w, disp_h) = self.preview_raw_image_screen_rect(theater)?;
        let (src_w, src_h) = self.preview.source_size;
        if src_w < 16 || src_h < 16 || disp_w < 16.0 || disp_h < 16.0 {
            return None;
        }
        let crop = self.current().crop;
        let cl = img_x + (crop.left as f32 / src_w as f32) * disp_w;
        let cr = img_x + disp_w - (crop.right as f32 / src_w as f32) * disp_w;
        let ct = img_y + (crop.top as f32 / src_h as f32) * disp_h;
        let cb = img_y + disp_h - (crop.bottom as f32 / src_h as f32) * disp_h;
        let mx = f32::from(pos.x);
        let my = f32::from(pos.y);
        let corner_r = 14.0_f32;
        let edge_r = 11.0_f32;

        let near_l = (mx - cl).abs() <= corner_r;
        let near_r = (mx - cr).abs() <= corner_r;
        let near_t = (my - ct).abs() <= corner_r;
        let near_b = (my - cb).abs() <= corner_r;

        if near_l && near_t {
            return Some(CropDragHandle::TopLeft);
        }
        if near_r && near_t {
            return Some(CropDragHandle::TopRight);
        }
        if near_l && near_b {
            return Some(CropDragHandle::BottomLeft);
        }
        if near_r && near_b {
            return Some(CropDragHandle::BottomRight);
        }
        if (my - ct).abs() <= edge_r && mx >= cl - edge_r && mx <= cr + edge_r {
            return Some(CropDragHandle::Top);
        }
        if (my - cb).abs() <= edge_r && mx >= cl - edge_r && mx <= cr + edge_r {
            return Some(CropDragHandle::Bottom);
        }
        if (mx - cl).abs() <= edge_r && my >= ct - edge_r && my <= cb + edge_r {
            return Some(CropDragHandle::Left);
        }
        if (mx - cr).abs() <= edge_r && my >= ct - edge_r && my <= cb + edge_r {
            return Some(CropDragHandle::Right);
        }
        if mx > cl && mx < cr && my > ct && my < cb {
            return Some(CropDragHandle::Move);
        }
        None
    }

    fn update_crop_from_pointer(
        &mut self,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.preview.dragging_crop else {
            return;
        };
        let Some((origin_pt, orig_crop)) = self.preview.crop_drag_origin else {
            return;
        };
        let theater = self.preview_is_theater_open();
        let Some((_, _, disp_w, disp_h)) = self.preview_raw_image_screen_rect(theater) else {
            return;
        };
        let (src_w, src_h) = self.preview.source_size;
        if src_w < 16 || src_h < 16 || disp_w < 16.0 || disp_h < 16.0 {
            return;
        }
        let dx_src =
            ((f32::from(pos.x) - f32::from(origin_pt.x)) / disp_w * src_w as f32).round() as i32;
        let dy_src =
            ((f32::from(pos.y) - f32::from(origin_pt.y)) / disp_h * src_h as f32).round() as i32;
        let snap_even = |v: i32| -> u32 {
            let clamped = v.clamp(0, 4096) as u32;
            if self.mode == Mode::Media {
                clamped & !1
            } else {
                clamped
            }
        };
        let min_span = 16i32;
        let mut next = orig_crop;
        match handle {
            CropDragHandle::Left => {
                let max_l = (src_w as i32 - orig_crop.right as i32 - min_span).max(0);
                next.left = snap_even((orig_crop.left as i32 + dx_src).clamp(0, max_l));
            }
            CropDragHandle::Right => {
                let max_r = (src_w as i32 - orig_crop.left as i32 - min_span).max(0);
                next.right = snap_even((orig_crop.right as i32 - dx_src).clamp(0, max_r));
            }
            CropDragHandle::Top => {
                let max_t = (src_h as i32 - orig_crop.bottom as i32 - min_span).max(0);
                next.top = snap_even((orig_crop.top as i32 + dy_src).clamp(0, max_t));
            }
            CropDragHandle::Bottom => {
                let max_b = (src_h as i32 - orig_crop.top as i32 - min_span).max(0);
                next.bottom = snap_even((orig_crop.bottom as i32 - dy_src).clamp(0, max_b));
            }
            CropDragHandle::TopLeft => {
                let max_l = (src_w as i32 - orig_crop.right as i32 - min_span).max(0);
                let max_t = (src_h as i32 - orig_crop.bottom as i32 - min_span).max(0);
                next.left = snap_even((orig_crop.left as i32 + dx_src).clamp(0, max_l));
                next.top = snap_even((orig_crop.top as i32 + dy_src).clamp(0, max_t));
            }
            CropDragHandle::TopRight => {
                let max_r = (src_w as i32 - orig_crop.left as i32 - min_span).max(0);
                let max_t = (src_h as i32 - orig_crop.bottom as i32 - min_span).max(0);
                next.right = snap_even((orig_crop.right as i32 - dx_src).clamp(0, max_r));
                next.top = snap_even((orig_crop.top as i32 + dy_src).clamp(0, max_t));
            }
            CropDragHandle::BottomLeft => {
                let max_l = (src_w as i32 - orig_crop.right as i32 - min_span).max(0);
                let max_b = (src_h as i32 - orig_crop.top as i32 - min_span).max(0);
                next.left = snap_even((orig_crop.left as i32 + dx_src).clamp(0, max_l));
                next.bottom = snap_even((orig_crop.bottom as i32 - dy_src).clamp(0, max_b));
            }
            CropDragHandle::BottomRight => {
                let max_r = (src_w as i32 - orig_crop.left as i32 - min_span).max(0);
                let max_b = (src_h as i32 - orig_crop.top as i32 - min_span).max(0);
                next.right = snap_even((orig_crop.right as i32 - dx_src).clamp(0, max_r));
                next.bottom = snap_even((orig_crop.bottom as i32 - dy_src).clamp(0, max_b));
            }
            CropDragHandle::Move => {
                let box_w = src_w.saturating_sub(orig_crop.left + orig_crop.right);
                let box_h = src_h.saturating_sub(orig_crop.top + orig_crop.bottom);
                let min_l = src_w.saturating_sub(box_w + 4096) as i32;
                let max_l = src_w.saturating_sub(box_w).min(4096) as i32;
                let min_t = src_h.saturating_sub(box_h + 4096) as i32;
                let max_t = src_h.saturating_sub(box_h).min(4096) as i32;
                let new_l = snap_even((orig_crop.left as i32 + dx_src).clamp(min_l, max_l));
                let new_t = snap_even((orig_crop.top as i32 + dy_src).clamp(min_t, max_t));
                next.left = new_l;
                next.right = src_w.saturating_sub(box_w + new_l).min(4096);
                next.top = new_t;
                next.bottom = src_h.saturating_sub(box_h + new_t).min(4096);
            }
        }
        if self.current().crop != next {
            self.current_mut().crop = next;
            self.load_editor(window, cx);
            cx.notify();
        }
    }

    pub(super) fn update_timeline_from_pointer(
        &mut self,
        x: Pixels,
        target: ScrubTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target == ScrubTarget::Playhead && self.preview.playing {
            self.stop_playback_stream();
        }
        let slot = usize::from(self.preview_is_theater_open());
        let bounds = self.preview.timeline_bounds[slot].get();
        let w = f32::from(bounds.size.width);
        let dur = self.preview.duration;
        if w <= 10. || dur <= 0.05 {
            return;
        }
        let frac = ((f32::from(x) - f32::from(bounds.origin.x)) / w).clamp(0., 1.) as f64;
        let t = (frac * dur * 20.).round() / 20.;
        match target {
            ScrubTarget::Playhead => {
                self.preview.timestamp = t.clamp(0., (dur - 0.05).max(0.));
            }
            ScrubTarget::TrimStart => {
                let end = self.current().trim_end.unwrap_or(dur);
                let clamped = t.clamp(0., (end - 0.2).max(0.));
                self.current_mut().trim_start = clamped;
                self.load_editor(window, cx);
            }
            ScrubTarget::TrimEnd => {
                let start = self.current().trim_start;
                let clamped = t.clamp((start + 0.2).min(dur), dur);
                self.current_mut().trim_end = if (dur - clamped).abs() < 0.15 {
                    None
                } else {
                    Some(clamped)
                };
                self.load_editor(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn preview_stage(
        &self,
        theater: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (_row_id, path, info, _mode, kind) = self.selected_preview_row()?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media")
            .to_owned();
        let s = self.current().clone();
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1c2028))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };
        let card_border = cx.theme().border.opacity(if dark { 0.85 } else { 0.80 });

        // Smooth cubic-bezier(0.32, 0.72, 0, 1) expand/collapse continuity per UI_MOTION_GUIDE.md
        let expand_progress = if theater {
            1.0
        } else {
            motion::value_curved(
                "trial-preview-expand-motion",
                f32::from(self.preview.expanded),
                if self.preview.expanded {
                    motion::EXPAND
                } else {
                    motion::COLLAPSE
                },
                window,
                cx,
            )
        };
        let show_body = theater || expand_progress > 0.005;
        let body_opacity = if theater || cx.reduce_motion() {
            expand_progress
        } else {
            ((expand_progress - 0.18) / 0.82).clamp(0., 1.)
        };

        let is_video = kind == PreviewKind::Video && info.duration > 0.1;
        let is_audio = kind == PreviewKind::Audio;
        let is_image = kind == PreviewKind::Image;
        let is_pdf = kind == PreviewKind::Pdf;
        let has_timeline = is_video || (is_audio && self.preview.duration > 0.1);
        let edits_active = !is_pdf && has_visual_edits(&s);
        let audio_edits_active = !is_pdf && has_audio_edits(&s);
        let has_playable_audio = !is_pdf
            && (is_audio || info.has_audio)
            && s.audio != core::Audio::Remove
            && s.format != Format::Gif;
        // Image mode defaults to Before/After split on; PDF previews render a single clean page.
        let split_on = if is_audio || is_pdf {
            false
        } else {
            self.preview
                .split_override
                .unwrap_or(is_image || edits_active)
        };
        let split_ratio = self.preview.split_ratio;
        let audio_muted = self.preview.audio_muted.load(Ordering::Relaxed);
        let audio_ab_orig = self.preview.audio_ab_original.load(Ordering::Relaxed);

        // Only show "Rendering..." if a non-playback single-frame/waveform task genuinely takes >300ms
        let slow_loading = !self.preview.playing
            && self
                .preview
                .loading_since
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(300));

        let dim_badge = if is_audio {
            if let Some(wf) = &self.preview.audio_waveform {
                format!(
                    "{:.1} kHz · {}ch",
                    wf.source_sample_rate as f64 / 1000.,
                    wf.source_channels
                )
            } else if !info.audio_codec.is_empty() {
                info.audio_codec.to_uppercase()
            } else {
                String::new()
            }
        } else if self.preview.source_size.0 > 0 {
            let (sw, sh) = self.preview.source_size;
            let cropped_w = sw.saturating_sub(s.crop.left + s.crop.right);
            let cropped_h = sh.saturating_sub(s.crop.top + s.crop.bottom);
            let (eff_w, eff_h) = match s.rotation {
                core::Rotation::Rotate90 | core::Rotation::Rotate270 => (cropped_h, cropped_w),
                core::Rotation::None | core::Rotation::Rotate180 => (cropped_w, cropped_h),
            };
            let max_h = if s.max_height > 0 {
                s.max_height
            } else {
                eff_h
            };
            let max_w = if s.max_width > 0 { s.max_width } else { eff_w };
            let ratio = if eff_w > 0 && eff_h > 0 {
                (max_h as f64 / eff_h as f64)
                    .min(max_w as f64 / eff_w as f64)
                    .min(1.)
            } else {
                1.
            };
            let out_w = ((eff_w as f64 * ratio).round() as u32 & !1).max(2);
            let out_h = ((eff_h as f64 * ratio).round() as u32 & !1).max(2);
            if !s.stream_copy && (out_w != sw || out_h != sh) && cropped_w >= 2 && cropped_h >= 2 {
                format!("{sw}×{sh} → {out_w}×{out_h}")
            } else {
                format!("{sw}×{sh}")
            }
        } else {
            String::new()
        };

        // Image exact byte-size comparison badge (source -> real encoded bytes + delta %)
        let image_size_badge = if is_image
            && let (Some(src_b), Some(enc_b)) = (
                self.preview.image_source_bytes,
                self.preview.image_encoded_bytes,
            )
            && src_b > 0
        {
            let delta = (enc_b as f64 - src_b as f64) / src_b as f64 * 100.0;
            let smaller = enc_b <= src_b;
            Some((
                format!(
                    "{} → {} ({:+.0}%)",
                    format_bytes(src_b),
                    format_bytes(enc_b),
                    delta
                ),
                smaller,
            ))
        } else {
            None
        };

        // Audio loudness comparison badge & estimated output size
        let audio_loudness_badge = if is_audio && let Some(wf) = &self.preview.audio_waveform {
            let text = if wf.has_audio_edits {
                if self.english {
                    format!(
                        "Peak {:.1} → {:.1} dB · RMS {:.1} → {:.1} dB",
                        wf.raw_peak_db, wf.filtered_peak_db, wf.raw_rms_db, wf.filtered_rms_db
                    )
                } else {
                    format!(
                        "峰值 {:.1} → {:.1} dB · 均值 {:.1} → {:.1} dB",
                        wf.raw_peak_db, wf.filtered_peak_db, wf.raw_rms_db, wf.filtered_rms_db
                    )
                }
            } else if self.english {
                format!(
                    "Peak {:.1} dB · RMS {:.1} dB",
                    wf.raw_peak_db, wf.raw_rms_db
                )
            } else {
                format!(
                    "峰值 {:.1} dB · 均值 {:.1} dB",
                    wf.raw_peak_db, wf.raw_rms_db
                )
            };
            Some((text, wf.clipped))
        } else {
            None
        };
        let audio_est_badge = if is_audio && self.preview.duration > 0.1 {
            let trimmed_dur = s
                .duration(self.preview.duration)
                .unwrap_or(self.preview.duration)
                .max(0.1);
            let wf_sr = self
                .preview
                .audio_waveform
                .as_ref()
                .map_or(44_100, |w| w.source_sample_rate.max(8_000));
            let wf_ch = self
                .preview
                .audio_waveform
                .as_ref()
                .map_or(2, |w| w.source_channels.max(1));
            let est_bytes = match s.format {
                Format::Wav => {
                    let sr = if s.audio_sample_rate > 0 {
                        s.audio_sample_rate as f64
                    } else {
                        wf_sr as f64
                    };
                    let ch = match s.audio_mixdown {
                        core::AudioMixdown::Mono => 1.0,
                        core::AudioMixdown::Stereo => 2.0,
                        core::AudioMixdown::Surround51 => 6.0,
                        core::AudioMixdown::Original => wf_ch as f64,
                    };
                    (trimmed_dur * sr * ch * 2.0) as u64
                }
                Format::Flac => {
                    let sr = if s.audio_sample_rate > 0 {
                        s.audio_sample_rate as f64
                    } else {
                        wf_sr as f64
                    };
                    (trimmed_dur * sr * wf_ch as f64 * 2.0 * 0.58) as u64
                }
                _ => (trimmed_dur * (s.audio_kbps.max(32) as f64 * 1000.0 / 8.0)) as u64,
            };
            Some(if info.bytes > 0 {
                format!(
                    "{} → ~{}",
                    format_bytes(info.bytes),
                    format_bytes(est_bytes)
                )
            } else {
                format!("~{}", format_bytes(est_bytes))
            })
        } else {
            None
        };

        let active_external_path = if theater {
            self.preview
                .playback_override
                .as_ref()
                .map(|ov| ov.path.clone())
                .unwrap_or_else(|| path.clone())
        } else {
            path.clone()
        };
        let playback_mode_badge = if theater {
            if self
                .preview
                .playback_override
                .as_ref()
                .is_some_and(|ov| ov.is_test_clip)
            {
                Some(self.text("5s 试压回放 · 60fps", "5s Test Clip · 60fps"))
            } else if self.preview.playback_raw_only {
                Some(self.text("原片直通 · 60fps", "Source Direct · 60fps"))
            } else {
                None
            }
        } else {
            None
        };

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(Space::TIGHT)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(Space::TIGHT)
                    .min_w_0()
                    .child(
                        div()
                            .caption()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(if is_audio {
                                self.text("音频预览", "Audio preview")
                            } else {
                                self.text("实时预览", "Live preview")
                            }),
                    )
                    .when_some(playback_mode_badge, |el, badge| {
                        el.child(
                            div()
                                .caption()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(cx.theme().primary.opacity(if dark { 0.20 } else { 0.12 }))
                                .text_color(if dark {
                                    cx.theme().sidebar_primary_foreground
                                } else {
                                    cx.theme().primary
                                })
                                .child(badge),
                        )
                    })
                    .when(!self.preview.expanded && !theater, |el| {
                        el.child(
                            div()
                                .caption()
                                .truncate()
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                    })
                    .when((self.preview.expanded || theater) && !dim_badge.is_empty(), |el| {
                        el.child(
                            div()
                                .caption()
                                .px(Space::TIGHT)
                                .py(px(1.))
                                .rounded_full()
                                .bg(cx.theme().muted.opacity(0.75))
                                .text_color(cx.theme().muted_foreground)
                                .child(dim_badge),
                        )
                    })
                    .when_some(
                        (self.preview.expanded || theater)
                            .then_some(image_size_badge)
                            .flatten(),
                        |el, (txt, smaller)| {
                            el.child(
                                div()
                                    .caption()
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(if smaller {
                                        cx.theme().success.opacity(0.16)
                                    } else {
                                        cx.theme().warning.opacity(0.18)
                                    })
                                    .text_color(if smaller {
                                        cx.theme().success
                                    } else {
                                        cx.theme().warning
                                    })
                                    .child(txt),
                            )
                        },
                    )
                    .when_some(
                        (self.preview.expanded || theater)
                            .then_some(audio_loudness_badge)
                            .flatten(),
                        |el, (txt, clipped)| {
                            el.child(
                                div()
                                    .caption()
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(if clipped {
                                        cx.theme().danger.opacity(0.16)
                                    } else {
                                        cx.theme().primary.opacity(0.14)
                                    })
                                    .text_color(if clipped {
                                        cx.theme().danger
                                    } else {
                                        cx.theme().primary
                                    })
                                    .child(txt),
                            )
                            .when(clipped, |el| {
                                el.child(
                                    div()
                                        .caption()
                                        .px(Space::TIGHT)
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(cx.theme().danger.opacity(0.20))
                                        .text_color(cx.theme().danger)
                                        .child(self.text("削波警告", "Clipping")),
                                )
                            })
                        },
                    )
                    .when_some(
                        (self.preview.expanded || theater)
                            .then_some(audio_est_badge)
                            .flatten(),
                        |el, txt| {
                            el.child(
                                div()
                                    .caption()
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(cx.theme().muted.opacity(0.75))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(txt),
                            )
                        },
                    )
                    .when(
                        (self.preview.expanded || theater) && !is_audio && !s.crop.is_empty(),
                        |el| {
                            el.child(
                                div()
                                    .caption()
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(cx.theme().primary.opacity(0.16))
                                    .text_color(cx.theme().primary)
                                    .child(format!(
                                        "{} {}/{}/{}/{}",
                                        self.text("裁切", "Crop"),
                                        s.crop.top,
                                        s.crop.bottom,
                                        s.crop.left,
                                        s.crop.right
                                    )),
                            )
                        },
                    )
                    .when(slow_loading, |el| {
                        el.child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text("分析中…", "Analyzing…")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(Space::TIGHT)
                    .when(self.preview.expanded || theater, |bar| {
                        let crop_mode_on = self.preview.crop_edit_mode;
                        let safe_frame_on = self.preview.safe_frame;
                        let compare_state = self.preview.compare_output.clone();
                        bar.when_some(compare_state, |el, cmp| {
                            let play_out = cmp.play_output;
                            el.when(!is_image && !is_pdf, |row| {
                                row.child(
                                    ui_button::compact_pair_track(cx)
                                        .child(
                                            ui_button::compact_pair_item(
                                                "trial-compare-play-orig",
                                                !play_out,
                                                self.text("播原片", "Play Orig"),
                                                window,
                                                cx,
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(c) =
                                                    this.preview.compare_output.as_mut()
                                                    && c.play_output
                                                {
                                                    c.play_output = false;
                                                    if this.preview.playing {
                                                        this.stop_playback_stream();
                                                        this.toggle_preview_playback(window, cx);
                                                    } else {
                                                        cx.notify();
                                                    }
                                                }
                                            })),
                                        )
                                        .child(
                                            ui_button::compact_pair_item(
                                                "trial-compare-play-out",
                                                play_out,
                                                self.text("播成品", "Play Out"),
                                                window,
                                                cx,
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(c) =
                                                    this.preview.compare_output.as_mut()
                                                    && !c.play_output
                                                {
                                                    c.play_output = true;
                                                    if this.preview.playing {
                                                        this.stop_playback_stream();
                                                        this.toggle_preview_playback(window, cx);
                                                    } else {
                                                        cx.notify();
                                                    }
                                                }
                                            })),
                                        ),
                                )
                            })
                            .child(
                                ui_button::compact_action(
                                    "trial-compare-exit",
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(self.text("退出对比", "Exit compare"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_playback_stream();
                                    this.preview.compare_output = None;
                                    this.preview.signature = 0;
                                    cx.notify();
                                })),
                            )
                        })
                        .when(!is_audio && !is_pdf, |el| {
                            el.child(
                                ui_button::compact_switch(
                                    if theater {
                                        "trial-preview-split-modal"
                                    } else {
                                        "trial-preview-split"
                                    },
                                    split_on && !crop_mode_on,
                                    self.text("分屏对比", "Split"),
                                    window,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.preview.crop_edit_mode = false;
                                    this.preview.split_override = Some(!split_on);
                                    cx.notify();
                                })),
                            )
                            .when(self.preview.compare_output.is_none(), |el| {
                                el.child(
                                    ui_button::compact_switch(
                                        if theater {
                                            "trial-preview-crop-mode-modal"
                                        } else {
                                            "trial-preview-crop-mode"
                                        },
                                        crop_mode_on,
                                        self.text("裁切框", "Crop"),
                                        window,
                                        cx,
                                    )
                                    .disabled(self.busy() || s.stream_copy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.preview.crop_edit_mode = !crop_mode_on;
                                        this.preview.dragging_crop = None;
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(
                                ui_button::compact_switch(
                                    if theater {
                                        "trial-preview-safe-frame-modal"
                                    } else {
                                        "trial-preview-safe-frame"
                                    },
                                    safe_frame_on,
                                    self.text("安全框", "Safe"),
                                    window,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.preview.safe_frame = !safe_frame_on;
                                    cx.notify();
                                })),
                            )
                        })
                        .when(is_image, |el| {
                            let zoomed = self.preview.image_zoom;
                            el.child(
                                ui_button::compact_pair_track(cx)
                                    .child(
                                        ui_button::compact_pair_item(
                                            if theater {
                                                "trial-preview-zoom-1x-modal"
                                            } else {
                                                "trial-preview-zoom-1x"
                                            },
                                            !zoomed,
                                            "1×",
                                            window,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if this.preview.image_zoom {
                                                this.preview.image_zoom = false;
                                                this.preview.signature = 0;
                                                cx.notify();
                                            }
                                        })),
                                    )
                                    .child(
                                        ui_button::compact_pair_item(
                                            if theater {
                                                "trial-preview-zoom-2x-modal"
                                            } else {
                                                "trial-preview-zoom-2x"
                                            },
                                            zoomed,
                                            "2×",
                                            window,
                                            cx,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this.preview.image_zoom {
                                                this.preview.image_zoom = true;
                                                this.preview.signature = 0;
                                                cx.notify();
                                            }
                                        })),
                                    ),
                            )
                        })
                        .when(!is_audio && !is_pdf, |el| {
                            let ch = self.preview.channel_view;
                            el.child(
                                ui_button::compact_action(
                                    if theater {
                                        "trial-preview-channel-modal"
                                    } else {
                                        "trial-preview-channel"
                                    },
                                    if ch == ChannelView::Color {
                                        Treatment::Secondary
                                    } else {
                                        Treatment::Primary
                                    },
                                    cx,
                                )
                                .caption()
                                .label(ch.label(self.english))
                                .tooltip(self.text(
                                    "专业通道检视：点击切换 RGB / 透明棋盘 / Alpha 灰度 / R / G / B 通道",
                                    "Channel inspector: cycle RGB / Alpha Grid / Alpha Mask / R / G / B",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preview.channel_view = this.preview.channel_view.next();
                                    this.preview.signature = 0;
                                    cx.notify();
                                })),
                            )
                        })
                        .when(!is_audio && !is_pdf, |el| {
                            el.child(
                                div()
                                    .w(px(1.))
                                    .h(px(14.))
                                    .bg(cx.theme().border.opacity(0.7)),
                            )
                        })
                        .when(!is_audio && !is_pdf && !s.stream_copy, |el| {
                            el.child(
                                ui_button::compact_action(
                                    if theater {
                                        "trial-preview-autocrop-modal"
                                    } else {
                                        "trial-preview-autocrop"
                                    },
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(if self.preview.crop_detecting {
                                    self.text("检测中…", "Detecting…")
                                } else {
                                    self.text("检测黑边", "Auto-crop")
                                })
                                .disabled(self.busy() || self.preview.crop_detecting)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.run_auto_crop(window, cx);
                                })),
                            )
                        })
                        .when(is_video || is_audio, |el| {
                            el.child(
                                ui_button::compact_action(
                                    if theater {
                                        "trial-preview-test5s-modal"
                                    } else {
                                        "trial-preview-test5s"
                                    },
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(if self.preview.test_clip_busy {
                                    self.text("试压中…", "Encoding…")
                                } else {
                                    self.text("试压 5s", "Test 5s")
                                })
                                .tooltip(self.text(
                                    "按当前编码与滤镜参数试压 5 秒并在软件内直接回放（含真实压缩音画质与体积预估）",
                                    "Encode a 5-second test clip with current settings and play inside FFCraft",
                                ))
                                .disabled(self.busy() || self.preview.test_clip_busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.run_test_clip(window, cx);
                                })),
                            )
                        })
                        .when(theater && !is_pdf, |el| {
                            let ext_path = active_external_path.clone();
                            el.child(
                                ui_button::compact_action(
                                    "trial-preview-open-external-modal",
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(self.text("外部打开", "External player"))
                                .tooltip(self.text(
                                    "用系统默认播放器打开该文件（适合极高码率 4K HDR 片源）",
                                    "Open in system default player (recommended for extreme 4K HDR sources)",
                                ))
                                .on_click(move |_, _, cx| cx.open_with_system(&ext_path)),
                            )
                        })
                    })
                    .when(!theater && self.preview.expanded && !is_audio, |el| {
                        el.child(
                            ui_button::compact_action(
                                "trial-preview-theater",
                                Treatment::Secondary,
                                cx,
                            )
                            .caption()
                            .label(self.text("放大", "Enlarge"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_preview_theater(window, cx);
                            })),
                        )
                    })
                    .when(!theater && self.preview.expanded, |el| {
                        el.child(
                            ui_button::compact_action(
                                "trial-preview-collapse",
                                Treatment::Secondary,
                                cx,
                            )
                            .caption()
                            .label(self.text("收起", "Hide"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview.expanded = false;
                                this.stop_playback_stream();
                                cx.notify();
                            })),
                        )
                    })
                    .when(!theater && !self.preview.expanded, |el| {
                        el.child(
                            ui_button::compact_action(
                                "trial-preview-expand",
                                Treatment::Secondary,
                                cx,
                            )
                            .caption()
                            .label(self.text("展开预览", "Show preview"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview.expanded = true;
                                cx.notify();
                            })),
                        )
                    }),
            );

        let mut card = div()
            .id(if theater {
                "trial-preview-stage-modal"
            } else {
                "trial-preview-stage"
            })
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if let Some(target) = this.preview.dragging_timeline {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        this.preview.dragging_timeline = None;
                    } else {
                        this.update_timeline_from_pointer(ev.position.x, target, window, cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.preview.dragging_timeline.is_some() {
                        this.preview.dragging_timeline = None;
                        cx.notify();
                    }
                }),
            )
            .flex()
            .flex_col()
            .gap(if show_body {
                px(8. * expand_progress)
            } else {
                px(0.)
            })
            .p(Space::CARD)
            .rounded(Radius::CONTROL)
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .min_w_0()
            .child(header);

        if show_body {
            let stage_height = if is_audio {
                px(126.)
            } else if theater {
                px(400.)
            } else {
                px(214.)
            };
            let stage_slot = usize::from(theater);
            let stage_height_f = f32::from(stage_height);
            let measured_stage = self.preview.stage_bounds[stage_slot].clone();
            let prev_bounds = self.preview.stage_bounds[stage_slot].get();
            let stage_width =
                f32::from(prev_bounds.size.width).max(if theater { 640. } else { 320. });
            let inner_w = (stage_width - 2.).max(1.);
            let inner_h = (stage_height_f - 2.).max(1.);
            let inner_radius = px(6.);
            let mut stage = div()
                .id(if theater {
                    "trial-preview-canvas-modal"
                } else {
                    "trial-preview-canvas"
                })
                .relative()
                .w_full()
                .h(stage_height)
                .rounded(Radius::CONTROL)
                .overflow_hidden()
                .bg(gpui_kit::rgb(0x0d1017))
                .border_1()
                .border_color(if dark {
                    white().opacity(0.14)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x4a5d7c)).opacity(0.24)
                })
                .on_prepaint(move |bounds, window, _| {
                    let prev = measured_stage.get();
                    measured_stage.set(bounds);
                    if (f32::from(prev.size.width) - f32::from(bounds.size.width)).abs() > 0.5
                        || (f32::from(prev.size.height) - f32::from(bounds.size.height)).abs() > 0.5
                    {
                        window.request_animation_frame();
                    }
                });

            if is_audio {
                // Interactive dual-layer waveform comparison canvas (Original vs Processed + clipping + playhead)
                let dur = self.preview.duration.max(0.1);
                let play_frac = (self.preview.timestamp / dur).clamp(0., 1.) as f32;
                let in_frac = (s.trim_start / dur).clamp(0., 1.) as f32;
                let out_frac = (s.trim_end.unwrap_or(dur) / dur).clamp(in_frac as f64, 1.) as f32;
                let wf_opt = self.preview.audio_waveform.clone();
                let primary_color = cx.theme().primary;
                let danger_color = cx.theme().danger;
                let listening_orig = audio_ab_orig;

                stage = stage.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let bounds = this.preview.stage_bounds[stage_slot].get();
                        let w = f32::from(bounds.size.width).max(1.);
                        let rel = ((f32::from(ev.position.x) - f32::from(bounds.origin.x)) / w)
                            .clamp(0., 1.) as f64;
                        let target_t = (rel * this.preview.duration * 10.).round() / 10.;
                        this.preview.timestamp =
                            target_t.clamp(0., (this.preview.duration - 0.05).max(0.));
                        if this.preview.playing {
                            this.preview.stream_settings_sig = 0; // seek active WASAPI stream
                        }
                        cx.notify();
                    }),
                );

                if let Some(wf) = wf_opt {
                    let wf_canvas = canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            if w <= 4. || h <= 4. {
                                return;
                            }
                            let mid_y = bounds.origin.y + gpui_kit::px(h * 0.5);
                            // Center 0dB reference line
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(
                                    point(bounds.origin.x, mid_y),
                                    size(bounds.size.width, gpui_kit::px(1.)),
                                ),
                                white().opacity(0.08),
                            ));
                            // Highlight active trim span subtly
                            let span_x = bounds.origin.x + gpui_kit::px(w * in_frac);
                            let span_w = gpui_kit::px(w * (out_frac - in_frac).max(0.005));
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(
                                    point(span_x, bounds.origin.y),
                                    size(span_w, bounds.size.height),
                                ),
                                primary_color.opacity(0.07),
                            ));

                            let bins = wf.raw_peaks.len().max(1);
                            let step = w / bins as f32;
                            let bar_w = (step * 0.68).max(1.5);
                            let half_max = (h * 0.44).max(4.);

                            for i in 0..bins {
                                let frac = (i as f32 + 0.5) / bins as f32;
                                let in_trim = frac >= in_frac && frac <= out_frac;
                                let alpha_scale = if in_trim { 1.0 } else { 0.30 };
                                let x = bounds.origin.x
                                    + gpui_kit::px(i as f32 * step + (step - bar_w) * 0.5);

                                let raw_amp = wf.raw_peaks[i].clamp(0.015, 1.0);
                                let flt_raw = wf.filtered_peaks.get(i).copied().unwrap_or(raw_amp);
                                let clipped = flt_raw > 0.995;
                                let flt_amp = flt_raw.clamp(0.015, 1.0);

                                // Layer 1: Original waveform silhouette
                                let raw_h = (raw_amp * half_max).max(2.);
                                let raw_col = if listening_orig {
                                    white().opacity(0.82 * alpha_scale)
                                } else {
                                    white().opacity(0.28 * alpha_scale)
                                };
                                window.paint_quad(gpui_kit::fill(
                                    Bounds::new(
                                        point(x, mid_y - gpui_kit::px(raw_h)),
                                        size(gpui_kit::px(bar_w), gpui_kit::px(raw_h * 2.)),
                                    ),
                                    raw_col,
                                ));

                                // Layer 2: Processed waveform overlay
                                let flt_h = (flt_amp * half_max).max(2.);
                                let flt_col = if clipped {
                                    danger_color.opacity(0.88 * alpha_scale)
                                } else if listening_orig {
                                    primary_color.opacity(0.32 * alpha_scale)
                                } else {
                                    primary_color.opacity(0.85 * alpha_scale)
                                };
                                window.paint_quad(gpui_kit::fill(
                                    Bounds::new(
                                        point(x, mid_y - gpui_kit::px(flt_h)),
                                        size(gpui_kit::px(bar_w), gpui_kit::px(flt_h * 2.)),
                                    ),
                                    flt_col,
                                ));
                            }

                            // Live playhead vertical cursor
                            let px_x = bounds.origin.x + gpui_kit::px(w * play_frac);
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(
                                    point(px_x - gpui_kit::px(1.), bounds.origin.y),
                                    size(gpui_kit::px(2.), bounds.size.height),
                                ),
                                gpui_kit::Hsla::from(gpui_kit::rgb(0xf59e0b)),
                            ));
                        },
                    )
                    .absolute()
                    .inset(px(1.));
                    stage = stage
                        .child(wf_canvas)
                        .child(
                            div()
                                .absolute()
                                .top(Space::TIGHT)
                                .left(Space::TIGHT)
                                .px(Space::TIGHT)
                                .py(px(1.))
                                .rounded_full()
                                .bg(gpui_kit::black().opacity(0.62))
                                .text_color(white().opacity(0.88))
                                .caption()
                                .child(self.text(
                                    "白底: 原声 · 蓝柱: 效果声",
                                    "White: Original · Blue: Processed",
                                )),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(Space::TIGHT)
                                .right(Space::TIGHT)
                                .px(Space::TIGHT)
                                .py(px(1.))
                                .rounded_full()
                                .bg(if listening_orig {
                                    gpui_kit::black().opacity(0.68)
                                } else {
                                    cx.theme().primary.opacity(0.85)
                                })
                                .text_color(white())
                                .caption()
                                .child(if listening_orig {
                                    self.text("当前监听: 原声", "Listening: Original")
                                } else {
                                    self.text("当前监听: 效果声", "Listening: Processed")
                                }),
                        );
                } else {
                    let msg = self.preview.error.clone().unwrap_or_else(|| {
                        self.text("正在分析音频波形…", "Analyzing audio waveform…")
                            .to_owned()
                    });
                    stage = stage.child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(Space::CARD)
                            .caption()
                            .text_color(white().opacity(0.72))
                            .child(msg),
                    );
                }
            } else {
                let crop_editing = self.preview.crop_edit_mode
                    && !is_pdf
                    && self.preview.compare_output.is_none()
                    && self.preview.source_size.0 >= 16
                    && self.preview.source_size.1 >= 16;
                let effective_split = split_on && !crop_editing;

                if crop_editing {
                    stage = stage
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                if let Some(handle) =
                                    this.hit_test_crop_handle(ev.position, theater)
                                {
                                    this.preview.dragging_crop = Some(handle);
                                    this.preview.crop_drag_origin =
                                        Some((ev.position, this.current().crop));
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                            if this.preview.dragging_crop.is_some() {
                                if ev.pressed_button != Some(MouseButton::Left) {
                                    this.preview.dragging_crop = None;
                                    this.preview.crop_drag_origin = None;
                                } else {
                                    this.update_crop_from_pointer(ev.position, window, cx);
                                }
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                if this.preview.dragging_crop.take().is_some() {
                                    this.preview.crop_drag_origin = None;
                                    this.preview.signature = 0;
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                if this.preview.dragging_crop.take().is_some() {
                                    this.preview.crop_drag_origin = None;
                                    this.preview.signature = 0;
                                    cx.notify();
                                }
                            }),
                        );
                } else if effective_split {
                    stage = stage
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                this.preview.dragging_split = true;
                                this.update_split_from_pointer(ev.position.x);
                                cx.notify();
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                            if this.preview.dragging_split {
                                if ev.pressed_button != Some(MouseButton::Left) {
                                    this.preview.dragging_split = false;
                                } else {
                                    this.update_split_from_pointer(ev.position.x);
                                    cx.notify();
                                }
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                this.preview.dragging_split = false;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                if this.preview.dragging_split {
                                    this.preview.dragging_split = false;
                                    cx.notify();
                                }
                            }),
                        );
                }

                let base_img_opt = if crop_editing {
                    self.preview
                        .raw_image
                        .clone()
                        .or_else(|| self.preview.filtered_image.clone())
                } else {
                    self.preview.filtered_image.clone()
                };
                let base_img_size = if crop_editing && self.preview.raw_size.0 > 0 {
                    self.preview.raw_size
                } else {
                    self.preview.filtered_size
                };

                if let Some(filtered) = base_img_opt {
                    let zoom_mult = if is_image && self.preview.image_zoom && !crop_editing {
                        2.0
                    } else {
                        1.0
                    };
                    // Explicitly compute aspect-preserving contain dimensions instead of relying on
                    // GPUI's `img().size_full()`, whose auto-injected `style.aspect_ratio` inflates
                    // layout height in flex/block boxes and clips the bottom of wide/tall videos.
                    let (base_flt_w, base_flt_h) =
                        fit_size_in_box(base_img_size.0, base_img_size.1, inner_w, inner_h);
                    let flt_w = (base_flt_w * zoom_mult).round();
                    let flt_h = (base_flt_h * zoom_mult).round();
                    let flt_touches_corners = flt_w >= inner_w - 2. && flt_h >= inner_h - 2.;
                    stage = stage.child(
                        div()
                            .absolute()
                            .inset(px(1.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .child(
                                img(filtered)
                                    .id(if theater {
                                        "trial-preview-filtered-img-modal"
                                    } else {
                                        "trial-preview-filtered-img"
                                    })
                                    .w(gpui_kit::px(flt_w))
                                    .h(gpui_kit::px(flt_h))
                                    .when(flt_touches_corners || self.preview.image_zoom, |el| {
                                        el.rounded(inner_radius)
                                    })
                                    .object_fit(ObjectFit::Fill),
                            ),
                    );
                    if effective_split && let Some(raw) = self.preview.raw_image.clone() {
                        let (base_raw_w, base_raw_h) = fit_size_in_box(
                            self.preview.raw_size.0,
                            self.preview.raw_size.1,
                            inner_w,
                            inner_h,
                        );
                        let raw_w = (base_raw_w * zoom_mult).round();
                        let raw_h = (base_raw_h * zoom_mult).round();
                        let raw_touches_corners = raw_w >= inner_w - 2. && raw_h >= inner_h - 2.;
                        let right_label = if let Some(cmp) = &self.preview.compare_output {
                            let pct = if info.bytes > 0 {
                                let d = (cmp.bytes as f64 - info.bytes as f64) / info.bytes as f64
                                    * 100.0;
                                format!(" ({d:+.0}%)")
                            } else {
                                String::new()
                            };
                            format!(
                                "{} {}{pct}",
                                self.text("成品", "Output"),
                                crate::workspace::view::file_size(cmp.bytes)
                            )
                        } else if is_image {
                            format!(
                                "{} {}",
                                self.text("编码后", "Encoded"),
                                s.format.extension().to_uppercase()
                            )
                        } else {
                            self.text("效果", "Preview").to_owned()
                        };
                        let left_label = if self.preview.compare_output.is_some() && info.bytes > 0
                        {
                            format!(
                                "{} {}",
                                if is_image {
                                    self.text("原图", "Original")
                                } else {
                                    self.text("原片", "Original")
                                },
                                crate::workspace::view::file_size(info.bytes)
                            )
                        } else if is_image {
                            self.text("原图", "Original").to_owned()
                        } else {
                            self.text("原片", "Original").to_owned()
                        };
                        stage = stage
                            .child(
                                div()
                                    .absolute()
                                    .top(px(1.))
                                    .left(px(1.))
                                    .bottom(px(1.))
                                    .w(gpui_kit::px((inner_w * split_ratio).round()))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(gpui_kit::px(inner_w))
                                            .h(gpui_kit::px(inner_h))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .overflow_hidden()
                                            .child(
                                                img(raw)
                                                    .id(if theater {
                                                        "trial-preview-raw-img-modal"
                                                    } else {
                                                        "trial-preview-raw-img"
                                                    })
                                                    .w(gpui_kit::px(raw_w))
                                                    .h(gpui_kit::px(raw_h))
                                                    .when(
                                                        raw_touches_corners
                                                            || self.preview.image_zoom,
                                                        |el| el.rounded_l(inner_radius),
                                                    )
                                                    .object_fit(ObjectFit::Fill),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(relative(split_ratio))
                                    .w(gpui_kit::px(2.))
                                    .ml(gpui_kit::px(-1.))
                                    .bg(white().opacity(0.92)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(relative(0.5))
                                    .left(relative(split_ratio))
                                    .ml(gpui_kit::px(-13.))
                                    .mt(gpui_kit::px(-13.))
                                    .size(gpui_kit::px(26.))
                                    .rounded_full()
                                    .bg(gpui_kit::black().opacity(0.68))
                                    .border_1()
                                    .border_color(white().opacity(0.85))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(white())
                                    .caption()
                                    .child("↔"),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(Space::TIGHT)
                                    .left(Space::TIGHT)
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(gpui_kit::black().opacity(0.6))
                                    .text_color(white())
                                    .caption()
                                    .child(left_label),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(Space::TIGHT)
                                    .right(Space::TIGHT)
                                    .px(Space::TIGHT)
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(cx.theme().primary.opacity(0.85))
                                    .text_color(cx.theme().primary_foreground)
                                    .caption()
                                    .child(right_label),
                            );
                    }

                    // Interactive visual crop overlay (GPU quads: scrim + crop frame + 8 drag handles)
                    if crop_editing {
                        let crop = s.crop;
                        let (src_w, src_h) = self.preview.source_size;
                        let primary_c = cx.theme().primary;
                        let crop_canvas = canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let iw = (f32::from(bounds.size.width) - 2.0).max(1.0);
                                let ih = (f32::from(bounds.size.height) - 2.0).max(1.0);
                                let ix = f32::from(bounds.origin.x) + 1.0 + (iw - flt_w) * 0.5;
                                let iy = f32::from(bounds.origin.y) + 1.0 + (ih - flt_h) * 0.5;
                                let cl = ix + (crop.left as f32 / src_w as f32) * flt_w;
                                let cr = ix + flt_w - (crop.right as f32 / src_w as f32) * flt_w;
                                let ct = iy + (crop.top as f32 / src_h as f32) * flt_h;
                                let cb = iy + flt_h - (crop.bottom as f32 / src_h as f32) * flt_h;
                                let cw = (cr - cl).max(2.0);
                                let ch = (cb - ct).max(2.0);
                                let scrim = gpui_kit::black().opacity(0.56);
                                // 4 darkened cropped-out regions around the active frame
                                if ct > iy {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(ix), gpui_kit::px(iy)),
                                            size(gpui_kit::px(flt_w), gpui_kit::px(ct - iy)),
                                        ),
                                        scrim,
                                    ));
                                }
                                if cb < iy + flt_h {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(ix), gpui_kit::px(cb)),
                                            size(
                                                gpui_kit::px(flt_w),
                                                gpui_kit::px((iy + flt_h - cb).max(0.0)),
                                            ),
                                        ),
                                        scrim,
                                    ));
                                }
                                if cl > ix {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(ix), gpui_kit::px(ct)),
                                            size(gpui_kit::px(cl - ix), gpui_kit::px(ch)),
                                        ),
                                        scrim,
                                    ));
                                }
                                if cr < ix + flt_w {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(cr), gpui_kit::px(ct)),
                                            size(
                                                gpui_kit::px((ix + flt_w - cr).max(0.0)),
                                                gpui_kit::px(ch),
                                            ),
                                        ),
                                        scrim,
                                    ));
                                }
                                // Crisp crop rectangle border + rule-of-thirds guides inside
                                window.paint_quad(quad(
                                    Bounds::new(
                                        point(gpui_kit::px(cl), gpui_kit::px(ct)),
                                        size(gpui_kit::px(cw), gpui_kit::px(ch)),
                                    ),
                                    gpui_kit::px(0.),
                                    transparent_black(),
                                    gpui_kit::px(2.),
                                    primary_c,
                                    Default::default(),
                                ));
                                let grid_c = white().opacity(0.28);
                                for k in [1.0_f32 / 3.0, 2.0 / 3.0] {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(cl + cw * k), gpui_kit::px(ct)),
                                            size(gpui_kit::px(1.), gpui_kit::px(ch)),
                                        ),
                                        grid_c,
                                    ));
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(cl), gpui_kit::px(ct + ch * k)),
                                            size(gpui_kit::px(cw), gpui_kit::px(1.)),
                                        ),
                                        grid_c,
                                    ));
                                }
                                // 4 edge drag bars + 4 corner squares
                                let bar_fill = white();
                                for (bx, by, bw, bh) in [
                                    (cl + cw * 0.5 - 14.0, ct - 2.5, 28.0, 5.0),
                                    (cl + cw * 0.5 - 14.0, cb - 2.5, 28.0, 5.0),
                                    (cl - 2.5, ct + ch * 0.5 - 14.0, 5.0, 28.0),
                                    (cr - 2.5, ct + ch * 0.5 - 14.0, 5.0, 28.0),
                                    (cl - 4.0, ct - 4.0, 9.0, 9.0),
                                    (cr - 5.0, ct - 4.0, 9.0, 9.0),
                                    (cl - 4.0, cb - 5.0, 9.0, 9.0),
                                    (cr - 5.0, cb - 5.0, 9.0, 9.0),
                                ] {
                                    window.paint_quad(quad(
                                        Bounds::new(
                                            point(gpui_kit::px(bx), gpui_kit::px(by)),
                                            size(gpui_kit::px(bw), gpui_kit::px(bh)),
                                        ),
                                        gpui_kit::px(2.),
                                        bar_fill,
                                        gpui_kit::px(1.),
                                        primary_c,
                                        Default::default(),
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .inset_0();
                        stage = stage.child(crop_canvas);
                    }

                    // Safe Frame overlay (90% Action Safe + 80% Title Safe + 3×3 grid, GPU quads)
                    if self.preview.safe_frame && !crop_editing {
                        let safe_canvas = canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let iw = (f32::from(bounds.size.width) - 2.0).max(1.0);
                                let ih = (f32::from(bounds.size.height) - 2.0).max(1.0);
                                let ix = f32::from(bounds.origin.x) + 1.0 + (iw - flt_w) * 0.5;
                                let iy = f32::from(bounds.origin.y) + 1.0 + (ih - flt_h) * 0.5;
                                // 90% Action Safe
                                let ax = ix + flt_w * 0.05;
                                let ay = iy + flt_h * 0.05;
                                window.paint_quad(quad(
                                    Bounds::new(
                                        point(gpui_kit::px(ax), gpui_kit::px(ay)),
                                        size(
                                            gpui_kit::px(flt_w * 0.90),
                                            gpui_kit::px(flt_h * 0.90),
                                        ),
                                    ),
                                    gpui_kit::px(0.),
                                    transparent_black(),
                                    gpui_kit::px(1.),
                                    white().opacity(0.48),
                                    Default::default(),
                                ));
                                // 80% Title Safe
                                let tx = ix + flt_w * 0.10;
                                let ty = iy + flt_h * 0.10;
                                window.paint_quad(quad(
                                    Bounds::new(
                                        point(gpui_kit::px(tx), gpui_kit::px(ty)),
                                        size(
                                            gpui_kit::px(flt_w * 0.80),
                                            gpui_kit::px(flt_h * 0.80),
                                        ),
                                    ),
                                    gpui_kit::px(0.),
                                    transparent_black(),
                                    gpui_kit::px(1.),
                                    gpui_kit::Hsla::from(gpui_kit::rgb(0xfbbf24)).opacity(0.62),
                                    Default::default(),
                                ));
                                // Subtle 3x3 rule-of-thirds hairlines
                                let grid = white().opacity(0.18);
                                for k in [1.0_f32 / 3.0, 2.0 / 3.0] {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(ix + flt_w * k), gpui_kit::px(iy)),
                                            size(gpui_kit::px(1.), gpui_kit::px(flt_h)),
                                        ),
                                        grid,
                                    ));
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(gpui_kit::px(ix), gpui_kit::px(iy + flt_h * k)),
                                            size(gpui_kit::px(flt_w), gpui_kit::px(1.)),
                                        ),
                                        grid,
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .inset_0();
                        stage = stage.child(safe_canvas).child(
                            div()
                                .absolute()
                                .bottom(Space::TIGHT)
                                .right(Space::TIGHT)
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(gpui_kit::black().opacity(0.58))
                                .text_size(px(10.))
                                .text_color(white().opacity(0.85))
                                .child("90% Action · 80% Title"),
                        );
                    }
                } else {
                    let msg = if let Some(err) = &self.preview.error {
                        err.clone()
                    } else if !self.preview.target_file_exists {
                        self.text(
                            "等待本地媒体文件以渲染预览",
                            "Waiting for media file to preview",
                        )
                        .to_owned()
                    } else {
                        self.text("正在载入预览帧…", "Loading preview frame…")
                            .to_owned()
                    };
                    stage = stage.child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(Space::CARD)
                            .caption()
                            .text_color(white().opacity(0.72))
                            .child(msg),
                    );
                }
            }

            let crop_toolbar = (self.preview.crop_edit_mode
                && !is_audio
                && !is_pdf
                && self.preview.compare_output.is_none()
                && self.preview.source_size.0 >= 16
                && self.preview.source_size.1 >= 16)
                .then(|| {
                    let crop = s.crop;
                    let (src_w, src_h) = self.preview.source_size;
                    let out_w = src_w.saturating_sub(crop.left + crop.right);
                    let out_h = src_h.saturating_sub(crop.top + crop.bottom);
                    div()
                        .w_full()
                        .px(Space::CONTROL)
                        .py(px(4.))
                        .rounded(Radius::CONTROL)
                        .bg(cx.theme().primary.opacity(if dark { 0.14 } else { 0.08 }))
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.32))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .child(
                            div()
                                .caption()
                                .text_color(if dark {
                                    cx.theme().sidebar_primary_foreground
                                } else {
                                    cx.theme().primary
                                })
                                .child(super::view::selectable_text(
                                    if theater {
                                        "preview-crop-hint-modal"
                                    } else {
                                        "preview-crop-hint"
                                    },
                                    if self.english {
                                        format!(
                                            "Drag edges to crop · Out {out_w}×{out_h} (T{} B{} L{} R{})",
                                            crop.top, crop.bottom, crop.left, crop.right
                                        )
                                    } else {
                                        format!(
                                            "拖拽四边手柄调整裁切 · 输出 {out_w}×{out_h} (上{} 下{} 左{} 右{})",
                                            crop.top, crop.bottom, crop.left, crop.right
                                        )
                                    },
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .flex_none()
                                .when(!crop.is_empty(), |r| {
                                    r.child(
                                        ui_button::compact_action(
                                            if theater {
                                                "trial-stage-crop-reset-modal"
                                            } else {
                                                "trial-stage-crop-reset"
                                            },
                                            Treatment::Secondary,
                                            cx,
                                        )
                                        .h(px(22.))
                                        .px(px(7.))
                                        .caption()
                                        .label(self.text("重置", "Reset"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.current_mut().crop = core::Crop::default();
                                            this.load_editor(window, cx);
                                            cx.notify();
                                        })),
                                    )
                                })
                                .child(
                                    ui_button::compact_action(
                                        if theater {
                                            "trial-stage-crop-done-modal"
                                        } else {
                                            "trial-stage-crop-done"
                                        },
                                        Treatment::Primary,
                                        cx,
                                    )
                                    .h(px(22.))
                                    .px(px(8.))
                                    .caption()
                                    .label(self.text("完成", "Done"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.preview.crop_edit_mode = false;
                                        this.preview.signature = 0;
                                        cx.notify();
                                    })),
                                ),
                        )
                });

            let mut body_inner = div()
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .min_w_0()
                .opacity(body_opacity)
                .children(crop_toolbar)
                .child(stage);

            if has_timeline {
                let dur = self.preview.duration.max(0.1);
                let play_frac = (self.preview.timestamp / dur).clamp(0., 1.) as f32;
                let in_frac = (s.trim_start / dur).clamp(0., 1.) as f32;
                let out_frac = (s.trim_end.unwrap_or(dur) / dur).clamp(in_frac as f64, 1.) as f32;
                let has_trim = s.trim_start > 0.05 || s.trim_end.is_some();
                let tl_slot = usize::from(theater);
                let measured_tl = self.preview.timeline_bounds[tl_slot].clone();

                let playhead_color = if dark {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xf59e0b))
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xea580c))
                };
                let trim_color = cx.theme().primary;
                let trim_active_color = if dark {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x60a5fa))
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x2563eb))
                };
                let track_bg = if dark {
                    white().opacity(0.10)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x4a5d7c)).opacity(0.15)
                };
                let dim_mask = if dark {
                    gpui_kit::black().opacity(0.36)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x334155)).opacity(0.12)
                };
                let drag_target = self.preview.dragging_timeline;
                let trim_in_col = if drag_target == Some(ScrubTarget::TrimStart) {
                    trim_active_color
                } else {
                    trim_color
                };
                let trim_out_col = if drag_target == Some(ScrubTarget::TrimEnd) {
                    trim_active_color
                } else {
                    trim_color
                };
                let trim_frame_col = if matches!(
                    drag_target,
                    Some(ScrubTarget::TrimStart | ScrubTarget::TrimEnd)
                ) {
                    trim_active_color
                } else {
                    trim_color
                };

                // Unified Precision NLE Trim & Scrub Track:
                // - Outer wrapper provides 14px horizontal breathing room for outward trim ears
                //   so handles at 0% and 100% never clip.
                // - Inner track has `.relative()` and ZERO horizontal padding so `on_prepaint`
                //   records the exact 0..1 track rectangle (0.0px pointer-to-playhead offset at
                //   every DPI and UI scale).
                // - Start ear extends OUTWARD to the left of `in_frac` (`[-12px, 0]`) and End ear
                //   extends OUTWARD to the right of `out_frac` (`[0, +12px]`), while the Playhead
                //   cap floats cleanly above the rail (`y = 0..11px`). All controls live on one
                //   cohesive timeline with zero hit-area overlap.
                let timeline = div()
                    .id(if theater {
                        "trial-preview-timeline-modal"
                    } else {
                        "trial-preview-timeline"
                    })
                    .w_full()
                    .px(px(14.))
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                        if let Some(target) = this.preview.dragging_timeline {
                            if ev.pressed_button != Some(MouseButton::Left) {
                                this.preview.dragging_timeline = None;
                            } else {
                                this.update_timeline_from_pointer(
                                    ev.position.x,
                                    target,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.preview.dragging_timeline = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            if this.preview.dragging_timeline.is_some() {
                                this.preview.dragging_timeline = None;
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .id(if theater {
                                "trial-preview-track-modal"
                            } else {
                                "trial-preview-track"
                            })
                            .relative()
                            .w_full()
                            .h(px(36.))
                            .cursor_pointer()
                            .on_prepaint(move |bounds, _, _| {
                                measured_tl.set(bounds);
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    // Clicking anywhere on the main track or above-rail playhead
                                    // controls ONLY playback progress (exact 0.0px alignment).
                                    this.preview.dragging_timeline = Some(ScrubTarget::Playhead);
                                    this.update_timeline_from_pointer(
                                        ev.position.x,
                                        ScrubTarget::Playhead,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            // 1. Unified base track groove (y = 16..26, height 10px)
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(16.))
                                    .h(px(10.))
                                    .rounded(px(4.))
                                    .bg(track_bg)
                                    .overflow_hidden()
                                    // Subtle dim mask before trim_start
                                    .when(in_frac > 0.002, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(relative(in_frac))
                                                .bg(dim_mask),
                                        )
                                    })
                                    // Subtle dim mask after trim_end
                                    .when(out_frac < 0.998, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(out_frac))
                                                .right_0()
                                                .bg(dim_mask),
                                        )
                                    })
                                    // Active kept interval fill [in_frac .. out_frac]
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(relative(in_frac))
                                            .w(relative((out_frac - in_frac).max(0.004)))
                                            .bg(trim_frame_col.opacity(if has_trim {
                                                if dark { 0.28 } else { 0.22 }
                                            } else if dark {
                                                0.16
                                            } else {
                                                0.12
                                            })),
                                    )
                                    // Warm amber playback progress bar aligned to play_frac
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(3.))
                                            .bottom(px(3.))
                                            .left_0()
                                            .w(relative(play_frac))
                                            .rounded_full()
                                            .bg(playhead_color.opacity(if dark {
                                                0.88
                                            } else {
                                                0.82
                                            })),
                                    ),
                            )
                            // 2. Unified top & bottom trim frame rails connecting Start & End ears
                            .child(
                                div()
                                    .absolute()
                                    .top(px(12.))
                                    .h(px(18.))
                                    .left(relative(in_frac))
                                    .w(relative((out_frac - in_frac).max(0.004)))
                                    .border_t_2()
                                    .border_b_2()
                                    .border_color(trim_frame_col.opacity(if has_trim {
                                        if dark { 0.86 } else { 0.78 }
                                    } else if dark {
                                        0.38
                                    } else {
                                        0.34
                                    })),
                            )
                            // 3. Outward Left Trim Start Ear (`in_x - 12px .. in_x`)
                            .child({
                                let active = drag_target == Some(ScrubTarget::TrimStart);
                                div()
                                    .id(if theater {
                                        "trial-preview-trim-in-modal"
                                    } else {
                                        "trial-preview-trim-in"
                                    })
                                    .absolute()
                                    .top(px(11.))
                                    .left(relative(in_frac))
                                    .ml(px(-12.))
                                    .w(px(12.))
                                    .h(px(20.))
                                    .rounded_l(px(5.))
                                    .rounded_r(px(1.))
                                    .bg(trim_in_col)
                                    .when(active, |el| {
                                        el.border_1().border_color(white().opacity(0.9))
                                    })
                                    .shadow_xs()
                                    .cursor(gpui_kit::CursorStyle::ResizeLeftRight)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.preview.dragging_timeline =
                                                Some(ScrubTarget::TrimStart);
                                            this.update_timeline_from_pointer(
                                                ev.position.x,
                                                ScrubTarget::TrimStart,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(white().opacity(0.92)),
                                    )
                            })
                            // 4. Outward Right Trim End Ear (`out_x .. out_x + 12px`)
                            .child({
                                let active = drag_target == Some(ScrubTarget::TrimEnd);
                                div()
                                    .id(if theater {
                                        "trial-preview-trim-out-modal"
                                    } else {
                                        "trial-preview-trim-out"
                                    })
                                    .absolute()
                                    .top(px(11.))
                                    .left(relative(out_frac))
                                    .w(px(12.))
                                    .h(px(20.))
                                    .rounded_r(px(5.))
                                    .rounded_l(px(1.))
                                    .bg(trim_out_col)
                                    .when(active, |el| {
                                        el.border_1().border_color(white().opacity(0.9))
                                    })
                                    .shadow_xs()
                                    .cursor(gpui_kit::CursorStyle::ResizeLeftRight)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.preview.dragging_timeline =
                                                Some(ScrubTarget::TrimEnd);
                                            this.update_timeline_from_pointer(
                                                ev.position.x,
                                                ScrubTarget::TrimEnd,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(white().opacity(0.92)),
                                    )
                            })
                            // 5. Playhead Vertical Needle spanning cleanly through the unified rail
                            .child(
                                div()
                                    .absolute()
                                    .top(px(9.))
                                    .left(relative(play_frac))
                                    .ml(gpui_kit::px(-1.))
                                    .w(gpui_kit::px(2.))
                                    .h(px(24.))
                                    .rounded_full()
                                    .bg(playhead_color)
                                    .shadow_xs(),
                            )
                            // 6. Playhead Floating Top Cap (above the rail, never overlaps trim ears)
                            .child({
                                let active = drag_target == Some(ScrubTarget::Playhead);
                                div()
                                    .id(if theater {
                                        "trial-preview-playhead-cap-modal"
                                    } else {
                                        "trial-preview-playhead-cap"
                                    })
                                    .absolute()
                                    .top(px(0.))
                                    .left(relative(play_frac))
                                    .ml(px(-5.5))
                                    .w(px(11.))
                                    .h(px(11.))
                                    .rounded_t(px(3.5))
                                    .rounded_b(px(6.))
                                    .bg(playhead_color)
                                    .border_1()
                                    .border_color(if active {
                                        white()
                                    } else if dark {
                                        gpui_kit::Hsla::from(gpui_kit::rgb(0x161a22))
                                    } else {
                                        white()
                                    })
                                    .shadow_sm()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.preview.dragging_timeline =
                                                Some(ScrubTarget::Playhead);
                                            this.update_timeline_from_pointer(
                                                ev.position.x,
                                                ScrubTarget::Playhead,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(4.))
                                            .rounded_full()
                                            .bg(white().opacity(0.92)),
                                    )
                            }),
                    );

                let play_morph = motion::value_curved(
                    if theater {
                        "trial-preview-play-morph-modal"
                    } else {
                        "trial-preview-play-morph"
                    },
                    f32::from(self.preview.playing),
                    motion::PANEL,
                    window,
                    cx,
                );
                let play_label = self.text("预览播放", "Play");
                let pause_label = self.text("暂停预览", "Pause");
                let primary_tint = cx.theme().primary;
                let play_btn = ui_button::compact_action(
                    if theater {
                        "trial-preview-play-modal"
                    } else {
                        "trial-preview-play"
                    },
                    Treatment::Secondary,
                    cx,
                )
                .border_color(if self.preview.playing {
                    primary_tint.opacity(0.6)
                } else {
                    cx.theme().border
                })
                .bg(primary_tint.opacity(0.14 * play_morph))
                .accessibility_label(if self.preview.playing {
                    pause_label
                } else {
                    play_label
                })
                .child(
                    div()
                        .relative()
                        .size(px(14.))
                        .flex_shrink_0()
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(1.0 - play_morph)
                                .child(Icon::new(IconName::Play).size(px(13. - 5. * play_morph))),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(2.5))
                                .opacity(play_morph)
                                .child(
                                    div()
                                        .w(px(2.5))
                                        .h(px(6. + 5. * play_morph))
                                        .rounded_full()
                                        .bg(primary_tint),
                                )
                                .child(
                                    div()
                                        .w(px(2.5))
                                        .h(px(6. + 5. * play_morph))
                                        .rounded_full()
                                        .bg(primary_tint),
                                ),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .w(px(if self.english { 38. } else { 52. }))
                        .h(px(16.))
                        .overflow_hidden()
                        .caption()
                        .child(
                            div()
                                .absolute()
                                .top(px(-10. * play_morph))
                                .opacity(1. - play_morph)
                                .whitespace_nowrap()
                                .child(play_label),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(px(10. * (1. - play_morph)))
                                .text_color(primary_tint)
                                .opacity(play_morph)
                                .whitespace_nowrap()
                                .child(pause_label),
                        ),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_preview_playback(window, cx);
                }));

                let transport = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(Space::TIGHT)
                            .child(play_btn)
                            .when(has_playable_audio, |el| {
                                el.child(
                                    ui_button::compact_switch(
                                        if theater {
                                            "trial-preview-mute-modal"
                                        } else {
                                            "trial-preview-mute"
                                        },
                                        !audio_muted,
                                        self.text("声音", "Sound"),
                                        window,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let next =
                                                !this.preview.audio_muted.load(Ordering::Relaxed);
                                            this.preview.audio_muted.store(next, Ordering::Relaxed);
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(
                                has_playable_audio && (is_audio || audio_edits_active),
                                |el| {
                                    el.child(
                                        ui_button::compact_pair_track(cx)
                                            .child(
                                                ui_button::compact_pair_item(
                                                    if theater {
                                                        "trial-preview-ab-orig-modal"
                                                    } else {
                                                        "trial-preview-ab-orig"
                                                    },
                                                    audio_ab_orig,
                                                    self.text("原声", "Orig"),
                                                    window,
                                                    cx,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if !this
                                                        .preview
                                                        .audio_ab_original
                                                        .load(Ordering::Relaxed)
                                                    {
                                                        this.preview
                                                            .audio_ab_original
                                                            .store(true, Ordering::Relaxed);
                                                        this.preview
                                                            .audio_flush_req
                                                            .store(true, Ordering::Relaxed);
                                                        cx.notify();
                                                    }
                                                })),
                                            )
                                            .child(
                                                ui_button::compact_pair_item(
                                                    if theater {
                                                        "trial-preview-ab-fx-modal"
                                                    } else {
                                                        "trial-preview-ab-fx"
                                                    },
                                                    !audio_ab_orig,
                                                    self.text("效果", "FX"),
                                                    window,
                                                    cx,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this
                                                        .preview
                                                        .audio_ab_original
                                                        .load(Ordering::Relaxed)
                                                    {
                                                        this.preview
                                                            .audio_ab_original
                                                            .store(false, Ordering::Relaxed);
                                                        this.preview
                                                            .audio_flush_req
                                                            .store(true, Ordering::Relaxed);
                                                        cx.notify();
                                                    }
                                                })),
                                            ),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .caption()
                                    .pl(px(2.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{} / {}",
                                        format_timecode(self.preview.timestamp),
                                        format_timecode(dur)
                                    )),
                            )
                            .when(has_trim || (s.speed - 1.0).abs() > 0.005, |el| {
                                let in_t = s.trim_start.clamp(0.0, dur);
                                let out_t = s.trim_end.unwrap_or(dur).clamp(in_t, dur);
                                let raw_span = (out_t - in_t).max(0.0);
                                let eff_span = if (s.speed - 1.0).abs() > 0.005 {
                                    raw_span / s.speed.clamp(0.25, 4.0)
                                } else {
                                    raw_span
                                };
                                let span_label = if (s.speed - 1.0).abs() > 0.005 {
                                    if self.english {
                                        format!(
                                            "{}–{} ({} → {})",
                                            format_timecode(in_t),
                                            format_timecode(out_t),
                                            format_timecode(raw_span),
                                            format_timecode(eff_span)
                                        )
                                    } else {
                                        format!(
                                            "片段 {}–{}（{} → {}）",
                                            format_timecode(in_t),
                                            format_timecode(out_t),
                                            format_timecode(raw_span),
                                            format_timecode(eff_span)
                                        )
                                    }
                                } else if self.english {
                                    format!(
                                        "{}–{} ({})",
                                        format_timecode(in_t),
                                        format_timecode(out_t),
                                        format_timecode(raw_span)
                                    )
                                } else {
                                    format!(
                                        "片段 {}–{}（{}）",
                                        format_timecode(in_t),
                                        format_timecode(out_t),
                                        format_timecode(raw_span)
                                    )
                                };
                                el.child(
                                    div()
                                        .caption()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.20
                                        } else {
                                            0.12
                                        }))
                                        .text_color(if dark {
                                            cx.theme().sidebar_primary_foreground
                                        } else {
                                            cx.theme().primary
                                        })
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(span_label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .child(
                                ui_button::compact_action(
                                    if theater {
                                        "trial-preview-set-in-modal"
                                    } else {
                                        "trial-preview-set-in"
                                    },
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(self.text("设为起点", "Set In"))
                                .disabled(self.busy())
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let t = (this.preview.timestamp * 10.).round() / 10.;
                                        let end = this.current().trim_end;
                                        this.current_mut().trim_start =
                                            end.map_or(t, |e| t.min((e - 0.1).max(0.)));
                                        this.load_editor(window, cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                ui_button::compact_action(
                                    if theater {
                                        "trial-preview-set-out-modal"
                                    } else {
                                        "trial-preview-set-out"
                                    },
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(self.text("设为终点", "Set Out"))
                                .disabled(self.busy())
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let t = (this.preview.timestamp * 10.).round() / 10.;
                                        let start = this.current().trim_start;
                                        this.current_mut().trim_end = Some(t.max(start + 0.1));
                                        this.load_editor(window, cx);
                                        cx.notify();
                                    },
                                )),
                            )
                            .when(has_trim, |el| {
                                el.child(
                                    ui_button::compact_action(
                                        if theater {
                                            "trial-preview-clear-trim-modal"
                                        } else {
                                            "trial-preview-clear-trim"
                                        },
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .caption()
                                    .label(self.text("清除", "Clear"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            let cur = this.current_mut();
                                            cur.trim_start = 0.;
                                            cur.trim_end = None;
                                            this.load_editor(window, cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    );

                body_inner = body_inner.child(timeline).child(transport);
            }

            if let Some(info_text) = &self.preview.test_clip_info {
                let clip_path = self.preview.test_clip_path.clone();
                body_inner = body_inner.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::CONTROL)
                        .px(Space::CONTROL)
                        .py(Space::TIGHT)
                        .rounded(Radius::CONTROL)
                        .bg(cx.theme().primary.opacity(0.1))
                        .child(div().caption().text_color(cx.theme().foreground).child(
                            super::view::selectable_text(
                                if theater {
                                    "preview-test-clip-info-modal"
                                } else {
                                    "preview-test-clip-info"
                                },
                                info_text.clone(),
                            ),
                        ))
                        .when_some(clip_path, |el, p| {
                            let p_inapp = p.clone();
                            let clip_has_audio = info.has_audio && s.audio != core::Audio::Remove;
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(Space::TIGHT)
                                    .child(
                                        ui_button::compact_action(
                                            if theater {
                                                "trial-preview-play-clip-modal"
                                            } else {
                                                "trial-preview-play-clip"
                                            },
                                            Treatment::Primary,
                                            cx,
                                        )
                                        .caption()
                                        .label(self.text("软件内回放", "Play in app"))
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.open_test_clip_in_theater(
                                                    p_inapp.clone(),
                                                    5.0,
                                                    clip_has_audio,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        ui_button::compact_action(
                                            if theater {
                                                "trial-preview-open-clip-modal"
                                            } else {
                                                "trial-preview-open-clip"
                                            },
                                            Treatment::Secondary,
                                            cx,
                                        )
                                        .caption()
                                        .label(self.text("外部打开", "External"))
                                        .on_click(move |_, _, cx| cx.open_with_system(&p)),
                                    ),
                            )
                        }),
                );
            }

            // Smoothly interpolate height from 0 to full natural height during expand/collapse
            let base_height = f32::from(stage_height)
                + if has_timeline { 96. } else { 0. }
                + if self.preview.test_clip_info.is_some() {
                    44.
                } else {
                    0.
                };
            let animated_body = if theater || expand_progress >= 0.995 {
                body_inner
            } else {
                div()
                    .w_full()
                    .h(px(base_height * expand_progress))
                    .overflow_hidden()
                    .child(body_inner)
            };
            card = card.child(animated_body);
        }

        Some(card.into_any_element())
    }
}

trait OptionReplaceExt<T> {
    fn replace_opt(&mut self, next: Option<T>) -> Option<T>;
}

impl<T> OptionReplaceExt<T> for Option<T> {
    fn replace_opt(&mut self, next: Option<T>) -> Option<T> {
        std::mem::replace(self, next)
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn bmp_header_wraps_bgra_pixels_cleanly() {
        let bgra = vec![
            10u8, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255,
        ];
        let bmp = bmp_bytes_from_bgra(2, 2, &bgra).expect("valid 2x2 bmp");
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp.len(), 54 + 16);
        assert_eq!(&bmp[54..], bgra.as_slice());
    }

    #[test]
    fn timecode_formatting_handles_minutes_and_hours() {
        assert_eq!(format_timecode(0.0), "00:00.0");
        assert_eq!(format_timecode(65.4), "01:05.4");
        assert_eq!(format_timecode(3661.2), "01:01:01.2");
    }
}
