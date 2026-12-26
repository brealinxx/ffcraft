#![cfg(feature = "native-ffmpeg")]

use std::{f32::consts::TAU, fs::File, io::Write, path::PathBuf};

use libff::{Engine, EngineConfig, MediaStreamKind, ProgressPhase, TaskEvent, TaskState};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Assets/intro.png")
}

#[test]
fn native_backend_probes_and_transcodes_through_task_api() {
    let engine = Engine::new(EngineConfig::default()).expect("FFmpeg Libraries should initialize");
    let runtime = engine.runtime();
    assert_eq!(runtime.backend, "FFmpeg Libraries / ffmpeg-next");
    assert!(runtime.ffmpeg_versions.contains_key("avformat"));

    let mut probe = engine
        .probe(fixture())
        .expect("probe task should be accepted");
    let mut saw_probe_progress = false;
    let report = loop {
        match probe.recv().expect("probe event") {
            TaskEvent::Progress(progress) => {
                saw_probe_progress |= progress.phase == ProgressPhase::Probing;
            }
            TaskEvent::Completed(report) => break report,
            TaskEvent::State(TaskState::Queued | TaskState::Running) => {}
            TaskEvent::State(state) => panic!("unexpected terminal state: {state:?}"),
            TaskEvent::Failed(error) => panic!("probe failed: {error}"),
            TaskEvent::Cancelled => panic!("probe cancelled"),
        }
    };
    assert!(saw_probe_progress);
    assert!(
        report
            .streams
            .iter()
            .any(|stream| stream.kind == MediaStreamKind::Video)
    );

    let directory = tempfile::tempdir().expect("temporary output directory");
    let output = directory.path().join("transcoded.mp4");
    let transcode = engine
        .transcode(fixture(), &output, Default::default())
        .expect("transcode task should be accepted");
    let result = transcode.wait().expect("native transcode should complete");

    assert_eq!(result.output, output);
    assert!(result.bytes > 0);
    assert!(output.is_file());
}

#[test]
fn native_backend_can_create_image_output_for_thumbnails() {
    let engine = Engine::new(EngineConfig::default()).expect("FFmpeg Libraries should initialize");
    let directory = tempfile::tempdir().expect("temporary output directory");
    let output = directory.path().join("thumbnail.jpg");
    let options = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Jpeg,
        audio_mode: libff::AudioMode::Remove,
        copy_audio: false,
        max_height: Some(320),
        overwrite: true,
        ..Default::default()
    };
    let task = engine
        .transcode(fixture(), &output, options)
        .expect("thumbnail task should be accepted");
    let result = task.wait().expect("thumbnail should complete");
    assert!(result.bytes > 0);
    assert!(output.is_file());
}

#[test]
fn native_backend_can_encode_audio_without_a_cli_process() {
    let engine = Engine::new(EngineConfig::default()).expect("FFmpeg Libraries should initialize");
    let directory = tempfile::tempdir().expect("temporary output directory");
    let input = directory.path().join("tone.wav");
    let output = directory.path().join("tone.mp3");
    let sample_rate = 48_000u32;
    let samples = sample_rate / 10;
    let mut wav = File::create(&input).expect("create wav");
    let data_bytes = samples * 2;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt ").unwrap();
    wav.write_all(&16u32.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&sample_rate.to_le_bytes()).unwrap();
    wav.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();
    wav.write_all(&2u16.to_le_bytes()).unwrap();
    wav.write_all(&16u16.to_le_bytes()).unwrap();
    wav.write_all(b"data").unwrap();
    wav.write_all(&data_bytes.to_le_bytes()).unwrap();
    for index in 0..samples {
        let sample = (f32::sin(index as f32 * TAU * 440. / sample_rate as f32) * 12_000.) as i16;
        wav.write_all(&sample.to_le_bytes()).unwrap();
    }
    let options = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp3,
        audio_mode: libff::AudioMode::Transcode,
        copy_audio: false,
        overwrite: true,
        ..Default::default()
    };
    let result = engine
        .transcode(&input, &output, options)
        .expect("audio task should be accepted")
        .wait()
        .expect("audio task should complete");
    assert!(result.bytes > 0);
    assert!(output.is_file());
}

