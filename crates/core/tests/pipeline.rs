use ffcraft_core::*;
use std::{ffi::OsString, fs, path::Path, thread, time::Duration};
fn args(items: &[&str]) -> Vec<OsString> {
    items.iter().map(Into::into).collect()
}
fn fixture() -> std::path::PathBuf {
    env!("CARGO_BIN_EXE_ffcraft-process-fixture").into()
}
#[test]
fn argv_roundtrip_and_bounded_dual_pipes() {
    let values = [
        "",
        "space path",
        "中文路径",
        "quote\"word",
        "C:\\trailing\\",
        "$(never executed)",
        "; & % literal",
    ];
    let mut argv = args(&["argv"]);
    argv.extend(args(&values));
    let out = process::run(
        &fixture(),
        &argv,
        &Cancellation::default(),
        Duration::from_secs(10),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<String>>(out.stdout.trim()).unwrap(),
        values
    );
    let out = process::run(
        &fixture(),
        &args(&["flood"]),
        &Cancellation::default(),
        Duration::from_secs(10),
        |_| {},
    )
    .unwrap();
    assert!(out.success);
    assert_eq!(out.stdout.len(), 512 * 1024);
    assert_eq!(out.stderr.len(), 512 * 1024);
}
#[test]
fn cancellation_and_timeout_stop_descendants() {
    for timeout in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("heartbeat.txt");
        let cancel = Cancellation::default();
        let worker_cancel = cancel.clone();
        let marker_arg = marker.clone();
        let worker = thread::spawn(move || {
            process::run(
                &fixture(),
                &["tree".into(), marker_arg.into_os_string()],
                &worker_cancel,
                Duration::from_millis(if timeout { 600 } else { 10000 }),
                |_| {},
            )
        });
        for _ in 0..100 {
            if marker.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(marker.exists(), "child must start before cancellation");
        if !timeout {
            cancel.cancel();
        }
        let result = worker.join().unwrap();
        assert!(result.is_err());
        let size = fs::metadata(&marker).unwrap().len();
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            size,
            fs::metadata(&marker).unwrap().len(),
            "descendant survived"
        );
    }
}
#[test]
fn validation_budget_naming_and_snapshot() {
    let preview = command_preview(
        Path::new("ffmpeg"),
        &args(&["-y", "space path", "quote'", "$(literal)", "C:\\end\\"]),
    );
    assert_eq!(
        preview,
        if cfg!(windows) {
            "& 'ffmpeg' '-n' 'space path' 'quote''' '$(literal)' 'C:\\end\\'"
        } else {
            "'ffmpeg' '-n' 'space path' 'quote'\\''' '$(literal)' 'C:\\end\\'"
        }
    );
    assert_eq!(command::target_bitrate(1., 10., 128).unwrap(), 685);
    assert_eq!(command::target_bitrate(10., 600., 96).unwrap(), 39);
    assert_eq!(command::target_bitrate(10., 600., 0).unwrap(), 135);
    assert!(command::target_bitrate(1., 600., 96).is_err());
    assert!(command::target_bitrate(0.01, 10., 128).is_err());
    let mut s = Settings::new(Mode::Image);
    s.format = Format::Png;
    s.png_level = 9;
    let argv = arguments(
        Path::new("x.png"),
        Path::new("y.png"),
        &s,
        &MediaInfo {
            has_video: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(argv.windows(2).any(|a| a == ["-compression_level", "9"]));
    assert!(!argv.contains(&"-quality".into()));
    assert!(
        !output_name(Path::new("a.png"), "../../{name}", &s)
            .unwrap()
            .contains('/')
    );
    assert!(output_name(Path::new("a.png"), "{other}", &s).is_err());
    s.goal = Goal::TargetMiB(1.);
    assert!(s.validate().is_err());
}
fn generate(tools: &Tools, dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let video = dir.join("中文 sample video.mp4");
    let image = dir.join("中文 sample image.png");
    let mut argv = args(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=128x96:rate=10",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440",
        "-t",
        "1",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-c:a",
        "aac",
    ]);
    argv.push(video.clone().into_os_string());
    assert!(
        process::run(
            &tools.ffmpeg,
            &argv,
            &Cancellation::default(),
            Duration::from_secs(30),
            |_| {}
        )
        .unwrap()
        .success
    );
    let mut argv = args(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=red:size=64x48",
        "-frames:v",
        "1",
        "-threads",
        "1",
    ]);
    argv.push(image.clone().into_os_string());
    assert!(
        process::run(
            &tools.ffmpeg,
            &argv,
            &Cancellation::default(),
            Duration::from_secs(30),
            |_| {}
        )
        .unwrap()
        .success
    );
    (video, image)
}
fn run_media_batch(batch: BatchPlan, tools: &Tools, token: &Cancellation, emit: impl FnMut(Event)) {
    #[cfg(feature = "native-ffmpeg")]
    {
        let _ = tools;
        execute_native(
            batch,
            &libff::Engine::new(Default::default()).unwrap(),
            token,
            emit,
        );
    }
    #[cfg(not(feature = "native-ffmpeg"))]
    execute(batch, tools, token, emit);
}
#[test]
fn real_media_formats_import_conflicts_and_failure_continuation() {
    // Dependencies are mandatory: missing ffmpeg/ffprobe is a failure, never a skip.
    let tools = Tools::discover().expect("FFmpeg and ffprobe are required for media regressions");
    let dir = tempfile::tempdir().unwrap();
    let (video, image) = generate(&tools, dir.path());
    let token = Cancellation::default();
    let mut imported = Vec::new();
    discover(
        vec![dir.path().to_owned()],
        Mode::Image,
        &tools,
        &token,
        |e| {
            if let ImportEvent::File { path, .. } = e {
                imported.push(path);
            }
        },
    )
    .unwrap();
    assert_eq!(
        imported,
        vec![ffcraft_core::canonicalize_clean(&image).unwrap()]
    );
    let mut requests = Vec::new();
    for (id, format) in [
        Format::Mp4,
        Format::Mkv,
        Format::M4a,
        Format::Mp3,
        Format::Jpeg,
        Format::Png,
        Format::Webp,
        Format::Webm,
        Format::Mov,
        Format::Avi,
        Format::Gif,
        Format::Wav,
        Format::Flac,
        Format::Ogg,
        Format::Aac,
    ]
    .into_iter()
    .enumerate()
    {
        let mut settings = Settings::new(format.mode());
        settings.format = format;
        if format.audio_only() {
            settings.goal = Goal::AudioBitrate;
        }
        if format == Format::Mkv {
            settings.goal = Goal::Bitrate(800);
            settings.two_pass = true;
        }
        if format == Format::Webm {
            settings.goal = Goal::SourcePercent(90);
            settings.two_pass = true;
        }
        if format == Format::Mp4 {
            settings.fps = 5;
        }
        if !format.audio_only() {
            settings.max_height = 48;
        }
        requests.push(Request {
            id: id as u64,
            input: if format.mode() == Mode::Image {
                image.clone()
            } else {
                video.clone()
            },
            settings,
        });
    }
    let mut attainable_target = Settings::new(Mode::Media);
    attainable_target.goal = Goal::TargetMiB(1.);
    requests.push(Request {
        id: 102,
        input: video.clone(),
        settings: attainable_target,
    });
    let mut small_target = Settings::new(Mode::Media);
    small_target.goal = Goal::TargetMiB(0.018);
    requests.push(Request {
        id: 101,
        input: video.clone(),
        settings: small_target,
    });
    let mut bad = Settings::new(Mode::Media);
    bad.goal = Goal::TargetMiB(0.01);
    requests.insert(
        0,
        Request {
            id: 100,
            input: video.clone(),
            settings: bad,
        },
    );
    let options = OutputOptions {
        directory: Some(dir.path().join("outputs 中文")),
        ..Default::default()
    };
    let batch = plan(
        requests.clone(),
        &[video.clone(), image.clone()],
        &options,
        &token,
    );
    requests[1].settings.goal = Goal::Quality(50);
    assert_eq!(
        batch.entries[1].1.as_ref().unwrap().request.settings.goal,
        Goal::Quality(23)
    );
    let mut results = Vec::new();
    run_media_batch(batch, &tools, &token, |e| {
        if let Event::Finished(id, outcome) = e {
            results.push((id, outcome))
        }
    });
    assert!(matches!(results[0].1, Outcome::Failed(_)));
    for (id, result) in &results[1..] {
        match result {
            Outcome::Completed {
                output, warning, ..
            } => {
                let info = probe(&tools, output, &token).unwrap();
                assert!(info.bytes > 0);
                if *id < 15 && info.has_video {
                    assert!(info.height <= 48);
                }
                if *id == 102 {
                    assert!(warning.is_none() && info.bytes <= 1024 * 1024);
                }
                if *id == 0 {
                    let mut argv = args(&[
                        "-v",
                        "error",
                        "-select_streams",
                        "v:0",
                        "-show_entries",
                        "stream=r_frame_rate",
                        "-of",
                        "json",
                    ]);
                    argv.push(output.clone().into_os_string());
                    let result = process::run(
                        &tools.ffprobe,
                        &argv,
                        &token,
                        Duration::from_secs(10),
                        |_| {},
                    )
                    .unwrap();
                    assert!(result.success);
                    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
                    assert_eq!(json["streams"][0]["r_frame_rate"], "5/1");
                }
                match output.extension().unwrap().to_str().unwrap() {
                    "mp4" | "mkv" | "avi" | "mov" => assert_eq!(info.video_codec, "h264"),
                    "webm" => {
                        assert_eq!(info.video_codec, "vp9");
                        assert_eq!(info.audio_codec, "opus");
                    }
                    "gif" => {
                        assert_eq!(info.video_codec, "gif");
                        assert!(!info.has_audio);
                    }
                    "wav" => assert_eq!(info.audio_codec, "pcm_s16le"),
                    "flac" => assert_eq!(info.audio_codec, "flac"),
                    "ogg" => assert_eq!(info.audio_codec, "vorbis"),
                    "jpg" => assert_eq!(info.video_codec, "mjpeg"),
                    "png" => assert_eq!(info.video_codec, "png"),
                    "webp" => assert_eq!(info.video_codec, "webp"),
                    "m4a" | "aac" => assert_eq!(info.audio_codec, "aac"),
                    "mp3" => assert_eq!(info.audio_codec, "mp3"),
                    _ => unreachable!(),
                }
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(results.len(), 18);
    assert!(
        matches!(
            &results.last().unwrap().1,
            Outcome::Completed {
                warning: Some(_),
                ..
            }
        ),
        "tiny target must report mux/audio/ABR overshoot, not unqualified success: {:?}",
        results.last()
    );
    let request = Request {
        id: 200,
        input: video.clone(),
        settings: Settings::new(Mode::Media),
    };
    let batch = plan(
        vec![request.clone(), request.clone()],
        std::slice::from_ref(&video),
        &OutputOptions::default(),
        &token,
    );
    assert!(batch.entries[1].1.is_err());
    let batch = plan(
        vec![request.clone()],
        std::slice::from_ref(&video),
        &OutputOptions::default(),
        &token,
    );
    let destination = batch.entries[0].1.as_ref().unwrap().output.clone();
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::write(&destination, b"competitor old output").unwrap();
    let mut last = None;
    run_media_batch(batch, &tools, &token, |e| {
        if let Event::Finished(_, o) = e {
            last = Some(o)
        }
    });
    assert!(matches!(last, Some(Outcome::Failed(_))));
    assert_eq!(fs::read(&destination).unwrap(), b"competitor old output");
    assert!(
        !fs::read_dir(destination.parent().unwrap())
            .unwrap()
            .any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".ffcraft-"))
    );
    let alias = dir.path().join("alias.mp4");
    fs::hard_link(&video, &alias).unwrap();
    let options = OutputOptions {
        directory: Some(dir.path().to_owned()),
        pattern: "{name}".into(),
    };
    let batch = plan(
        vec![Request {
            input: alias.clone(),
            ..request
        }],
        &[video.clone(), alias],
        &options,
        &token,
    );
    assert!(batch.entries[0].1.as_ref().unwrap_err().contains("aliases"));
    assert!(probe(&tools, &video, &token).is_ok());
}

#[test]
fn trimmed_software_codecs_metadata_and_remux() {
    let tools = Tools::discover().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (source, _) = generate(&tools, dir.path());
    let input = dir.path().join("tagged.mp4");
    let token = Cancellation::default();
    let mut tag = args(&["-v", "error", "-i"]);
    tag.push(source.into_os_string());
    tag.extend(args(&["-c", "copy", "-metadata", "title=original-title"]));
    tag.push(input.clone().into_os_string());
    assert!(
        process::run(&tools.ffmpeg, &tag, &token, Duration::from_secs(20), |_| {})
            .unwrap()
            .success
    );
    let mut requests = Vec::new();
    for (id, codec) in [VideoCodec::H264, VideoCodec::H265, VideoCodec::Av1]
        .into_iter()
        .enumerate()
    {
        let mut s = Settings::new(Mode::Media);
        s.format = Format::Mkv;
        s.codec = codec;
        s.audio = Audio::Copy;
        s.stream_copy = id == 0;
        s.clear_metadata = true;
        if id != 0 {
            s.trim_start = 0.2;
            s.trim_end = Some(0.7);
            s.goal = Goal::Quality(23 + id as u8);
        }
        requests.push(Request {
            id: id as u64,
            input: input.clone(),
            settings: s,
        });
    }
    let batch = plan(requests, &[input], &OutputOptions::default(), &token);
    let mut completed = 0;
    run_media_batch(batch, &tools, &token, |event| {
        if let Event::Finished(id, outcome) = event {
            let Outcome::Completed { output, .. } = outcome else {
                panic!("{outcome:?}");
            };
            let info = probe(&tools, &output, &token).unwrap();
            assert_eq!(info.audio_codec, "aac");
            assert_eq!(info.video_codec, ["h264", "hevc", "av1"][id as usize]);
            if id != 0 {
                assert!((0.45..0.75).contains(&info.duration), "{info:?}");
            }
            let mut tags = args(&[
                "-v",
                "error",
                "-show_entries",
                "format_tags=title",
                "-of",
                "json",
            ]);
            tags.push(output.into_os_string());
            let result = process::run(
                &tools.ffprobe,
                &tags,
                &token,
                Duration::from_secs(20),
                |_| {},
            )
            .unwrap();
            assert!(result.success && !result.stdout.contains("original-title"));
            completed += 1;
        }
    });
    assert_eq!(completed, 3);
}

#[test]
fn image_budget_preserves_dimensions_until_resizing_is_allowed() {
    let tools = Tools::discover().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("large.png");
    let token = Cancellation::default();
    let mut create = args(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=512x384",
        "-frames:v",
        "1",
        "-threads",
        "1",
    ]);
    create.push(source.clone().into_os_string());
    assert!(
        process::run(
            &tools.ffmpeg,
            &create,
            &token,
            Duration::from_secs(20),
            |_| {}
        )
        .unwrap()
        .success
    );
    for (format, resize, kib) in [
        (Format::Png, false, 0.01),
        (Format::Png, true, 0.02),
        (Format::Webp, false, 100.),
    ] {
        let mut settings = Settings::new(Mode::Image);
        settings.format = format;
        settings.image_target_kib = kib;
        settings.allow_image_resize = resize;
        let request = Request {
            id: 1,
            input: source.clone(),
            settings,
        };
        let batch = plan(
            vec![request],
            std::slice::from_ref(&source),
            &OutputOptions::default(),
            &token,
        );
        let mut finished = false;
        run_media_batch(batch, &tools, &token, |event| {
            if let Event::Finished(_, outcome) = event {
                let Outcome::Completed {
                    output, warning, ..
                } = outcome
                else {
                    panic!("{outcome:?}");
                };
                let info = probe(&tools, &output, &token).unwrap();
                assert_eq!(warning.is_some(), format == Format::Png);
                if resize {
                    assert!((128..384).contains(&info.height));
                } else {
                    assert_eq!((info.width, info.height), (512, 384));
                }
                finished = true;
            }
        });
        assert!(finished);
        assert_no_temporary(&dir.path().join("FFCraft-output"));
    }
}

