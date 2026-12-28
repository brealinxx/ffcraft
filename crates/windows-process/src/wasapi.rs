//! Minimal, zero-dependency Windows WASAPI shared-mode audio output.
//!
//! Uses direct COM vtables (`IMMDeviceEnumerator` -> `IMMDevice` -> `IAudioClient` ->
//! `IAudioRenderClient`) with `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` so the OS audio engine
//! handles hardware sample-rate / channel conversion seamlessly for any output device.
#![cfg(windows)]

use std::{
    collections::VecDeque,
    ffi::c_void,
    io,
    ptr::{null, null_mut},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
};
use windows_sys::core::GUID;

const E_RENDER: u32 = 0;
const E_CONSOLE: u32 = 0;
const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const SPEAKER_FRONT_LEFT_RIGHT: u32 = 0x3;

const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xBCDE_0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};
const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID {
    data1: 0xA956_64D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};
const IID_IAUDIO_CLIENT: GUID = GUID {
    data1: 0x1CB9_AD4C,
    data2: 0xDBFA,
    data3: 0x4C32,
    data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
};
const IID_IAUDIO_RENDER_CLIENT: GUID = GUID {
    data1: 0xF294_ACFC,
    data2: 0x3146,
    data3: 0x4483,
    data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
};
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID {
    data1: 0x0000_0003,
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WaveFormatExtensible {
    format: WaveFormatEx,
    w_valid_bits_per_sample: u16,
    dw_channel_mask: u32,
    sub_format: GUID,
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IMMDeviceEnumeratorVtbl {
    base: IUnknownVtbl,
    enum_audio_endpoints: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32,
    get_default_audio_endpoint:
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut IMMDevice) -> i32,
}

#[repr(C)]
struct IMMDeviceEnumerator {
    vtbl: *const IMMDeviceEnumeratorVtbl,
}

#[repr(C)]
struct IMMDeviceVtbl {
    base: IUnknownVtbl,
    activate: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32,
}

#[repr(C)]
struct IMMDevice {
    vtbl: *const IMMDeviceVtbl,
}

#[repr(C)]
struct IAudioClientVtbl {
    base: IUnknownVtbl,
    initialize: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        i64,
        i64,
        *const WaveFormatEx,
        *const GUID,
    ) -> i32,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_stream_latency: unsafe extern "system" fn(*mut c_void, *mut i64) -> i32,
    get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    is_format_supported:
        unsafe extern "system" fn(*mut c_void, u32, *const WaveFormatEx, *mut *mut c_void) -> i32,
    get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    get_device_period: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> i32,
    start: unsafe extern "system" fn(*mut c_void) -> i32,
    stop: unsafe extern "system" fn(*mut c_void) -> i32,
    reset: unsafe extern "system" fn(*mut c_void) -> i32,
    set_event_handle: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    get_service: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IAudioClient {
    vtbl: *const IAudioClientVtbl,
}

#[repr(C)]
struct IAudioRenderClientVtbl {
    base: IUnknownVtbl,
    get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
}

#[repr(C)]
struct IAudioRenderClient {
    vtbl: *const IAudioRenderClientVtbl,
}

struct ComPtr<T> {
    ptr: *mut T,
}

impl<T> ComPtr<T> {
    fn new(ptr: *mut T) -> Option<Self> {
        (!ptr.is_null()).then_some(Self { ptr })
    }
    fn as_ptr(&self) -> *mut T {
        self.ptr
    }
}

impl<T> Drop for ComPtr<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: every COM interface layout begins with an IUnknownVtbl pointer.
            unsafe {
                let vtbl = *(self.ptr as *const *const IUnknownVtbl);
                ((*vtbl).release)(self.ptr.cast());
            }
        }
    }
}

fn hr_err(stage: &'static str, hr: i32) -> io::Error {
    io::Error::other(format!(
        "WASAPI {stage} failed (HRESULT 0x{:08x})",
        hr as u32
    ))
}