#[test]
fn native_backend_supports_handbrake_video_filters_transforms_and_audio_processing() {
    let engine = Engine::new(EngineConfig::default()).expect("FFmpeg Libraries should initialize");
    let directory = tempfile::tempdir().expect("temporary output directory");

    // 1. Video crop + 90-degree rotation + hflip + denoise + sharpen + deband + grayscale
    let video_out = directory.path().join("filtered.mp4");
    let options = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        audio_mode: libff::AudioMode::Remove,
        copy_audio: false,
        preset: "veryfast".into(),
        crop: libff::CropMargins {
            top: 4,
            bottom: 4,
            left: 8,
            right: 8,
        },
        rotation: libff::VideoRotation::Rotate90,
        flip_horizontal: true,
        deinterlace: libff::DeinterlaceMode::Fast,
        denoise: libff::DenoiseMode::Light,
        sharpen: libff::SharpenMode::Adaptive,
        deband: true,
        grayscale: true,
        overwrite: true,
        ..Default::default()
    };
    let result = engine
        .transcode(fixture(), &video_out, options)
        .expect("filtered transcode should be accepted")
        .wait()
        .expect("filtered transcode should succeed");
    assert!(result.bytes > 0);
    let report = engine
        .probe(&video_out)
        .expect("probe filtered output")
        .wait()
        .expect("probe report");
    let video_stream = report
        .streams
        .iter()
        .find(|s| s.kind == MediaStreamKind::Video)
        .expect("filtered output should contain video");
    assert!(video_stream.width.unwrap_or(0) > 0);
    assert!(video_stream.height.unwrap_or(0) > 0);

    // 2. Auto hardware acceleration with safe fallback
    let hw_out = directory.path().join("hw_auto.mp4");
    let hw_options = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        hardware_acceleration: libff::HardwareAcceleration::Auto,
        audio_mode: libff::AudioMode::Remove,
        copy_audio: false,
        preset: "fast".into(),
        overwrite: true,
        ..Default::default()
    };
    let hw_result = engine
        .transcode(fixture(), &hw_out, hw_options)
        .expect("hw auto transcode should be accepted")
        .wait()
        .expect("hw auto transcode should succeed");
    assert!(hw_result.bytes > 0);

    // 3. Audio gain + EBU R128 loudness normalization + stereo mixdown + 44.1kHz resample
    let wav_in = directory.path().join("norm_in.wav");
    let m4a_out = directory.path().join("norm_out.m4a");
    let sample_rate = 48_000u32;
    let samples = sample_rate / 2;
    let mut wav = File::create(&wav_in).expect("create wav");
    let data_bytes = samples * 2;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt ").unwrap();
    wav.write_all(&16u32.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&sample_rate.to_le_bytes()).unwrap();
    wav.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();
    wav.write_all(&2u16.to_le_bytes()).unwrap();
    wav.write_all(&16u16.to_le_bytes()).unwrap();
    wav.write_all(b"data").unwrap();
    wav.write_all(&data_bytes.to_le_bytes()).unwrap();
    for index in 0..samples {
        let sample = (f32::sin(index as f32 * TAU * 440. / sample_rate as f32) * 8_000.) as i16;
        wav.write_all(&sample.to_le_bytes()).unwrap();
    }
    let audio_options = libff::TranscodeOptions {
        output_format: libff::OutputFormat::M4a,
        audio_mode: libff::AudioMode::Transcode,
        audio_codec: libff::AudioCodecChoice::Aac,
        audio_bitrate_kbps: 192,
        audio_mixdown: libff::AudioMixdown::Stereo,
        audio_sample_rate: Some(44_100),
        audio_gain_db: 2.0,
        audio_normalize: true,
        copy_audio: false,
        overwrite: true,
        ..Default::default()
    };
    let audio_result = engine
        .transcode(&wav_in, &m4a_out, audio_options)
        .expect("normalized audio task")
        .wait()
        .expect("normalized audio should succeed");
    assert!(audio_result.bytes > 0);
    let audio_report = engine
        .probe(&m4a_out)
        .expect("probe audio output")
        .wait()
        .expect("audio report");
    let audio_stream = audio_report
        .streams
        .iter()
        .find(|s| s.kind == MediaStreamKind::Audio)
        .expect("audio stream");
    assert_eq!(audio_stream.channels, Some(2));
    assert_eq!(audio_stream.sample_rate, Some(44_100));
}