#[test]
fn cancelling_active_encode_removes_private_temporary_file() {
    let tools = Tools::discover().expect("FFmpeg/ffprobe required");
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("cancel source 中文.mp4");
    let mut argv = args(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=640x360:rate=30",
        "-t",
        "8",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
    ]);
    argv.push(input.clone().into_os_string());
    assert!(
        process::run(
            &tools.ffmpeg,
            &argv,
            &Cancellation::default(),
            Duration::from_secs(30),
            |_| {}
        )
        .unwrap()
        .success
    );
    let output = directory.path().join("cancel output");
    let cancel = Cancellation::default();
    let batch = plan(
        vec![Request {
            id: 1,
            input: input.clone(),
            settings: Settings::new(Mode::Media),
        }],
        &[input],
        &OutputOptions {
            directory: Some(output.clone()),
            ..Default::default()
        },
        &cancel,
    );
    let worker_cancel = cancel.clone();
    let worker = thread::spawn(move || {
        let mut outcomes = Vec::new();
        run_media_batch(batch, &tools, &worker_cancel, |e| {
            if let Event::Finished(_, o) = e {
                outcomes.push(o)
            }
        });
        outcomes
    });
    let mut observed = false;
    for _ in 0..500 {
        if output.is_dir()
            && fs::read_dir(&output).unwrap().any(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".ffcraft-")
            })
        {
            observed = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    // Ensure a transaction exists, then allow ffmpeg time to start before cancelling.
    assert!(observed);
    thread::sleep(Duration::from_millis(100));
    cancel.cancel();
    let outcomes = worker.join().unwrap();
    assert!(matches!(&outcomes[..], [Outcome::Cancelled]));
    assert_eq!(
        fs::read_dir(output).unwrap().count(),
        0,
        "temporary or final output survived cancellation"
    );
}