struct RingState {
    samples: VecDeque<f32>,
    max_samples: usize,
    stop: bool,
}

struct SharedAudio {
    ring: Mutex<RingState>,
    space_cv: Condvar,
    muted: AtomicBool,
    frames_written: AtomicU64,
    frames_pushed: AtomicU64,
    frames_popped: AtomicU64,
    hw_padding_frames: AtomicU32,
    hw_padding_us: AtomicU64,
    stream_latency_frames: AtomicU32,
    origin_instant: Instant,
}

/// Lock-free, thread-safe reader for live audible WASAPI playback timing.
#[derive(Clone)]
pub struct WasapiClock {
    sample_rate: u32,
    shared: Arc<SharedAudio>,
}

impl WasapiClock {
    /// Total PCM frames pushed into the player since open.
    pub fn pushed_frames(&self) -> u64 {
        self.shared.frames_pushed.load(Ordering::Acquire)
    }

    /// Estimated PCM frames that have actually exited the Windows audio endpoint
    /// (accounting for ring buffer, WASAPI hardware padding, sub-tick interpolation,
    /// and downstream mixer/driver stream latency).
    pub fn played_frames(&self) -> f64 {
        let popped = self.shared.frames_popped.load(Ordering::Acquire);
        let padding = self.shared.hw_padding_frames.load(Ordering::Acquire) as u64;
        let sampled_us = self.shared.hw_padding_us.load(Ordering::Acquire);
        let now_us = self.shared.origin_instant.elapsed().as_micros() as u64;
        let dt_secs = (now_us.saturating_sub(sampled_us) as f64 / 1_000_000.0).min(0.015);
        let interp_frames = dt_secs * self.sample_rate as f64;
        let latency = self.shared.stream_latency_frames.load(Ordering::Relaxed) as f64;
        let base_played = popped.saturating_sub(padding) as f64;
        let est_played = (base_played + interp_frames).min(popped as f64);
        (est_played - latency).max(0.0)
    }

    /// Remaining audio seconds queued in ring buffer + WASAPI endpoint + mixer latency.
    pub fn buffered_seconds(&self) -> f64 {
        let pushed = self.pushed_frames() as f64;
        let played = self.played_frames();
        (pushed - played).max(0.0) / self.sample_rate as f64
    }
}

/// Safe handle to a live native Windows WASAPI shared-mode stereo Float32 audio stream.
pub struct WasapiPlayer {
    sample_rate: u32,
    channels: u16,
    shared: Arc<SharedAudio>,
    worker: Option<JoinHandle<()>>,
}

fn aligned_ring_capacity(sample_rate: u32, channels: u16) -> usize {
    let ch = (channels.clamp(1, 2)) as usize;
    // Hold up to ~150ms of whole multi-channel frames so interleaved L/R samples never split
    // while keeping seek, mute, A/B switching, and A/V sync tight.
    let max_frames = ((sample_rate.max(8_000) as usize) * 15 / 100).max(1);
    max_frames * ch
}