#[test]
fn native_backend_renders_preview_frames_and_detects_crop() {
    let engine = Engine::new(EngineConfig::default()).expect("native engine should initialize");
    let cancel = libff::CancellationToken::default();

    // 1. Raw + filtered preview pair with crop, rotation, grayscale, and EQ.
    let opts = libff::TranscodeOptions {
        crop: libff::CropMargins {
            top: 20,
            bottom: 20,
            left: 16,
            right: 16,
        },
        rotation: libff::VideoRotation::Rotate90,
        grayscale: true,
        brightness: 0.08,
        contrast: 1.15,
        ..Default::default()
    };
    let pair = engine
        .render_preview_pair(fixture(), 0.0, &opts, 320, &cancel)
        .expect("preview pair should render");
    assert!(pair.raw.width > 0 && pair.raw.width <= 320);
    assert!(pair.raw.height > 0 && pair.raw.height <= 320);
    assert_eq!(
        pair.raw.bgra.len(),
        (pair.raw.width * pair.raw.height * 4) as usize
    );
    assert!(pair.filtered.width > 0 && pair.filtered.width <= 320);
    assert!(pair.filtered.height > 0 && pair.filtered.height <= 320);
    assert_eq!(
        pair.filtered.bgra.len(),
        (pair.filtered.width * pair.filtered.height * 4) as usize
    );
    // Rotation by 90 degrees swaps aspect ratio (landscape raw -> portrait filtered).
    assert!(pair.raw.width > pair.raw.height);
    assert!(pair.filtered.height > pair.filtered.width);
    // Grayscale pixels have B == G == R (within small YUV<->RGB rounding tolerance).
    let mid = (pair.filtered.bgra.len() / 8) * 4;
    let sample_px = &pair.filtered.bgra[mid..mid + 4];
    assert!(
        (i16::from(sample_px[0]) - i16::from(sample_px[1])).abs() <= 4
            && (i16::from(sample_px[1]) - i16::from(sample_px[2])).abs() <= 4,
        "expected grayscale BGRA pixel, got {sample_px:?}"
    );

    // 2. Crop detection should run cleanly on valid visual media without error.
    let margins = engine
        .detect_crop(fixture(), 0.0, &cancel)
        .expect("detect_crop should succeed");
    assert!(margins.left + margins.right < pair.raw.source_width);
    assert!(margins.top + margins.bottom < pair.raw.source_height);
}

#[test]
fn native_backend_streams_multiple_preview_frames() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("stream_test.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&video)
        .output();
    let Ok(out) = status else { return };
    if !out.status.success() || !video.is_file() {
        return;
    }
    let engine = Engine::new(EngineConfig::default()).expect("native engine");
    let cancel = libff::CancellationToken::default();
    let opts = libff::TranscodeOptions::default();
    let mut timestamps = Vec::new();
    engine
        .stream_preview(&video, 0.0, Some(2.0), &opts, 320, &cancel, &mut |pair| {
            timestamps.push(pair.raw.timestamp_seconds);
            if timestamps.len() >= 10 {
                cancel.cancel();
                false
            } else {
                true
            }
        })
        .expect("stream_preview should succeed");
    assert!(
        timestamps.len() >= 10,
        "expected >=10 streamed frames, got {:?}",
        timestamps
    );
    assert!(
        timestamps.last().unwrap() > timestamps.first().unwrap(),
        "timestamps should advance sequentially: {:?}",
        timestamps
    );
}