#[test]
fn import_skips_reparse_cycles_and_honours_cancellation() {
    let tools = Tools::discover().expect("FFmpeg/ffprobe required");
    let directory = tempfile::tempdir().unwrap();
    let (_, _image) = generate(&tools, directory.path());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(directory.path(), directory.path().join("loop")).unwrap();
        std::os::unix::fs::symlink(&_image, directory.path().join("alias.png")).unwrap();
    }
    #[cfg(windows)]
    {
        let result = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(directory.path().join("loop"))
            .arg(directory.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "junction fixture: {result:?}");
    }
    let cancel = Cancellation::default();
    let mut files = 0;
    let mut skipped = 0;
    discover(
        vec![directory.path().to_owned()],
        Mode::Image,
        &tools,
        &cancel,
        |e| match e {
            ImportEvent::File { .. } => files += 1,
            ImportEvent::Skipped(_) => skipped += 1,
        },
    )
    .unwrap();
    assert_eq!(files, 1);
    assert!(skipped >= 2);
    #[cfg(windows)]
    fs::remove_dir(directory.path().join("loop")).unwrap();
    cancel.cancel();
    let mut delivered = 0;
    assert!(
        discover(
            vec![directory.path().to_owned()],
            Mode::Image,
            &tools,
            &cancel,
            |_| delivered += 1
        )
        .is_err()
    );
    assert_eq!(delivered, 0);
}

