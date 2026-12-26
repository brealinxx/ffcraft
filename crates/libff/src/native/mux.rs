use super::{
    AudioMode, AudioTrackSelection, CancellationToken, ExternalAudioMode, OutputFormat, Progress,
    ProgressPhase, SubtitleMode, TranscodeOptions,
    track::{AudioMixer, Encoder},
};
use ffmpeg_next::{self as av, Packet, codec, format, media};
use std::{
    path::Path,
    time::{Duration, Instant},
};

enum Operation {
    Copy(usize),
    Encode(Box<Encoder>),
    Mix(Box<AudioMixer>),
}

pub(super) fn run(
    input: &Path,
    output: &Path,
    opts: &TranscodeOptions,
    cancel: &CancellationToken,
    report: &dyn Fn(Progress),
    pass: Option<(u8, &str)>,
    encoder_threads: usize,
) -> Result<(), av::Error> {
    let started = Instant::now();
    let token = cancel.clone();
    let mut source = format::input_with_interrupt(input, move || {
        token.is_cancelled() || started.elapsed() >= Duration::from_secs(86400)
    })?;
    let mut dest = format::output(output)?;
    let origin = source
        .streams()
        .filter_map(|s| {
            (s.start_time() != av::ffi::AV_NOPTS_VALUE)
                .then(|| s.start_time() as f64 * f64::from(s.time_base()))
        })
        .reduce(f64::min)
        .unwrap_or(0.);
    let container_dur = (source.duration() > 0 && source.duration() != av::ffi::AV_NOPTS_VALUE)
        .then(|| source.duration() as f64 / av::ffi::AV_TIME_BASE as f64)
        .filter(|d| d.is_finite() && *d > 0.0);
    let stream_dur = source
        .streams()
        .filter_map(|s| {
            let d = s.duration();
            (d > 0 && d != av::ffi::AV_NOPTS_VALUE)
                .then(|| (d as f64 * f64::from(s.time_base())).max(0.0))
                .filter(|secs| secs.is_finite() && *secs > 0.0)
        })
        .reduce(f64::max);
    let known_duration = container_dur.or(stream_dur);
    let total = match (known_duration, opts.trim_end_seconds) {
        (Some(d), Some(end)) => (end.min(d) - opts.trim_start_seconds).max(0.0),
        (Some(d), None) => (d - opts.trim_start_seconds).max(0.0),
        (None, Some(end)) => (end - opts.trim_start_seconds).max(0.0),
        (None, None) => 0.0,
    };
    let image = matches!(
        opts.output_format,
        OutputFormat::Jpeg | OutputFormat::Png | OutputFormat::Webp
    );
    let audio_only = matches!(
        opts.output_format,
        OutputFormat::M4a
            | OutputFormat::Aac
            | OutputFormat::Flac
            | OutputFormat::Mp3
            | OutputFormat::Wav
            | OutputFormat::Ogg
            | OutputFormat::Opus
    );
    let mut tracks = std::collections::BTreeMap::new();
    if !audio_only {
        let video = source
            .streams()
            .find(|s| {
                s.parameters().medium() == media::Type::Video
                    && !s
                        .disposition()
                        .contains(format::stream::Disposition::ATTACHED_PIC)
            })
            .ok_or(av::Error::StreamNotFound)?;
        let operation = if opts.stream_copy {
            copy(&video, &mut dest)?
        } else {
            Operation::Encode(Box::new(Encoder::video(
                &video,
                input,
                &mut dest,
                opts,
                origin,
                total.max(0.),
                pass,
                encoder_threads,
            )?))
        };
        tracks.insert(video.index(), operation);
    }
    struct ExternalAudioState {
        input: format::context::Input,
        stream_index: usize,
        time_base: av::Rational,
        encoder: Option<Encoder>,
        loop_audio: bool,
        eof: bool,
        pts_offset: i64,
        last_pts: i64,
        packets_in_loop: usize,
        target_seconds: Option<f64>,
    }
    let mut external_audio: Option<ExternalAudioState> = None;

    if !image
        && opts.output_format != OutputFormat::Gif
        && opts.audio_mode != AudioMode::Remove
        && !matches!(pass, Some((1, _)))
    {
        if let Some(ext) = opts
            .external_audio
            .as_ref()
            .filter(|e| !e.path.as_os_str().is_empty())
        {
            let ext_token = cancel.clone();
            let ext_source = format::input_with_interrupt(&ext.path, move || {
                ext_token.is_cancelled() || started.elapsed() >= Duration::from_secs(86400)
            })?;
            let ext_stream = ext_source
                .streams()
                .find(|s| s.parameters().medium() == media::Type::Audio)
                .ok_or(av::Error::StreamNotFound)?;
            let ext_stream_idx = ext_stream.index();
            let ext_origin = if ext_stream.start_time() != av::ffi::AV_NOPTS_VALUE {
                ext_stream.start_time() as f64 * f64::from(ext_stream.time_base())
            } else {
                0.
            };
            let main_audio_idx = source
                .streams()
                .find(|s| s.parameters().medium() == media::Type::Audio)
                .map(|s| s.index());
            if ext.mode == ExternalAudioMode::Mix
                && let Some(main_idx) = main_audio_idx
            {
                let main_stream = source.stream(main_idx).ok_or(av::Error::Bug)?;
                let mixer = AudioMixer::new(
                    &main_stream,
                    &ext_stream,
                    &mut dest,
                    opts,
                    origin,
                    ext_origin,
                    ext.volume_db,
                    total.max(0.),
                )?;
                let ext_tb = ext_stream.time_base();
                tracks.insert(main_idx, Operation::Mix(Box::new(mixer)));
                external_audio = Some(ExternalAudioState {
                    input: ext_source,
                    stream_index: ext_stream_idx,
                    time_base: ext_tb,
                    encoder: None,
                    loop_audio: ext.loop_audio,
                    eof: false,
                    pts_offset: 0,
                    last_pts: 0,
                    packets_in_loop: 0,
                    target_seconds: None,
                });
            } else {
                let effective_dur = if total > 0.05 {
                    let speed = if opts.speed.is_finite() && opts.speed > 0.1 {
                        opts.speed.clamp(0.25, 4.0)
                    } else {
                        1.0
                    };
                    Some(total / speed)
                } else {
                    None
                };
                let mut ext_opts = opts.clone();
                ext_opts.speed = 1.0;
                let ext_tb = ext_stream.time_base();
                let enc = Encoder::audio_external(
                    &ext_stream,
                    &mut dest,
                    &ext_opts,
                    ext_origin,
                    ext.volume_db,
                    effective_dur,
                )?;
                external_audio = Some(ExternalAudioState {
                    input: ext_source,
                    stream_index: ext_stream_idx,
                    time_base: ext_tb,
                    encoder: Some(enc),
                    loop_audio: ext.loop_audio,
                    eof: false,
                    pts_offset: 0,
                    last_pts: 0,
                    packets_in_loop: 0,
                    target_seconds: effective_dur,
                });
            }
        } else {
            let audio_streams: Vec<usize> = source
                .streams()
                .filter(|s| s.parameters().medium() == media::Type::Audio)
                .map(|s| s.index())
                .collect();
            let selected_audio: Vec<usize> = match opts.audio_tracks {
                AudioTrackSelection::First => audio_streams.into_iter().take(1).collect(),
                AudioTrackSelection::All => {
                    if audio_only {
                        audio_streams.into_iter().take(1).collect()
                    } else {
                        audio_streams
                    }
                }
                AudioTrackSelection::Index(idx) => {
                    audio_streams.get(idx).copied().into_iter().collect()
                }
            };
            if selected_audio.is_empty() && audio_only {
                return Err(av::Error::StreamNotFound);
            }
            for stream_index in selected_audio {
                let audio = source.stream(stream_index).ok_or(av::Error::Bug)?;
                let operation =
                    if (opts.stream_copy || !audio_only) && opts.audio_mode == AudioMode::Copy {
                        if !opts.copy_audio {
                            None
                        } else {
                            Some(copy(&audio, &mut dest)?)
                        }
                    } else {
                        Some(Operation::Encode(Box::new(Encoder::audio(
                            &audio,
                            &mut dest,
                            opts,
                            origin,
                            total.max(0.),
                        )?)))
                    };
                if let Some(operation) = operation {
                    tracks.insert(audio.index(), operation);
                }
            }
        }
    }
    let mut cover_art: Option<(format::context::Input, usize, usize)> = None;
    if audio_only
        && matches!(
            opts.output_format,
            OutputFormat::Mp3 | OutputFormat::M4a | OutputFormat::Flac
        )
    {
        if let Some(cover_path) = opts
            .cover_art_path
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
            && let Ok(cover_input) = format::input(cover_path)
            && let Some(cover_stream) = cover_input
                .streams()
                .find(|s| s.parameters().medium() == media::Type::Video)
        {
            let src_idx = cover_stream.index();
            if let Ok(Operation::Copy(dst_idx)) = copy(&cover_stream, &mut dest) {
                cover_art = Some((cover_input, src_idx, dst_idx));
            }
        } else if opts.preserve_cover_art
            && !opts.clear_metadata
            && let Some(attached) = source.streams().find(|s| {
                s.disposition()
                    .contains(format::stream::Disposition::ATTACHED_PIC)
            })
            && let Ok(cover_input) = format::input(input)
            && let Ok(Operation::Copy(dst_idx)) = copy(&attached, &mut dest)
        {
            cover_art = Some((cover_input, attached.index(), dst_idx));
        }
    }
    if !image
        && !audio_only
        && opts.output_format != OutputFormat::Gif
        && opts.subtitle_mode != SubtitleMode::None
        && !matches!(pass, Some((1, _)))
        && matches!(
            opts.output_format,
            OutputFormat::Mkv | OutputFormat::Mp4 | OutputFormat::Mov
        )
    {
        let subtitle_streams: Vec<usize> = source
            .streams()
            .filter(|s| {
                s.parameters().medium() == media::Type::Subtitle
                    && subtitle_compatible(s.parameters().id(), opts.output_format)
            })
            .map(|s| s.index())
            .collect();
        let selected_subtitles: Vec<usize> = match opts.subtitle_mode {
            SubtitleMode::None | SubtitleMode::BurnFirst => Vec::new(),
            SubtitleMode::CopyFirst => subtitle_streams.into_iter().take(1).collect(),
            SubtitleMode::CopyAll => subtitle_streams,
        };
        for stream_index in selected_subtitles {
            let subtitle = source.stream(stream_index).ok_or(av::Error::Bug)?;
            if let Ok(operation) = copy(&subtitle, &mut dest) {
                tracks.insert(subtitle.index(), operation);
            }
        }
    }
    let mut embedded_subtitle: Option<(format::context::Input, usize, usize, av::Rational)> = None;
    if !image
        && !audio_only
        && opts.output_format != OutputFormat::Gif
        && !matches!(pass, Some((1, _)))
        && let Some(sub_path) = opts
            .subtitle_embed_path
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
    {
        let sub_in = format::input(sub_path)?;
        let sub_stream = sub_in
            .streams()
            .find(|s| s.parameters().medium() == media::Type::Subtitle)
            .ok_or(av::Error::StreamNotFound)?;
        if !subtitle_compatible(sub_stream.parameters().id(), opts.output_format) {
            return Err(av::Error::EncoderNotFound);
        }
        let src_idx = sub_stream.index();
        let src_tb = sub_stream.time_base();
        if let Operation::Copy(dst_idx) = copy(&sub_stream, &mut dest)? {
            embedded_subtitle = Some((sub_in, src_idx, dst_idx, src_tb));
        }
    }
    let should_drop_key = |key: &str| {
        opts.strip_metadata_keys
            .iter()
            .any(|k| k.eq_ignore_ascii_case(key))
    };
    if !opts.clear_metadata {
        let mut filtered_meta = av::Dictionary::new();
        for (k, v) in source.metadata().iter() {
            if !should_drop_key(k) {
                filtered_meta.set(k, v);
            }
        }
        dest.set_metadata(filtered_meta);
        for (&input_index, operation) in &tracks {
            let output_index = match operation {
                Operation::Copy(index) => *index,
                Operation::Encode(enc) => enc.output,
                Operation::Mix(mixer) => mixer.output,
            };
            let mut filtered_stream_meta = av::Dictionary::new();
            for (k, v) in source
                .stream(input_index)
                .ok_or(av::Error::Bug)?
                .metadata()
                .iter()
            {
                if !should_drop_key(k) {
                    filtered_stream_meta.set(k, v);
                }
            }
            dest.stream_mut(output_index)
                .ok_or(av::Error::Bug)?
                .set_metadata(filtered_stream_meta);
        }
    }
    if opts.keep_chapters && !opts.clear_metadata {
        for chapter in source.chapters() {
            let tb = chapter.time_base();
            let offset = ((origin + opts.trim_start_seconds) / f64::from(tb)).round() as i64;
            let start = chapter.start().saturating_sub(offset).max(0);
            let mut end = chapter.end().saturating_sub(offset);
            if let Some(limit) = opts.trim_end_seconds {
                end = end.min(((limit - opts.trim_start_seconds) / f64::from(tb)).round() as i64);
            }
            if end > start {
                let metadata = chapter.metadata();
                let mut copy = dest.add_chapter(
                    chapter.id(),
                    tb,
                    start,
                    end,
                    metadata.get("title").unwrap_or(""),
                )?;
                for (key, value) in metadata.iter() {
                    copy.set_metadata(key, value);
                }
            }
        }
    }
    let mut dict = av::Dictionary::new();
    if opts.web_optimize && matches!(opts.output_format, OutputFormat::Mp4 | OutputFormat::Mov) {
        dict.set("movflags", "+faststart");
    }
    if matches!(opts.output_format, OutputFormat::Png | OutputFormat::Jpeg) {
        dict.set("update", "1");
    }
    dest.write_header_with(dict)?;
    if let Some((mut cover_in, src_idx, dst_idx)) = cover_art {
        let mut cover_pkt = Packet::empty();
        while cover_pkt.read(&mut cover_in).is_ok() {
            if cover_pkt.stream() != src_idx {
                continue;
            }
            cover_pkt.set_pts(Some(0));
            cover_pkt.set_dts(Some(0));
            cover_pkt.set_stream(dst_idx);
            cover_pkt.set_position(-1);
            let _ = cover_pkt.write_interleaved(&mut dest);
            break;
        }
    }
    if opts.stream_copy && opts.trim_start_seconds > 0. {
        let start = ((origin + opts.trim_start_seconds) * av::ffi::AV_TIME_BASE as f64) as i64;
        source.seek(start, ..start)?;
    }
    let mut last = None;
    let mut max_main_out_secs = 0.0f64;
    let speed_factor = if opts.speed.is_finite() && opts.speed > 0.1 {
        opts.speed.clamp(0.25, 4.0)
    } else {
        1.0
    };
    loop {
        if cancel.is_cancelled() {
            return Err(av::Error::Exit);
        }
        let mut packet = Packet::empty();
        match packet.read(&mut source) {
            Ok(()) => {}
            Err(av::Error::Eof) => break,
            Err(err) => return Err(err),
        }
        let Some(track) = tracks.get_mut(&packet.stream()) else {
            continue;
        };
        let tb = source
            .stream(packet.stream())
            .ok_or(av::Error::Bug)?
            .time_base();
        let seconds = packet
            .pts()
            .or_else(|| packet.dts())
            .map(|t| t as f64 * f64::from(tb) - origin);
        if let Some(secs) = seconds
            && secs.is_finite()
        {
            let trimmed = if opts.trim_end_seconds.is_some_and(|end| secs > end) {
                opts.trim_end_seconds.unwrap_or(secs)
            } else {
                secs
            };
            let out_secs = ((trimmed - opts.trim_start_seconds).max(0.0)) / speed_factor;
            if out_secs > max_main_out_secs {
                max_main_out_secs = out_secs;
            }
        }
        if let Some(seconds) = seconds
            && last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(100))
        {
            let processed = (seconds - opts.trim_start_seconds).max(0.);
            let fraction = (total > 0.).then(|| {
                let v = (processed / total).clamp(0., 1.);
                match pass {
                    Some((1, _)) => v * 0.5,
                    Some((2, _)) => 0.5 + v * 0.5,
                    _ => v,
                }
            });
            report(Progress {
                phase: ProgressPhase::Encoding,
                fraction,
                processed_seconds: Some(processed),
                total_seconds: (total > 0.).then_some(total),
                speed: Some(processed / started.elapsed().as_secs_f64().max(0.001)),
                message: None,
            });
            last = Some(Instant::now());
        }
        match track {
            Operation::Encode(enc) => {
                enc.process(Some(&packet), &mut dest, cancel)?;
                if image && enc.finished {
                    break;
                }
                // Interleave ExternalAudioMode::Replace packets with video timestamps.
                if let Some(target_t) = seconds
                    && let Some(ext) = external_audio.as_mut()
                    && !ext.eof
                    && let Some(ref mut ext_enc) = ext.encoder
                {
                    let speed = if opts.speed.is_finite() && opts.speed > 0.1 {
                        opts.speed.clamp(0.25, 4.0)
                    } else {
                        1.0
                    };
                    let video_out_secs = ((target_t - opts.trim_start_seconds).max(0.0)) / speed;
                    let mut ext_pkt = Packet::empty();
                    while !ext.eof
                        && !ext_enc.finished
                        && (ext.last_pts as f64 * f64::from(ext.time_base)) <= video_out_secs + 0.2
                    {
                        match ext_pkt.read(&mut ext.input) {
                            Ok(()) => {
                                if ext_pkt.stream() != ext.stream_index {
                                    continue;
                                }
                                ext.packets_in_loop += 1;
                                let dur = ext_pkt.duration().max(1);
                                let raw_pts = ext_pkt.pts().or_else(|| ext_pkt.dts()).unwrap_or(0);
                                let shifted = raw_pts.saturating_add(ext.pts_offset);
                                ext.last_pts = shifted.saturating_add(dur);
                                ext_pkt.set_pts(Some(shifted));
                                ext_pkt.set_dts(Some(shifted));
                                ext_enc.process(Some(&ext_pkt), &mut dest, cancel)?;
                            }
                            Err(av::Error::Eof) => {
                                let reached_target = ext.target_seconds.is_some_and(|lim| {
                                    ext.last_pts as f64 * f64::from(ext.time_base) >= lim
                                });
                                if ext.loop_audio
                                    && !reached_target
                                    && ext.packets_in_loop > 0
                                    && ext.input.seek(0, ..0).is_ok()
                                {
                                    ext.pts_offset = ext.last_pts;
                                    ext.packets_in_loop = 0;
                                    ext_enc.reset_decoder_for_loop();
                                    continue;
                                }
                                ext.eof = true;
                                break;
                            }
                            Err(err) => return Err(err),
                        }
                    }
                }
            }
            Operation::Mix(mixer) => {
                // Pace BGM packets by timestamp so differing frame sizes never starve or truncate.
                let main_secs = seconds
                    .map(|t| (t - opts.trim_start_seconds).max(0.0))
                    .unwrap_or(0.0);
                if let Some(ext) = external_audio.as_mut()
                    && !ext.eof
                {
                    let mut bgm_pkt = Packet::empty();
                    while !ext.eof && mixer.bgm_seconds() <= main_secs + 0.15 {
                        match bgm_pkt.read(&mut ext.input) {
                            Ok(()) => {
                                if bgm_pkt.stream() == ext.stream_index {
                                    ext.packets_in_loop += 1;
                                    mixer.push_bgm_packet(&bgm_pkt, &mut dest, cancel)?;
                                }
                            }
                            Err(av::Error::Eof) => {
                                if ext.loop_audio
                                    && ext.packets_in_loop > 0
                                    && ext.input.seek(0, ..0).is_ok()
                                {
                                    ext.packets_in_loop = 0;
                                    mixer.prepare_bgm_loop(&mut dest, cancel)?;
                                    continue;
                                }
                                ext.eof = true;
                                mixer.flush_bgm(&mut dest, cancel)?;
                                break;
                            }
                            Err(err) => return Err(err),
                        }
                    }
                }
                mixer.push_main(Some(&packet), &mut dest, cancel)?;
            }
            Operation::Copy(index) => {
                let start = opts.trim_start_seconds;
                if seconds.is_some_and(|t| {
                    (start > 0. && t < start && !opts.stream_copy)
                        || opts.trim_end_seconds.is_some_and(|end| t >= end)
                }) {
                    continue;
                }
                let offset = ((origin + start) / f64::from(tb)).round() as i64;
                packet.set_pts(packet.pts().map(|t| t.saturating_sub(offset)));
                packet.set_dts(packet.dts().map(|t| t.saturating_sub(offset)));
                packet.rescale_ts(tb, dest.stream(*index).ok_or(av::Error::Bug)?.time_base());
                packet.set_position(-1);
                packet.set_stream(*index);
                packet.write_interleaved(&mut dest)?;
            }
        }
    }
    for track in tracks.values_mut() {
        match track {
            Operation::Encode(enc) => {
                enc.process(None, &mut dest, cancel)?;
            }
            Operation::Mix(mixer) => {
                mixer.push_main(None, &mut dest, cancel)?;
            }
            Operation::Copy(_) => {}
        }
    }
    if let Some(mut ext) = external_audio
        && let Some(mut enc) = ext.encoder.take()
    {
        if ext.target_seconds.is_none() {
            if max_main_out_secs > 0.05 {
                ext.target_seconds = Some(max_main_out_secs);
            } else {
                ext.loop_audio = false;
            }
        }
        let mut pkt = Packet::empty();
        while !ext.eof && !enc.finished {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            if ext.target_seconds.is_some_and(|lim| {
                ext.last_pts != av::ffi::AV_NOPTS_VALUE
                    && ext.last_pts > 0
                    && ext.last_pts as f64 * f64::from(ext.time_base) >= lim
            }) {
                break;
            }
            match pkt.read(&mut ext.input) {
                Ok(()) => {
                    if pkt.stream() == ext.stream_index {
                        ext.packets_in_loop += 1;
                        let dur = pkt.duration().max(1);
                        let raw_pts = pkt.pts().or_else(|| pkt.dts()).unwrap_or(0);
                        let shifted = raw_pts.saturating_add(ext.pts_offset);
                        ext.last_pts = shifted.saturating_add(dur);
                        pkt.set_pts(Some(shifted));
                        pkt.set_dts(Some(shifted));
                        enc.process(Some(&pkt), &mut dest, cancel)?;
                    }
                }
                Err(av::Error::Eof) => {
                    let reached_target = ext
                        .target_seconds
                        .is_some_and(|lim| ext.last_pts as f64 * f64::from(ext.time_base) >= lim);
                    if ext.loop_audio
                        && !reached_target
                        && ext.packets_in_loop > 0
                        && ext.input.seek(0, ..0).is_ok()
                    {
                        ext.pts_offset = ext.last_pts;
                        ext.packets_in_loop = 0;
                        enc.reset_decoder_for_loop();
                        continue;
                    }
                    break;
                }
                Err(err) => return Err(err),
            }
        }
        enc.process(None, &mut dest, cancel)?;
    }
    if let Some((mut sub_in, src_idx, dst_idx, src_tb)) = embedded_subtitle {
        let dst_tb = dest.stream(dst_idx).ok_or(av::Error::Bug)?.time_base();
        let speed = if opts.speed.is_finite() && (opts.speed - 1.0).abs() > 0.005 {
            opts.speed.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let mut sub_pkt = Packet::empty();
        while sub_pkt.read(&mut sub_in).is_ok() {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            if sub_pkt.stream() != src_idx {
                continue;
            }
            let raw_pts_secs = sub_pkt
                .pts()
                .or_else(|| sub_pkt.dts())
                .map(|t| t as f64 * f64::from(src_tb))
                .unwrap_or(0.0);
            if opts.trim_start_seconds > 0.0 && raw_pts_secs < opts.trim_start_seconds {
                continue;
            }
            if opts.trim_end_seconds.is_some_and(|end| raw_pts_secs >= end) {
                continue;
            }
            let shifted_secs = ((raw_pts_secs - opts.trim_start_seconds).max(0.0)) / speed;
            let dst_pts = (shifted_secs / f64::from(dst_tb)).round() as i64;
            let dur_secs = (sub_pkt.duration().max(0) as f64 * f64::from(src_tb)) / speed;
            let dst_dur = (dur_secs / f64::from(dst_tb)).round() as i64;
            sub_pkt.set_pts(Some(dst_pts));
            sub_pkt.set_dts(Some(dst_pts));
            if dst_dur > 0 {
                sub_pkt.set_duration(dst_dur);
            }
            sub_pkt.set_position(-1);
            sub_pkt.set_stream(dst_idx);
            let _ = sub_pkt.write_interleaved(&mut dest);
        }
    }
    dest.write_trailer()
}