fn write_test_wav(path: &std::path::Path, seconds: f32, freq_hz: f32) {
    let sample_rate = 48_000u32;
    let samples = (sample_rate as f32 * seconds) as u32;
    let mut wav = File::create(path).expect("create wav");
    let data_bytes = samples * 2;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt ").unwrap();
    wav.write_all(&16u32.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&sample_rate.to_le_bytes()).unwrap();
    wav.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();
    wav.write_all(&2u16.to_le_bytes()).unwrap();
    wav.write_all(&16u16.to_le_bytes()).unwrap();
    wav.write_all(b"data").unwrap();
    wav.write_all(&data_bytes.to_le_bytes()).unwrap();
    for index in 0..samples {
        let sample = (f32::sin(index as f32 * TAU * freq_hz / sample_rate as f32) * 10_000.) as i16;
        wav.write_all(&sample.to_le_bytes()).unwrap();
    }
}

#[test]
fn native_backend_supports_libass_watermark_speed_gif_audio_and_compose() {
    let engine = Engine::new(EngineConfig::default()).expect("native engine");
    assert!(
        libff::NativeFfmpegRuntime::has_libass(),
        "rebuilt SDK must include libass subtitles filter"
    );
    let filters = libff::NativeFfmpegRuntime::filter_support();
    for expected in [
        "subtitles",
        "ass",
        "overlay",
        "colorchannelmixer",
        "atempo",
        "afade",
        "silenceremove",
        "amix",
        "palettegen",
        "paletteuse",
    ] {
        assert!(
            filters.iter().any(|f| f == expected),
            "missing required filter `{expected}` in {filters:?}"
        );
    }

    let dir = tempfile::tempdir().unwrap();
    let wav_a = dir.path().join("tone_a.wav");
    let wav_b = dir.path().join("tone_b.wav");
    write_test_wav(&wav_a, 2.0, 440.0);
    write_test_wav(&wav_b, 2.0, 660.0);

    // 1. Cover image + audio -> 2s video with audio (also becomes source video for all tests below)
    let clip_a = dir.path().join("clip_a.mp4");
    let cover_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        max_width: Some(320),
        max_height: Some(180),
        frame_rate: Some(15),
        preset: "ultrafast".into(),
        overwrite: true,
        ..Default::default()
    };
    let cover_res = engine
        .image_audio_to_video(fixture(), &wav_a, &clip_a, cover_opts.clone())
        .expect("image_audio_to_video accepted")
        .wait()
        .expect("image_audio_to_video completed");
    assert!(cover_res.bytes > 0);
    let clip_probe = engine.probe(&clip_a).unwrap().wait().unwrap();
    assert!(
        clip_probe.duration_seconds.unwrap_or(0.0) >= 1.7,
        "cover video duration too short: {:?}",
        clip_probe.duration_seconds
    );

    // 2. Hard subtitle burn-in via libass (including spaces + CJK in filename & content!)
    let srt_path = dir.path().join("测试 subtitle [zh].srt");
    std::fs::write(
        &srt_path,
        "1\n00:00:00,000 --> 00:00:02,000\nHello FFCraft 硬字幕测试\n",
    )
    .unwrap();
    let sub_out = dir.path().join("burned.mp4");
    let sub_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        preset: "ultrafast".into(),
        audio_mode: libff::AudioMode::Transcode,
        subtitle_burn_in: Some(libff::SubtitleBurnIn {
            path: srt_path.clone(),
            font_size: Some(22),
            margin_v: Some(16),
            force_style: None,
        }),
        watermark: Some(libff::WatermarkOverlay {
            image_path: fixture(),
            position: libff::WatermarkPosition::TopRight,
            margin_px: 12,
            opacity: 0.75,
            scale_percent: 20,
        }),
        overwrite: true,
        ..Default::default()
    };
    let sub_res = engine
        .transcode(&clip_a, &sub_out, sub_opts.clone())
        .expect("sub+watermark transcode accepted")
        .wait()
        .expect("sub+watermark transcode completed");
    assert!(sub_res.bytes > 0);

    // Verify live preview also renders subtitles + watermark without error and differs from raw
    let cancel = libff::CancellationToken::default();
    let pair = engine
        .render_preview_pair(&clip_a, 0.5, &sub_opts, 320, &cancel)
        .expect("preview with subtitles + watermark should succeed");
    assert_ne!(
        pair.raw.bgra, pair.filtered.bgra,
        "burned subtitle + watermark preview should differ from raw frame"
    );

    // 3. Speed 2.0x (video setpts + audio atempo) + audio fade + silence trim
    let fast_out = dir.path().join("fast_2x.mp4");
    let fast_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        preset: "ultrafast".into(),
        audio_mode: libff::AudioMode::Transcode,
        speed: 2.0,
        audio_fade_in_seconds: 0.2,
        audio_fade_out_seconds: 0.2,
        overwrite: true,
        ..Default::default()
    };
    engine
        .transcode(&clip_a, &fast_out, fast_opts)
        .unwrap()
        .wait()
        .expect("2x speed transcode completed");
    let fast_probe = engine.probe(&fast_out).unwrap().wait().unwrap();
    let fast_dur = fast_probe.duration_seconds.unwrap_or(99.0);
    assert!(
        fast_dur > 0.6 && fast_dur < 1.4,
        "2x speed output should be ~1.0s, got {fast_dur:.2}s"
    );

    // 4. High-quality Diff palette GIF
    let gif_out = dir.path().join("hq.gif");
    let gif_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Gif,
        audio_mode: libff::AudioMode::Remove,
        frame_rate: Some(10),
        max_width: Some(240),
        gif_palette: libff::GifPaletteMode::Diff,
        gif_max_colors: 128,
        overwrite: true,
        ..Default::default()
    };
    let gif_res = engine
        .transcode(&clip_a, &gif_out, gif_opts)
        .unwrap()
        .wait()
        .expect("Diff palette GIF completed");
    assert!(gif_res.bytes > 0);

    // 5. External audio Mix (BGM)
    let mix_out = dir.path().join("mixed.mp4");
    let mix_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        preset: "ultrafast".into(),
        audio_mode: libff::AudioMode::Transcode,
        external_audio: Some(libff::ExternalAudioTrack {
            path: wav_b.clone(),
            mode: libff::ExternalAudioMode::Mix,
            volume_db: -6.0,
            loop_audio: true,
        }),
        overwrite: true,
        ..Default::default()
    };
    let mix_res = engine
        .transcode(&clip_a, &mix_out, mix_opts)
        .unwrap()
        .wait()
        .expect("BGM mix transcode completed");
    assert!(mix_res.bytes > 0);

    // 6. Multi-file Concat (2 clips -> ~4s)
    let concat_out = dir.path().join("concat.mp4");
    let concat_opts = libff::ConcatOptions {
        transcode: libff::TranscodeOptions {
            output_format: libff::OutputFormat::Mp4,
            preset: "ultrafast".into(),
            overwrite: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let concat_res = engine
        .concat(
            vec![clip_a.clone(), sub_out.clone()],
            &concat_out,
            concat_opts,
        )
        .unwrap()
        .wait()
        .expect("concat completed");
    assert!(concat_res.bytes > 0);
    let concat_probe = engine.probe(&concat_out).unwrap().wait().unwrap();
    let concat_dur = concat_probe.duration_seconds.unwrap_or(0.0);
    assert!(
        concat_dur >= 3.4,
        "concat of two ~2s clips should be >=3.4s, got {concat_dur:.2}s"
    );

    // 7. Batch Frame Extraction (3 PNG frames)
    let frames_dir = dir.path().join("frames");
    let frames_res = engine
        .extract_frames(
            &concat_out,
            &frames_dir,
            libff::ExtractFramesOptions {
                format: libff::OutputFormat::Png,
                count: Some(3),
                prefix: "shot".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .wait()
        .expect("extract_frames completed");
    assert_eq!(frames_res.frames.len(), 3);
    for f in &frames_res.frames {
        assert!(f.path.is_file() && f.bytes > 0);
    }
}

fn write_silence_pattern_wav(path: &std::path::Path) {
    // 0.8s tone + 1.0s silence + 0.8s tone = 2.6s
    let sample_rate = 48_000u32;
    let seg_a = (sample_rate as f32 * 0.8) as u32;
    let seg_sil = sample_rate;
    let seg_b = (sample_rate as f32 * 0.8) as u32;
    let total = seg_a + seg_sil + seg_b;
    let mut wav = File::create(path).expect("create wav");
    let data_bytes = total * 2;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(36 + data_bytes).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt ").unwrap();
    wav.write_all(&16u32.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap();
    wav.write_all(&sample_rate.to_le_bytes()).unwrap();
    wav.write_all(&(sample_rate * 2).to_le_bytes()).unwrap();
    wav.write_all(&2u16.to_le_bytes()).unwrap();
    wav.write_all(&16u16.to_le_bytes()).unwrap();
    wav.write_all(b"data").unwrap();
    wav.write_all(&data_bytes.to_le_bytes()).unwrap();
    for i in 0..total {
        let sample = if i >= seg_a && i < seg_a + seg_sil {
            0i16
        } else {
            (f32::sin(i as f32 * TAU * 440.0 / sample_rate as f32) * 14_000.) as i16
        };
        wav.write_all(&sample.to_le_bytes()).unwrap();
    }
}

#[test]
fn native_backend_supports_spoken_media_workflows() {
    let engine = Engine::new(EngineConfig::default()).expect("native engine");
    let dir = tempfile::tempdir().unwrap();

    // Base 3s landscape video (320x180) with silence-gap audio
    let pattern_wav = dir.path().join("pattern.wav");
    write_silence_pattern_wav(&pattern_wav);
    let base_video = dir.path().join("base.mp4");
    engine
        .image_audio_to_video(
            fixture(),
            &pattern_wav,
            &base_video,
            libff::TranscodeOptions {
                output_format: libff::OutputFormat::Mp4,
                max_width: Some(320),
                max_height: Some(180),
                frame_rate: Some(15),
                preset: "ultrafast".into(),
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap()
        .wait()
        .expect("base video created");

    // 1. Silence detection accurately spots middle 1s silent pause and returns 2 speech segments
    let cancel = libff::CancellationToken::default();
    let sil = engine
        .detect_silence(&base_video, -35.0, 0.5, &cancel)
        .expect("detect_silence succeeded");
    assert_eq!(
        sil.silences.len(),
        1,
        "expected 1 silent gap, got {:?}",
        sil.silences
    );
    assert_eq!(
        sil.speech_segments.len(),
        2,
        "expected 2 speech segments, got {:?}",
        sil.speech_segments
    );

    // 2. Landscape -> 9:16 vertical with PadBlur + CJK text watermark + mosaic BlurRegion + video fades + audio compressor + vocal removal + sync offset
    let vertical_out = dir.path().join("vertical_social.mp4");
    let vertical_opts = libff::TranscodeOptions {
        output_format: libff::OutputFormat::Mp4,
        preset: "ultrafast".into(),
        aspect_ratio: libff::AspectRatio::Ratio9x16,
        aspect_fit_mode: libff::AspectFitMode::PadBlur,
        text_watermark: Some(libff::TextWatermark {
            text: "@FFCraft 测试水印".into(),
            position: libff::WatermarkPosition::BottomRight,
            font_size: 20,
            ..Default::default()
        }),
        blur_region: Some(libff::BlurRegion {
            x: 10,
            y: 10,
            width: 64,
            height: 36,
            strength: 5,
            mosaic: true,
        }),
        video_fade_in_seconds: 0.3,
        video_fade_out_seconds: 0.3,
        audio_mode: libff::AudioMode::Transcode,
        audio_compress: true,
        audio_remove_vocals: true,
        audio_delay_ms: 120,
        overwrite: true,
        ..Default::default()
    };
    let vres = engine
        .transcode(&base_video, &vertical_out, vertical_opts.clone())
        .unwrap()
        .wait()
        .expect("vertical blur + text watermark + mosaic + audio fx transcode succeeded");
    assert!(vres.bytes > 0);
    let vprobe = engine.probe(&vertical_out).unwrap().wait().unwrap();
    let vstream = vprobe
        .streams
        .iter()
        .find(|s| s.kind == libff::MediaStreamKind::Video)
        .unwrap();
    assert!(
        vstream.height.unwrap() > vstream.width.unwrap(),
        "9:16 output must be portrait, got {:?}x{:?}",
        vstream.width,
        vstream.height
    );
    // Live preview pair must also render cleanly with PadBlur + text watermark + mosaic!
    let preview = engine
        .render_preview_pair(&base_video, 0.5, &vertical_opts, 320, &cancel)
        .expect("preview pair with aspect blur + text watermark + mosaic");
    assert!(preview.filtered.height > preview.filtered.width);

    // 3. Soft-embed external SRT into MKV, then extract_subtitle back to .srt and .vtt
    let srt_src = dir.path().join("soft.srt");
    std::fs::write(
        &srt_src,
        "1\n00:00:00,100 --> 00:00:01,500\n软封装字幕提取验证\n",
    )
    .unwrap();
    let mkv_sub = dir.path().join("with_soft_sub.mkv");
    engine
        .transcode(
            &base_video,
            &mkv_sub,
            libff::TranscodeOptions {
                output_format: libff::OutputFormat::Mkv,
                stream_copy: true,
                audio_mode: libff::AudioMode::Copy,
                subtitle_embed_path: Some(srt_src),
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap()
        .wait()
        .expect("soft-embed subtitle into MKV succeeded");
    let extracted_vtt = dir.path().join("extracted.vtt");
    engine
        .extract_subtitle(
            &mkv_sub,
            &extracted_vtt,
            libff::ExtractSubtitleOptions {
                stream_index: 0,
                format: libff::ExtractSubtitleFormat::Webvtt,
                overwrite: true,
            },
        )
        .unwrap()
        .wait()
        .expect("extract_subtitle succeeded");
    let vtt_text = std::fs::read_to_string(&extracted_vtt).unwrap();
    assert!(vtt_text.starts_with("WEBVTT"));
    assert!(
        vtt_text.contains("软封装字幕提取验证"),
        "unexpected extracted vtt: {vtt_text}"
    );

    // 4. trim_segments (stitch speech segments skipping the middle silence)
    let cut_out = dir.path().join("jumpcut.mp4");
    engine
        .trim_segments(
            &base_video,
            &cut_out,
            libff::TrimSegmentsOptions {
                transcode: libff::TranscodeOptions {
                    output_format: libff::OutputFormat::Mp4,
                    preset: "ultrafast".into(),
                    overwrite: true,
                    ..Default::default()
                },
                segments: sil.speech_segments.clone(),
                audio_only: false,
            },
        )
        .unwrap()
        .wait()
        .expect("trim_segments succeeded");
    let cut_probe = engine.probe(&cut_out).unwrap().wait().unwrap();
    let cut_dur = cut_probe.duration_seconds.unwrap_or(0.0);
    assert!(
        (1.2..=2.1).contains(&cut_dur),
        "jumpcut duration expected ~1.6s, got {cut_dur:.2}s"
    );

    // 5. reverse_media
    let rev_out = dir.path().join("reversed.mp4");
    engine
        .reverse_media(
            &cut_out,
            &rev_out,
            libff::ReverseOptions {
                transcode: libff::TranscodeOptions {
                    output_format: libff::OutputFormat::Mp4,
                    preset: "ultrafast".into(),
                    overwrite: true,
                    ..Default::default()
                },
                max_duration_seconds: 30.0,
                audio_only: false,
            },
        )
        .unwrap()
        .wait()
        .expect("reverse_media succeeded");
    assert!(
        engine
            .probe(&rev_out)
            .unwrap()
            .wait()
            .unwrap()
            .duration_seconds
            .unwrap_or(0.0)
            >= 1.0
    );

    // 6. stack_videos (side-by-side comparison)
    let stack_out = dir.path().join("side_by_side.mp4");
    engine
        .stack_videos(
            &cut_out,
            &rev_out,
            &stack_out,
            libff::StackVideosOptions {
                transcode: libff::TranscodeOptions {
                    output_format: libff::OutputFormat::Mp4,
                    preset: "ultrafast".into(),
                    overwrite: true,
                    ..Default::default()
                },
                direction: libff::StackDirection::Horizontal,
                target_size: Some(180),
                fps: Some(15),
                audio_source: libff::StackAudioSource::Mix,
            },
        )
        .unwrap()
        .wait()
        .expect("stack_videos succeeded");
    let stack_probe = engine.probe(&stack_out).unwrap().wait().unwrap();
    let stack_v = stack_probe
        .streams
        .iter()
        .find(|s| s.kind == libff::MediaStreamKind::Video)
        .unwrap();
    assert!(
        stack_v.width.unwrap() >= 500,
        "horizontal stack width should be ~640, got {:?}",
        stack_v.width
    );

    // 7. images_to_video slideshow (2 images + crossfade + audio)
    let slide_out = dir.path().join("slideshow.mp4");
    engine
        .images_to_video(
            vec![fixture(), fixture()],
            &slide_out,
            libff::ImagesToVideoOptions {
                transcode: libff::TranscodeOptions {
                    output_format: libff::OutputFormat::Mp4,
                    preset: "ultrafast".into(),
                    overwrite: true,
                    ..Default::default()
                },
                seconds_per_image: 1.0,
                fade_seconds: 0.25,
                width: Some(320),
                height: Some(180),
                fps: 15,
                fit_mode: libff::AspectFitMode::PadBlur,
                audio_path: Some(pattern_wav),
                audio_volume_db: -3.0,
                loop_audio: true,
            },
        )
        .unwrap()
        .wait()
        .expect("images_to_video succeeded");
    assert!(
        engine
            .probe(&slide_out)
            .unwrap()
            .wait()
            .unwrap()
            .duration_seconds
            .unwrap_or(0.0)
            >= 1.6
    );

    // 8. contact_sheet (2x2 thumbnail preview grid)
    let sheet_out = dir.path().join("sheet.jpg");
    engine
        .contact_sheet(
            &base_video,
            &sheet_out,
            libff::ContactSheetOptions {
                columns: 2,
                rows: 2,
                tile_width: 160,
                padding: 8,
                format: libff::OutputFormat::Jpeg,
                quality: 85,
                overwrite: true,
            },
        )
        .unwrap()
        .wait()
        .expect("contact_sheet succeeded");
    let sheet_probe = engine.probe(&sheet_out).unwrap().wait().unwrap();
    let sheet_v = sheet_probe
        .streams
        .iter()
        .find(|s| s.kind == libff::MediaStreamKind::Video)
        .unwrap();
    assert_eq!(sheet_v.width, Some(2 * 160 + 3 * 8));
}