fn sha256(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}
fn assert_no_temporary(dir: &Path) {
    if !dir.exists() {
        return;
    }
    assert!(!fs::read_dir(dir).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ffcraft-")
    }));
}
#[test]
fn all_inputs_aliases_collisions_and_naming_stay_protected() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("source.mp4");
    let other = root.join("source-copy.mp4");
    let hard = root.join("source-hard.mp4");
    fs::write(&source, b"source bytes").unwrap();
    fs::write(&other, b"another queued source").unwrap();
    fs::hard_link(&source, &hard).unwrap();
    let inputs = vec![source.clone(), other.clone(), hard.clone()];
    let hashes: Vec<_> = inputs.iter().map(|p| sha256(p)).collect();
    let request = Request {
        id: 1,
        input: source.clone(),
        settings: Settings::new(Mode::Media),
    };
    let token = Cancellation::default();
    for pattern in ["{name}", "{name}-copy", "{name}-hard"] {
        let batch = plan(
            vec![request.clone()],
            &inputs,
            &OutputOptions {
                directory: Some(root.to_owned()),
                pattern: pattern.into(),
            },
            &token,
        );
        assert!(batch.entries[0].1.as_ref().unwrap_err().contains("aliases"));
    }
    fs::create_dir(root.join("sub")).unwrap();
    let alias = root.join("sub/../source.mp4");
    let batch = plan(
        vec![Request {
            input: alias,
            ..request.clone()
        }],
        &inputs,
        &OutputOptions {
            directory: Some(root.to_owned()),
            pattern: "{name}".into(),
        },
        &token,
    );
    assert!(batch.entries[0].1.is_err());
    #[cfg(windows)]
    {
        let batch = plan(
            vec![Request {
                input: root.join("SOURCE.mp4"),
                ..request.clone()
            }],
            &inputs,
            &OutputOptions {
                directory: Some(root.to_owned()),
                pattern: "{name}".into(),
            },
            &token,
        );
        assert!(batch.entries[0].1.as_ref().unwrap_err().contains("aliases"));
        let junction = root.join("junction");
        // Fixture setup only; media execution never uses cmd or a command string.
        let output = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&junction)
            .arg(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "junction setup failed: {:?}",
            output
        );
        let batch = plan(
            vec![request.clone()],
            &inputs,
            &OutputOptions {
                directory: Some(junction.clone()),
                pattern: "{name}".into(),
            },
            &token,
        );
        assert!(batch.entries[0].1.as_ref().unwrap_err().contains("aliases"));
        let protected_missing = junction.join("SOURCE-MISSING.mp4");
        let batch = plan(
            vec![request.clone()],
            &[source.clone(), protected_missing],
            &OutputOptions {
                directory: Some(root.to_owned()),
                pattern: "{name}-missing".into(),
            },
            &token,
        );
        assert!(
            batch.entries[0]
                .1
                .as_ref()
                .unwrap_err()
                .contains("protected input")
        );
        fs::remove_dir(junction).unwrap();
    }
    let out = root.join("outputs");
    for pattern in ["../../{name}", "C:\\escape\\{name}", "{name}/../../outside"] {
        let batch = plan(
            vec![request.clone()],
            &inputs,
            &OutputOptions {
                directory: Some(out.clone()),
                pattern: pattern.into(),
            },
            &token,
        );
        assert_eq!(
            batch.entries[0]
                .1
                .as_ref()
                .unwrap()
                .output
                .parent()
                .unwrap(),
            ffcraft_core::canonicalize_clean(root)
                .unwrap()
                .join("outputs")
        );
    }
    assert!(
        !out.exists(),
        "planning must leave the destination untouched"
    );
    let second = root.join("sub/source.mp4");
    fs::write(&second, b"another directory").unwrap();
    let batch = plan(
        vec![
            request.clone(),
            Request {
                input: second,
                ..request
            },
        ],
        &inputs,
        &OutputOptions {
            directory: Some(out),
            ..Default::default()
        },
        &token,
    );
    assert!(batch.entries[0].1.is_ok());
    assert!(
        batch.entries[1]
            .1
            .as_ref()
            .unwrap_err()
            .contains("Duplicate")
    );
    assert_eq!(hashes, inputs.iter().map(|p| sha256(p)).collect::<Vec<_>>());
}