fn subtitle_compatible(id: codec::Id, format: OutputFormat) -> bool {
    match format {
        OutputFormat::Mkv => matches!(
            id,
            codec::Id::SUBRIP
                | codec::Id::SRT
                | codec::Id::ASS
                | codec::Id::SSA
                | codec::Id::WEBVTT
                | codec::Id::HDMV_PGS_SUBTITLE
                | codec::Id::DVD_SUBTITLE
                | codec::Id::TEXT
        ),
        OutputFormat::Mp4 | OutputFormat::Mov => matches!(id, codec::Id::MOV_TEXT),
        _ => false,
    }
}

fn copy(
    source: &format::stream::Stream,
    dest: &mut format::context::Output,
) -> Result<Operation, av::Error> {
    let mut stream = dest.add_stream(av::encoder::find(codec::Id::None))?;
    // Container FourCCs (e.g. MP4's mp4a) need to be selected by the new muxer.
    let parameters = source.parameters();
    let decoder = av::decoder::find(parameters.id()).ok_or(av::Error::DecoderNotFound)?;
    let mut options = av::Dictionary::new();
    options.set("codec_tag", "0");
    let context = codec::Context::from_parameters(parameters)?
        .decoder()
        .open_as_with(decoder, options)?;
    stream.set_parameters(&context);
    stream.set_time_base(source.time_base());
    Ok(Operation::Copy(stream.index()))
}