impl WasapiPlayer {
    /// Open the default Windows audio playback endpoint at `sample_rate` Hz (stereo float32).
    pub fn open(sample_rate: u32, channels: u16) -> io::Result<Self> {
        let sample_rate = sample_rate.max(8_000);
        let channels = channels.clamp(1, 2);
        let max_samples = aligned_ring_capacity(sample_rate, channels);
        let shared = Arc::new(SharedAudio {
            ring: Mutex::new(RingState {
                samples: VecDeque::with_capacity(max_samples),
                max_samples,
                stop: false,
            }),
            space_cv: Condvar::new(),
            muted: AtomicBool::new(false),
            frames_written: AtomicU64::new(0),
            frames_pushed: AtomicU64::new(0),
            frames_popped: AtomicU64::new(0),
            hw_padding_frames: AtomicU32::new(0),
            hw_padding_us: AtomicU64::new(0),
            stream_latency_frames: AtomicU32::new(0),
            origin_instant: Instant::now(),
        });

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<io::Result<()>>();
        let shared_worker = shared.clone();
        let worker = thread::Builder::new()
            .name("ffcraft-wasapi".into())
            .spawn(move || {
                run_wasapi_pump(sample_rate, channels, shared_worker, ready_tx);
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                sample_rate,
                channels,
                shared,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(io::Error::other("WASAPI worker terminated before init"))
            }
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Return a lightweight lock-free clock handle for cross-thread A/V synchronization.
    pub fn clock(&self) -> WasapiClock {
        WasapiClock {
            sample_rate: self.sample_rate,
            shared: self.shared.clone(),
        }
    }

    /// Total PCM frames pushed into the player since open.
    pub fn pushed_frames(&self) -> u64 {
        self.shared.frames_pushed.load(Ordering::Acquire)
    }

    /// Remaining seconds of queued audio not yet emitted by the output endpoint.
    pub fn buffered_seconds(&self) -> f64 {
        self.clock().buffered_seconds()
    }

    /// Push interleaved `f32` PCM samples. Blocks briefly if the ring buffer is full,
    /// returning `false` if cancelled or stopped.
    pub fn push_interleaved_f32(&self, samples: &[f32], cancel: &AtomicBool) -> bool {
        let ch = (self.channels as usize).max(1);
        let valid_len = samples.len() - (samples.len() % ch);
        if valid_len == 0 {
            return !cancel.load(Ordering::Relaxed);
        }
        let mut offset = 0usize;
        let mut guard = match self.shared.ring.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        while offset < valid_len {
            if guard.stop || cancel.load(Ordering::Relaxed) {
                return false;
            }
            let free = guard.max_samples.saturating_sub(guard.samples.len());
            let free_aligned = free - (free % ch);
            if free_aligned > 0 {
                let take = free_aligned.min(valid_len - offset);
                guard
                    .samples
                    .extend(samples[offset..offset + take].iter().copied());
                self.shared
                    .frames_pushed
                    .fetch_add((take / ch) as u64, Ordering::Release);
                offset += take;
            } else {
                let wait = self
                    .shared
                    .space_cv
                    .wait_timeout(guard, Duration::from_millis(12));
                guard = match wait {
                    Ok((g, _)) => g,
                    Err(_) => return false,
                };
            }
        }
        true
    }

    /// Toggle mute without closing or resetting the audio endpoint.
    pub fn set_muted(&self, muted: bool) {
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    /// Drop queued samples immediately (used on scrub or A/B audio toggle).
    pub fn flush(&self) {
        if let Ok(mut guard) = self.shared.ring.lock() {
            let dropped_frames = (guard.samples.len() / (self.channels as usize).max(1)) as u64;
            guard.samples.clear();
            if dropped_frames > 0 {
                self.shared
                    .frames_popped
                    .fetch_add(dropped_frames, Ordering::Release);
            }
            self.shared.space_cv.notify_all();
        }
    }

    /// Approximate total seconds written to the WASAPI endpoint since open.
    pub fn rendered_seconds(&self) -> f64 {
        self.shared.frames_written.load(Ordering::Relaxed) as f64 / self.sample_rate as f64
    }

    /// Stop playback and join the audio pump thread.
    pub fn stop(&mut self) {
        if let Ok(mut guard) = self.shared.ring.lock() {
            guard.stop = true;
            guard.samples.clear();
            self.shared.space_cv.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WasapiPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_wave_format_extensible(sample_rate: u32, channels: u16) -> WaveFormatExtensible {
    let block_align = channels * 4;
    let avg_bytes = sample_rate * block_align as u32;
    let channel_mask = if channels == 1 {
        0x4 // SPEAKER_FRONT_CENTER
    } else {
        SPEAKER_FRONT_LEFT_RIGHT
    };
    WaveFormatExtensible {
        format: WaveFormatEx {
            w_format_tag: WAVE_FORMAT_EXTENSIBLE,
            n_channels: channels,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: avg_bytes,
            n_block_align: block_align,
            w_bits_per_sample: 32,
            cb_size: 22,
        },
        w_valid_bits_per_sample: 32,
        dw_channel_mask: channel_mask,
        sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

fn build_wave_format_float(sample_rate: u32, channels: u16) -> WaveFormatEx {
    let block_align = channels * 4;
    WaveFormatEx {
        w_format_tag: WAVE_FORMAT_IEEE_FLOAT,
        n_channels: channels,
        n_samples_per_sec: sample_rate,
        n_avg_bytes_per_sec: sample_rate * block_align as u32,
        n_block_align: block_align,
        w_bits_per_sample: 32,
        cb_size: 0,
    }
}

struct ComGuard {
    uninit: bool,
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: paired with successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn run_wasapi_pump(
    sample_rate: u32,
    channels: u16,
    shared: Arc<SharedAudio>,
    ready_tx: std::sync::mpsc::Sender<io::Result<()>>,
) {
    // SAFETY: initializes COM apartment for this dedicated worker thread; ComGuard uninitializes on exit.
    let init_hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
    if init_hr < 0 && init_hr != RPC_E_CHANGED_MODE {
        let _ = ready_tx.send(Err(hr_err("CoInitializeEx", init_hr)));
        return;
    }
    let _com_guard = ComGuard {
        uninit: init_hr >= 0,
    };

    let mut enumerator_raw: *mut c_void = null_mut();
    // SAFETY: valid CLSID/IID pointers for standard Windows MMDeviceEnumerator.
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator_raw,
        )
    };
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("CoCreateInstance(MMDeviceEnumerator)", hr)));
        return;
    }
    let Some(enumerator) = ComPtr::new(enumerator_raw.cast::<IMMDeviceEnumerator>()) else {
        let _ = ready_tx.send(Err(io::Error::other("WASAPI null IMMDeviceEnumerator")));
        return;
    };

    let mut device_raw: *mut IMMDevice = null_mut();
    // SAFETY: enumerator is a live IMMDeviceEnumerator COM pointer.
    let hr = unsafe {
        ((*(*enumerator.as_ptr()).vtbl).get_default_audio_endpoint)(
            enumerator.as_ptr().cast(),
            E_RENDER,
            E_CONSOLE,
            &mut device_raw,
        )
    };
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("GetDefaultAudioEndpoint", hr)));
        return;
    }
    let Some(device) = ComPtr::new(device_raw) else {
        let _ = ready_tx.send(Err(io::Error::other("WASAPI null IMMDevice")));
        return;
    };

    let mut client_raw: *mut c_void = null_mut();
    // SAFETY: device is a live IMMDevice COM pointer activating IAudioClient.
    let hr = unsafe {
        ((*(*device.as_ptr()).vtbl).activate)(
            device.as_ptr().cast(),
            &IID_IAUDIO_CLIENT,
            CLSCTX_ALL,
            null_mut(),
            &mut client_raw,
        )
    };
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("IMMDevice::Activate(IAudioClient)", hr)));
        return;
    }
    let Some(client) = ComPtr::new(client_raw.cast::<IAudioClient>()) else {
        let _ = ready_tx.send(Err(io::Error::other("WASAPI null IAudioClient")));
        return;
    };

    // 60ms shared buffer (600,000 * 100ns units) keeps glitch-free playback and crisp seek/A-B response.
    let buffer_duration_hns: i64 = 600_000;
    let stream_flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let fmt_ext = build_wave_format_extensible(sample_rate, channels);
    // SAFETY: fmt_ext is a valid packed WAVEFORMATEXTENSIBLE whose prefix is WAVEFORMATEX.
    let mut hr = unsafe {
        ((*(*client.as_ptr()).vtbl).initialize)(
            client.as_ptr().cast(),
            AUDCLNT_SHAREMODE_SHARED,
            stream_flags,
            buffer_duration_hns,
            0,
            (&fmt_ext as *const WaveFormatExtensible).cast::<WaveFormatEx>(),
            null(),
        )
    };
    if hr < 0 {
        let fmt_plain = build_wave_format_float(sample_rate, channels);
        // SAFETY: fallback to plain WAVEFORMATEX IEEE float.
        hr = unsafe {
            ((*(*client.as_ptr()).vtbl).initialize)(
                client.as_ptr().cast(),
                AUDCLNT_SHAREMODE_SHARED,
                stream_flags,
                buffer_duration_hns,
                0,
                &fmt_plain as *const WaveFormatEx,
                null(),
            )
        };
    }
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("IAudioClient::Initialize", hr)));
        return;
    }

    let mut buffer_frames: u32 = 0;
    // SAFETY: client is initialized; buffer_frames is a writable u32.
    let hr = unsafe {
        ((*(*client.as_ptr()).vtbl).get_buffer_size)(client.as_ptr().cast(), &mut buffer_frames)
    };
    if hr < 0 || buffer_frames == 0 {
        let _ = ready_tx.send(Err(hr_err("IAudioClient::GetBufferSize", hr)));
        return;
    }

    let mut latency_hns: i64 = 0;
    // SAFETY: client is initialized; GetStreamLatency returns downstream audio engine latency in 100ns units.
    let lat_hr = unsafe {
        ((*(*client.as_ptr()).vtbl).get_stream_latency)(client.as_ptr().cast(), &mut latency_hns)
    };
    if lat_hr >= 0 && latency_hns > 0 {
        // Cap at 100ms to guard against anomalous virtual audio drivers.
        let latency_secs = (latency_hns as f64 / 10_000_000.0).min(0.10);
        let latency_frames = (latency_secs * sample_rate as f64).round() as u32;
        shared
            .stream_latency_frames
            .store(latency_frames, Ordering::Relaxed);
    }

    let mut render_raw: *mut c_void = null_mut();
    // SAFETY: client is initialized; requesting standard IAudioRenderClient service.
    let hr = unsafe {
        ((*(*client.as_ptr()).vtbl).get_service)(
            client.as_ptr().cast(),
            &IID_IAUDIO_RENDER_CLIENT,
            &mut render_raw,
        )
    };
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("IAudioClient::GetService", hr)));
        return;
    }
    let Some(render) = ComPtr::new(render_raw.cast::<IAudioRenderClient>()) else {
        let _ = ready_tx.send(Err(io::Error::other("WASAPI null IAudioRenderClient")));
        return;
    };

    // SAFETY: client is initialized and ready to start streaming.
    let hr = unsafe { ((*(*client.as_ptr()).vtbl).start)(client.as_ptr().cast()) };
    if hr < 0 {
        let _ = ready_tx.send(Err(hr_err("IAudioClient::Start", hr)));
        return;
    }

    let _ = ready_tx.send(Ok(()));

    let ch = channels as usize;
    let mut scratch: Vec<f32> = Vec::with_capacity(buffer_frames as usize * ch);

    loop {
        let mut padding: u32 = 0;
        // SAFETY: client is running; padding is a writable u32.
        let hr = unsafe {
            ((*(*client.as_ptr()).vtbl).get_current_padding)(client.as_ptr().cast(), &mut padding)
        };
        if hr < 0 {
            break;
        }
        let now_us = shared.origin_instant.elapsed().as_micros() as u64;
        shared.hw_padding_frames.store(padding, Ordering::Release);
        shared.hw_padding_us.store(now_us, Ordering::Release);

        let avail_frames = buffer_frames.saturating_sub(padding);
        if avail_frames == 0 {
            if let Ok(guard) = shared.ring.lock()
                && guard.stop
            {
                break;
            }
            thread::sleep(Duration::from_millis(3));
            continue;
        }

        let needed_samples = avail_frames as usize * ch;
        scratch.clear();
        let stopped = {
            let mut guard = match shared.ring.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            if guard.stop {
                true
            } else {
                let raw_take = guard.samples.len().min(needed_samples);
                let take = raw_take - (raw_take % ch);
                for _ in 0..take {
                    if let Some(v) = guard.samples.pop_front() {
                        scratch.push(v);
                    }
                }
                if take > 0 {
                    shared
                        .frames_popped
                        .fetch_add((take / ch) as u64, Ordering::Release);
                    shared.space_cv.notify_all();
                }
                false
            }
        };
        if stopped {
            break;
        }

        let take_frames = (scratch.len() / ch) as u32;
        if take_frames == 0 {
            // Let existing hardware-buffered frames drain naturally without padding untracked silence.
            thread::sleep(Duration::from_millis(3));
            continue;
        }

        let muted = shared.muted.load(Ordering::Relaxed);
        let mut data_ptr: *mut u8 = null_mut();
        // SAFETY: take_frames <= avail_frames <= buffer_frames - padding; GetBuffer returns valid memory for take_frames * ch f32s.
        let hr = unsafe {
            ((*(*render.as_ptr()).vtbl).get_buffer)(
                render.as_ptr().cast(),
                take_frames,
                &mut data_ptr,
            )
        };
        if hr < 0 {
            break;
        }

        let take_samples = take_frames as usize * ch;
        let flags = if muted || data_ptr.is_null() {
            AUDCLNT_BUFFERFLAGS_SILENT
        } else {
            // SAFETY: GetBuffer succeeded for take_frames > 0 and data_ptr is non-null, pointing to
            // take_frames * ch writable f32 samples (4-byte aligned by WASAPI).
            unsafe {
                let out = std::slice::from_raw_parts_mut(data_ptr.cast::<f32>(), take_samples);
                for i in 0..take_samples {
                    out[i] = scratch[i].clamp(-1.0, 1.0);
                }
            }
            0
        };

        // SAFETY: paired with GetBuffer(take_frames).
        let hr = unsafe {
            ((*(*render.as_ptr()).vtbl).release_buffer)(render.as_ptr().cast(), take_frames, flags)
        };
        if hr < 0 {
            break;
        }
        shared
            .frames_written
            .fetch_add(take_frames as u64, Ordering::Relaxed);
        let post_us = shared.origin_instant.elapsed().as_micros() as u64;
        shared
            .hw_padding_frames
            .store(padding.saturating_add(take_frames), Ordering::Release);
        shared.hw_padding_us.store(post_us, Ordering::Release);
        thread::sleep(Duration::from_millis(3));
    }

    // SAFETY: stop the live audio client cleanly before releasing COM interfaces.
    unsafe {
        let _ = ((*(*client.as_ptr()).vtbl).stop)(client.as_ptr().cast());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_ring_capacity_preserves_multi_channel_frame_boundaries() {
        for &rate in &[
            8_000u32, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 96_000,
        ] {
            for &ch in &[1u16, 2] {
                let cap = aligned_ring_capacity(rate, ch);
                assert!(cap >= ch as usize);
                assert_eq!(
                    cap % (ch as usize),
                    0,
                    "ring capacity {cap} misaligned for {rate}Hz/{ch}ch"
                );
            }
        }
    }

    #[test]
    fn wasapi_player_opens_or_reports_clean_error_without_panicking() {
        let _lock = crate::TEST_HANDLE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cancel = AtomicBool::new(false);
        match WasapiPlayer::open(48_000, 2) {
            Ok(mut player) => {
                let silence = vec![0.0f32; 4800 * 2];
                assert!(player.push_interleaved_f32(&silence, &cancel));
                player.set_muted(true);
                player.flush();
                player.stop();
            }
            Err(err) => {
                // Headless CI runners may have no active audio endpoint; error must be clean.
                assert!(!err.to_string().is_empty());
            }
        }
    }
}