#[test]
fn partial_encode_and_invalid_output_never_replace_destination() {
    let real = Tools::discover().expect("real ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, _) = generate(&real, temp.path());
    let tools = Tools {
        ffmpeg: fixture(),
        ffprobe: real.ffprobe,
    };
    let cancel = Cancellation::default();
    for label in ["partial-fail", "invalid-success"] {
        let input = temp.path().join(format!("{label}.mp4"));
        fs::copy(&video, &input).unwrap();
        let input_hash = sha256(&input);
        let batch = plan(
            vec![Request {
                id: 1,
                input: input.clone(),
                settings: Settings::new(Mode::Media),
            }],
            std::slice::from_ref(&input),
            &OutputOptions::default(),
            &cancel,
        );
        let destination = batch.entries[0].1.as_ref().unwrap().output.clone();
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, b"old competing bytes").unwrap();
        let old_hash = sha256(&destination);
        let mut outcome = None;
        execute(batch, &tools, &cancel, |e| {
            if let Event::Finished(_, o) = e {
                outcome = Some(o)
            }
        });
        match outcome {
            Some(Outcome::Failed(error)) => {
                if label == "partial-fail" {
                    assert!(error.contains("42") && error.contains("partial write"));
                } else {
                    assert!(error.contains("ffprobe"));
                }
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(sha256(&input), input_hash);
        assert_eq!(sha256(&destination), old_hash);
        assert_no_temporary(destination.parent().unwrap());
    }
}

#[test]
fn validation_barrier_cancellation_and_atomic_competitor() {
    let real = Tools::discover().expect("FFmpeg/ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, _) = generate(&real, temp.path());
    let source_hash = sha256(&video);
    for cancelling in [false, true] {
        let out = temp.path().join(if cancelling {
            "cancel-validation"
        } else {
            "compete-validation"
        });
        fs::create_dir(&out).unwrap();
        fs::write(out.join("hold-validation"), b"hold").unwrap();
        let cancel = Cancellation::default();
        let batch = plan(
            vec![Request {
                id: 1,
                input: video.clone(),
                settings: Settings::new(Mode::Media),
            }],
            std::slice::from_ref(&video),
            &OutputOptions {
                directory: Some(out.clone()),
                ..Default::default()
            },
            &cancel,
        );
        let destination = batch.entries[0].1.as_ref().unwrap().output.clone();
        let token = cancel.clone();
        let tools = Tools {
            ffmpeg: real.ffmpeg.clone(),
            ffprobe: fixture(),
        };
        let worker = thread::spawn(move || {
            let mut result = None;
            execute(batch, &tools, &token, |e| {
                if let Event::Finished(_, o) = e {
                    result = Some(o)
                }
            });
            result
        });
        for _ in 0..1000 {
            if out.join("validation-started").exists() || worker.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let reached = out.join("validation-started").exists();
        fs::write(&destination, b"competitor won at validation barrier").unwrap();
        let old_hash = sha256(&destination);
        if cancelling || !reached {
            cancel.cancel();
        } else {
            fs::write(out.join("validation-release"), b"release").unwrap();
        }
        let outcome = worker.join().unwrap();
        assert!(
            reached,
            "output validation barrier not reached: {outcome:?}"
        );
        if cancelling {
            assert!(matches!(outcome, Some(Outcome::Cancelled)));
        } else {
            assert!(matches!(outcome, Some(Outcome::Failed(_))));
        }
        assert_eq!(sha256(&video), source_hash);
        assert_eq!(sha256(&destination), old_hash);
        assert_no_temporary(&out);
    }
}

#[test]
fn cancelling_probe_and_between_tasks_prevents_remaining_work() {
    let real = Tools::discover().expect("FFmpeg/ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, _) = generate(&real, temp.path());
    let waiting = temp.path().join("probe-wait.mp4");
    fs::copy(&video, &waiting).unwrap();
    let cancel = Cancellation::default();
    let requests = vec![
        Request {
            id: 1,
            input: waiting.clone(),
            settings: Settings::new(Mode::Media),
        },
        Request {
            id: 2,
            input: video.clone(),
            settings: Settings::new(Mode::Media),
        },
    ];
    let batch = plan(
        requests.clone(),
        &[waiting.clone(), video.clone()],
        &OutputOptions::default(),
        &cancel,
    );
    let tools = Tools {
        ffmpeg: real.ffmpeg.clone(),
        ffprobe: fixture(),
    };
    let token = cancel.clone();
    let worker = thread::spawn(move || {
        let mut events = Vec::new();
        execute(batch, &tools, &token, |e| events.push(e));
        events
    });
    for _ in 0..500 {
        if waiting.with_extension("probe-started").exists() || worker.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    cancel.cancel();
    let events = worker.join().unwrap();
    assert!(waiting.with_extension("probe-started").exists());
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Started(_)))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Finished(_, Outcome::Cancelled)))
            .count(),
        2
    );
    assert_no_temporary(&temp.path().join("FFCraft-output"));
    let cancel = Cancellation::default();
    let batch = plan(
        requests,
        &[waiting, video],
        &OutputOptions::default(),
        &cancel,
    );
    let mut events = Vec::new();
    execute(batch, &real, &cancel, |e| {
        if matches!(e, Event::Finished(1, Outcome::Completed { .. })) {
            cancel.cancel();
        }
        events.push(e);
    });
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Finished(1, Outcome::Completed { .. })))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Finished(2, Outcome::Cancelled)))
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Started(_)))
            .count(),
        1
    );
}

#[test]
fn real_silent_video_audio_removal_jpeg_and_broken_middle_task() {
    let tools = Tools::discover().expect("FFmpeg/ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, image) = generate(&tools, temp.path());
    let token = Cancellation::default();
    let silent = temp.path().join("无音轨 silent.mp4");
    let jpeg = temp.path().join("输入 image.jpg");
    for (source, destination, extra) in [
        (&video, &silent, args(&["-an", "-c:v", "copy"])),
        (&image, &jpeg, args(&["-frames:v", "1", "-c:v", "mjpeg"])),
    ] {
        let mut argv = args(&["-nostdin", "-n", "-v", "error", "-i"]);
        argv.push(source.clone().into_os_string());
        argv.extend(extra);
        argv.push(destination.clone().into_os_string());
        let result = process::run(
            &tools.ffmpeg,
            &argv,
            &token,
            Duration::from_secs(30),
            |_| {},
        )
        .unwrap();
        assert!(result.success, "{}", result.stderr);
    }
    let broken = temp.path().join("损坏 broken.mp4");
    fs::write(&broken, b"not media").unwrap();
    let inputs = [silent.clone(), broken.clone(), video.clone(), jpeg.clone()];
    let hashes = inputs.iter().map(|p| sha256(p)).collect::<Vec<_>>();
    let mut imported = Vec::new();
    discover(vec![jpeg.clone()], Mode::Image, &tools, &token, |e| {
        if let ImportEvent::File { path, .. } = e {
            imported.push(path);
        }
    })
    .unwrap();
    assert_eq!(
        imported,
        vec![ffcraft_core::canonicalize_clean(&jpeg).unwrap()]
    );
    let requests = inputs
        .iter()
        .enumerate()
        .map(|(id, path)| {
            let mut settings = Settings::new(if id == 3 { Mode::Image } else { Mode::Media });
            if id == 2 {
                settings.audio = Audio::Remove;
            }
            if id == 3 {
                settings.format = Format::Png;
            }
            Request {
                id: id as u64,
                input: path.clone(),
                settings,
            }
        })
        .collect();
    let batch = plan(requests, &inputs, &OutputOptions::default(), &token);
    let mut outcomes = Vec::new();
    execute(batch, &tools, &token, |e| {
        if let Event::Finished(id, o) = e {
            outcomes.push((id, o));
        }
    });
    assert_eq!(outcomes.len(), 4);
    assert!(matches!(&outcomes[1].1, Outcome::Failed(e) if e.contains("ffprobe")));
    for index in [0, 2, 3] {
        let Outcome::Completed { output, .. } = &outcomes[index].1 else {
            panic!("{:?}", outcomes[index]);
        };
        let info = probe(&tools, output, &token).unwrap();
        assert!(info.has_video && !info.has_audio && info.bytes > 0);
        if index == 3 {
            assert_eq!((info.width, info.height), (64, 48));
            assert_eq!(info.video_codec, "png");
        } else {
            assert_eq!(info.video_codec, "h264");
            assert!((0.9..1.3).contains(&info.duration));
        }
    }
    assert_eq!(hashes, inputs.iter().map(|p| sha256(p)).collect::<Vec<_>>());
    assert_no_temporary(&temp.path().join("FFCraft-output"));
}

#[test]
fn parent_exit_and_callback_panic_reap_descendants_with_or_without_pipes() {
    for mode in ["orphan", "orphan-detached", "tree"] {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("heartbeat.txt");
        let start = std::time::Instant::now();
        let result = std::panic::catch_unwind(|| {
            process::run(
                &fixture(),
                &[mode.into(), marker.clone().into_os_string()],
                &Cancellation::default(),
                Duration::from_secs(10),
                |_| {
                    if mode == "tree" && marker.exists() {
                        panic!("Injected progress callback panic");
                    }
                },
            )
        });
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(marker.exists(), "descendant did not start");
        if mode == "tree" {
            assert!(result.is_err());
        } else {
            assert!(result.unwrap().unwrap().success);
        }
        let hash = sha256(&marker);
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            sha256(&marker),
            hash,
            "descendant survived runner return/unwind"
        );
    }
}

#[test]
fn audio_has_one_rate_source_and_real_outputs_match_it() {
    let tools = Tools::discover().expect("FFmpeg/ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, _) = generate(&tools, temp.path());
    let token = Cancellation::default();
    let info = probe(&tools, &video, &token).unwrap();
    let mut settings = Settings::new(Mode::Media);
    settings.format = Format::Mp3;
    for unsupported in [Goal::Quality(23), Goal::Bitrate(32), Goal::TargetMiB(1.)] {
        settings.goal = unsupported;
        assert!(arguments(&video, Path::new("out.mp3"), &settings, &info).is_err());
    }
    settings.goal = Goal::AudioBitrate;
    let mut requests = Vec::new();
    for rate in [32, 320] {
        settings.audio_kbps = rate;
        let argv = arguments(&video, Path::new("out.mp3"), &settings, &info).unwrap();
        assert!(
            argv.windows(2)
                .any(|a| a == [OsString::from("-b:a"), OsString::from(format!("{rate}k"))])
        );
        assert!(
            output_name(&video, "{name}_{label}", &settings)
                .unwrap()
                .ends_with(&format!("_{rate}k.mp3"))
        );
        requests.push(Request {
            id: rate as u64,
            input: video.clone(),
            settings: settings.clone(),
        });
    }
    let batch = plan(
        requests,
        std::slice::from_ref(&video),
        &OutputOptions::default(),
        &token,
    );
    let mut sizes = Vec::new();
    execute(batch, &tools, &token, |event| {
        if let Event::Finished(_, outcome) = event {
            let Outcome::Completed { output, bytes, .. } = outcome else {
                panic!("{outcome:?}")
            };
            let info = probe(&tools, &output, &token).unwrap();
            assert_eq!(info.audio_codec, "mp3");
            let mut argv = args(&[
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=bit_rate",
                "-of",
                "json",
            ]);
            argv.push(output.into_os_string());
            let result = process::run(
                &tools.ffprobe,
                &argv,
                &token,
                Duration::from_secs(10),
                |_| {},
            )
            .unwrap();
            assert!(result.success);
            let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
            let bps = json["streams"][0]["bit_rate"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap();
            assert_eq!(bps, if sizes.is_empty() { 32000 } else { 320000 });
            sizes.push(bytes);
        }
    });
    assert_eq!(sizes.len(), 2);
    assert!(sizes[1] > sizes[0] * 5);
}

#[test]
fn missing_queue_positions_and_recursive_managed_outputs_are_protected() {
    let tools = Tools::discover().expect("FFmpeg/ffprobe required");
    let temp = tempfile::tempdir().unwrap();
    let (video, _) = generate(&tools, temp.path());
    let token = Cancellation::default();
    let request = Request {
        id: 1,
        input: video.clone(),
        settings: Settings::new(Mode::Media),
    };
    let options = OutputOptions::default();
    let planned = plan(
        vec![request.clone()],
        std::slice::from_ref(&video),
        &options,
        &token,
    );
    let output = planned.entries[0].1.as_ref().unwrap().output.clone();
    let mut protected = vec![video.clone(), output.clone()];
    let rejected = plan(vec![request], &protected, &options, &token);
    assert!(
        rejected.entries[0]
            .1
            .as_ref()
            .unwrap_err()
            .contains("protected input")
    );
    // A nonexistent suffix with lexical parent segments must protect the same position.
    protected[1] = output
        .parent()
        .unwrap()
        .join("absent/../")
        .join(output.file_name().unwrap());
    let request = Request {
        id: 1,
        input: video.clone(),
        settings: Settings::new(Mode::Media),
    };
    assert!(
        plan(vec![request], &protected, &options, &token).entries[0]
            .1
            .is_err()
    );
    execute(planned, &tools, &token, |e| {
        if let Event::Finished(_, o) = e {
            assert!(matches!(o, Outcome::Completed { .. }));
        }
    });
    let mut found = Vec::new();
    discover(
        vec![temp.path().to_owned()],
        Mode::Media,
        &tools,
        &token,
        |e| {
            if let ImportEvent::File { path, root, .. } = e {
                assert!(root.is_some());
                found.push(path);
            }
        },
    )
    .unwrap();
    assert_eq!(
        found,
        vec![ffcraft_core::canonicalize_clean(&video).unwrap()]
    );
    let mut explicit = Vec::new();
    discover(vec![output.clone()], Mode::Media, &tools, &token, |e| {
        if let ImportEvent::File { path, root, .. } = e {
            assert!(root.is_none());
            explicit.push(path);
        }
    })
    .unwrap();
    assert_eq!(
        explicit,
        vec![ffcraft_core::canonicalize_clean(&output).unwrap()]
    );
}

#[test]
fn concurrent_plans_release_only_the_outputs_they_reserved() {
    let registry = execute::OutputReservations::default();
    let make_plan = |name: &str| BatchPlan {
        entries: vec![(
            1,
            Ok(execute::Planned {
                request: Request {
                    id: 1,
                    input: "input.mp4".into(),
                    settings: Settings::new(Mode::Media),
                },
                output: name.into(),
            }),
        )],
    };
    let mut first = make_plan("Output.mp4");
    let owner = registry.reserve(&mut first);
    assert!(first.entries[0].1.is_ok());
    for _ in 0..2 {
        let mut conflict = make_plan("output.mp4");
        drop(registry.reserve(&mut conflict));
        assert!(conflict.entries[0].1.is_err());
    }
    drop(owner);
    let mut next = make_plan("Output.mp4");
    let _owner = registry.reserve(&mut next);
    assert!(next.entries[0].1.is_ok());
}
