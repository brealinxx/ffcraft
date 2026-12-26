use super::{
    AspectFitMode, AspectRatio, AudioCodecChoice, AudioMixdown, CancellationToken, DeinterlaceMode,
    DenoiseMode, FrameRateMode, GifPaletteMode, HardwareAcceleration, OutputFormat, SharpenMode,
    SubtitleMode, TextWatermark, TranscodeOptions, VideoEncoder, VideoRotation, WatermarkPosition,
};
use ffmpeg_next::{self as av, Packet, Rational, Rescale, codec, filter, format, frame, media};
use std::{io::Write as _, path::Path};

type Result<T> = std::result::Result<T, av::Error>;

pub(super) fn ready(result: Result<()>) -> Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(av::Error::Eof)
        | Err(av::Error::Other {
            errno: av::error::EAGAIN,
        }) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn filters(source: &str, args: &str, sink: &str, chain: &str) -> Result<filter::Graph> {
    let mut graph = filter::Graph::new();
    graph.add(
        &filter::find(source).ok_or(av::Error::FilterNotFound)?,
        "in",
        args,
    )?;
    graph.add(
        &filter::find(sink).ok_or(av::Error::FilterNotFound)?,
        "out",
        "",
    )?;
    graph.output("in", 0)?.input("out", 0)?.parse(chain)?;
    graph.validate()?;
    Ok(graph)
}

pub(super) fn filters_two_in(
    source_a: &str,
    args_a: &str,
    name_b: &str,
    source_b: &str,
    args_b: &str,
    sink: &str,
    spec: &str,
) -> Result<filter::Graph> {
    let mut graph = filter::Graph::new();
    graph.add(
        &filter::find(source_a).ok_or(av::Error::FilterNotFound)?,
        "in",
        args_a,
    )?;
    graph.add(
        &filter::find(source_b).ok_or(av::Error::FilterNotFound)?,
        name_b,
        args_b,
    )?;
    graph.add(
        &filter::find(sink).ok_or(av::Error::FilterNotFound)?,
        "out",
        "",
    )?;
    graph
        .output("in", 0)?
        .output(name_b, 0)?
        .input("out", 0)?
        .parse(spec)?;
    graph.validate()?;
    Ok(graph)
}

/// Escape a filesystem path for FFmpeg's `subtitles=filename='...'` option inside `avfilter_graph_parse_ptr`.
pub(super) fn escape_subtitle_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("'\\\\\\''"),
            _ => out.push(ch),
        }
    }
    out
}

/// Build a `libass` `subtitles` filter string when external burn-in or embedded `BurnFirst` is configured.
pub(super) fn subtitle_burn_filter(
    opts: &TranscodeOptions,
    source_path: Option<&Path>,
) -> Option<String> {
    if let Some(burn) = opts.subtitle_burn_in.as_ref()
        && !burn.path.as_os_str().is_empty()
    {
        let escaped = escape_subtitle_path(&burn.path);
        let mut style_parts = Vec::new();
        if let Some(size) = burn.font_size.filter(|&s| s > 0) {
            style_parts.push(format!("FontSize={size}"));
        }
        if let Some(margin) = burn.margin_v {
            style_parts.push(format!("MarginV={margin}"));
        }
        if let Some(extra) = burn.force_style.as_deref().filter(|s| !s.trim().is_empty()) {
            style_parts.push(extra.trim().replace('\'', "").replace(':', "\\:"));
        }
        if style_parts.is_empty() {
            return Some(format!("subtitles=filename='{escaped}'"));
        }
        let style = style_parts.join(",");
        return Some(format!(
            "subtitles=filename='{escaped}':force_style='{style}'"
        ));
    }
    if opts.subtitle_mode == SubtitleMode::BurnFirst
        && let Some(src) = source_path
    {
        let escaped = escape_subtitle_path(src);
        return Some(format!("subtitles=filename='{escaped}':si=0"));
    }
    None
}

/// Decode the first frame of a watermark image (PNG/WebP/JPG) into memory.
pub(super) fn decode_watermark_frame(path: &Path) -> Result<frame::Video> {
    let mut source = format::input(path)?;
    let stream = source
        .streams()
        .find(|s| s.parameters().medium() == media::Type::Video)
        .ok_or(av::Error::StreamNotFound)?;
    let index = stream.index();
    let time_base = stream.time_base();
    let mut ctx = codec::Context::from_parameters(stream.parameters())?.decoder();
    ctx.set_packet_time_base(time_base);
    let mut decoder = ctx.video()?;
    for (st, packet) in source.packets() {
        if st.index() != index {
            continue;
        }
        if decoder.send_packet(&packet).is_err() {
            continue;
        }
        let mut frame = frame::Video::empty();
        if ready(decoder.receive_frame(&mut frame))? {
            frame.set_pts(Some(0));
            return Ok(frame);
        }
    }
    let _ = decoder.send_eof();
    let mut frame = frame::Video::empty();
    if ready(decoder.receive_frame(&mut frame))? {
        frame.set_pts(Some(0));
        return Ok(frame);
    }
    Err(av::Error::Eof)
}

/// Holds a built filter graph along with any temporary helper files (e.g. generated ASS text watermarks)
/// that must outlive the filter graph.
pub(super) struct BuiltVideoGraph {
    pub graph: filter::Graph,
    pub _temps: Vec<tempfile::TempPath>,
}

/// Compute target output video dimensions honoring crop, rotation, optional target `AspectRatio`,
/// `max_width`/`max_height` bounds, and even-dimension constraints.
pub(super) fn compute_target_dimensions(
    eff_w: u32,
    eff_h: u32,
    opts: &TranscodeOptions,
    even_required: bool,
) -> (u32, u32) {
    let align = |n: f64| -> u32 {
        let n = n.round().max(1.0) as u32;
        if even_required {
            (n & !1).max(2)
        } else {
            n.max(1)
        }
    };
    let Some((ar_w, ar_h)) = opts.aspect_ratio.ratio() else {
        let ratio = (opts.max_height.unwrap_or(eff_h) as f64 / eff_h.max(1) as f64)
            .min(opts.max_width.unwrap_or(eff_w) as f64 / eff_w.max(1) as f64)
            .min(1.0);
        return (
            align(f64::from(eff_w) * ratio),
            align(f64::from(eff_h) * ratio),
        );
    };
    let ar_wf = f64::from(ar_w);
    let ar_hf = f64::from(ar_h);
    let (mut base_w, mut base_h) = match opts.aspect_fit_mode {
        AspectFitMode::CropCenter => {
            // Largest ar_w:ar_h box that fits inside eff_w x eff_h without upscaling.
            let scale = (f64::from(eff_w) / ar_wf).min(f64::from(eff_h) / ar_hf);
            (ar_wf * scale, ar_hf * scale)
        }
        AspectFitMode::PadBlur | AspectFitMode::PadBlack | AspectFitMode::PadWhite => {
            // Area-preserving canvas: 1920x1080 -> 9:16 yields exact 1080x1920.
            let area = f64::from(eff_w.max(2)) * f64::from(eff_h.max(2));
            let scale = (area / (ar_wf * ar_hf)).sqrt();
            (ar_wf * scale, ar_hf * scale)
        }
    };
    if let Some(mw) = opts.max_width
        && base_w > f64::from(mw)
    {
        let r = f64::from(mw) / base_w;
        base_w *= r;
        base_h *= r;
    }
    if let Some(mh) = opts.max_height
        && base_h > f64::from(mh)
    {
        let r = f64::from(mh) / base_h;
        base_w *= r;
        base_h *= r;
    }
    (align(base_w), align(base_h))
}

fn parse_ass_color(hex: &str, opacity: f32) -> String {
    let clean = hex.trim().trim_start_matches('#');
    let (r, g, b) = if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).unwrap_or(255);
        let g = u8::from_str_radix(&clean[2..4], 16).unwrap_or(255);
        let b = u8::from_str_radix(&clean[4..6], 16).unwrap_or(255);
        (r, g, b)
    } else {
        (255, 255, 255)
    };
    let alpha = ((1.0 - opacity.clamp(0.05, 1.0)) * 255.0).round() as u8;
    format!("&H{alpha:02X}{b:02X}{g:02X}{r:02X}")
}

fn build_text_watermark_ass(
    wm: &TextWatermark,
    out_w: u32,
    out_h: u32,
) -> Result<tempfile::TempPath> {
    let cleaned_font: String = wm
        .font_name
        .chars()
        .filter(|c| !matches!(c, ',' | '\r' | '\n' | '\0'))
        .collect();
    let font = if cleaned_font.trim().is_empty() {
        if cfg!(windows) {
            "Microsoft YaHei"
        } else {
            "Sans"
        }
    } else {
        cleaned_font.trim()
    };
    let font_size = wm.font_size.clamp(10, 240);
    let primary = parse_ass_color(&wm.color_hex, wm.opacity);
    let outline_alpha = ((1.0 - (wm.opacity.clamp(0.05, 1.0) * 0.85)) * 255.0).round() as u8;
    let outline_color = format!("&H{outline_alpha:02X}000000");
    let back_color = format!("&H{:02X}000000", outline_alpha.saturating_add(48));
    let outline_w = if wm.outline { 2 } else { 0 };
    let shadow_w = if wm.outline { 1 } else { 0 };
    let align = match wm.position {
        WatermarkPosition::BottomLeft => 1,
        WatermarkPosition::BottomRight => 3,
        WatermarkPosition::Center => 5,
        WatermarkPosition::TopLeft => 7,
        WatermarkPosition::TopRight => 9,
    };
    let margin = wm.margin_px.min(out_w.min(out_h) / 3);
    let escaped_text = wm
        .text
        .replace('\\', r"\\")
        .replace('{', r"\{")
        .replace('}', r"\}")
        .replace("\r\n", r"\N")
        .replace('\n', r"\N");

    let ass = format!(
        "\u{feff}[Script Info]\nScriptType: v4.00+\nPlayResX: {out_w}\nPlayResY: {out_h}\nScaledBorderAndShadow: yes\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Watermark,{font},{font_size},{primary},{primary},{outline_color},{back_color},0,0,0,0,100,100,0,0,1,{outline_w},{shadow_w},{align},{margin},{margin},{margin},1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:00.00,99:59:59.00,Watermark,,0,0,0,,{escaped_text}\n"
    );
    let mut tmp = tempfile::Builder::new()
        .prefix(".libff-twm-")
        .suffix(".ass")
        .tempfile()
        .map_err(|_| av::Error::Bug)?;
    tmp.write_all(ass.as_bytes()).map_err(|_| av::Error::Bug)?;
    tmp.flush().map_err(|_| av::Error::Bug)?;
    Ok(tmp.into_temp_path())
}

/// Build a composable video filter graph supporting arbitrary combinations of:
/// trim/deinterlace/crop/rotate/flip/fps, aspect-ratio adaptation (with PadBlur/PadBlack/PadWhite/CropCenter),
/// denoise/sharpen/deband/color EQ, localized blur/mosaic mask, subtitle burn-in, ASS text watermark,
/// PNG/WebP/JPG image watermark, speed/fade-in/fade-out, GIF palettegen/paletteuse, and output pixel format.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_full_video_graph(
    buffer_args: &str,
    prefix_filters: &[String],
    opts: &TranscodeOptions,
    source_path: Option<&Path>,
    cropped_w: u32,
    cropped_h: u32,
    out_w: u32,
    out_h: u32,
    coord_scale: (f64, f64),
    effective_fps: Option<u32>,
    post_timing_filters: &[String],
    gif_post: Option<&str>,
    final_format: &str,
) -> Result<BuiltVideoGraph> {
    let mut segments: Vec<String> = Vec::new();
    let mut cur = "[in]".to_owned();
    let mut step = 0usize;
    let mut temps: Vec<tempfile::TempPath> = Vec::new();

    let push_linear =
        |segments: &mut Vec<String>, step: &mut usize, cur: &mut String, filters_vec: &[String]| {
            if filters_vec.is_empty() {
                return;
            }
            *step += 1;
            let next = format!("[s{}]", *step);
            segments.push(format!("{cur}{}{next}", filters_vec.join(",")));
            *cur = next;
        };

    // 1. Pre-geometry linear chain (trim, deinterlace, crop, rotate, flip, fps).
    let mut pre = prefix_filters.to_vec();
    match opts.deinterlace {
        DeinterlaceMode::Off => {}
        DeinterlaceMode::Fast => pre.push("yadif=mode=0".to_owned()),
        DeinterlaceMode::Default => pre.push("bwdif=mode=0".to_owned()),
        DeinterlaceMode::Bob => pre.push("bwdif=mode=1".to_owned()),
    }
    if !opts.crop.is_empty() {
        pre.push(format!(
            "crop={cropped_w}:{cropped_h}:{}:{}",
            opts.crop.left, opts.crop.top
        ));
    }
    match opts.rotation {
        VideoRotation::None => {}
        VideoRotation::Rotate90 => pre.push("transpose=1".to_owned()),
        VideoRotation::Rotate180 => pre.push("transpose=1,transpose=1".to_owned()),
        VideoRotation::Rotate270 => pre.push("transpose=2".to_owned()),
    }
    if opts.flip_horizontal {
        pre.push("hflip".to_owned());
    }
    if opts.flip_vertical {
        pre.push("vflip".to_owned());
    }
    if let Some(fps) = effective_fps {
        pre.push(format!("fps={fps}"));
    }
    push_linear(&mut segments, &mut step, &mut cur, &pre);

    // 2. Scaling & optional aspect-ratio adaptation.
    if opts.aspect_ratio == AspectRatio::Original {
        push_linear(
            &mut segments,
            &mut step,
            &mut cur,
            &[format!("scale={out_w}:{out_h}")],
        );
    } else {
        match opts.aspect_fit_mode {
            AspectFitMode::CropCenter => {
                push_linear(
                    &mut segments,
                    &mut step,
                    &mut cur,
                    &[format!(
                        "scale={out_w}:{out_h}:force_original_aspect_ratio=increase,crop={out_w}:{out_h},setsar=1"
                    )],
                );
            }
            AspectFitMode::PadBlack => {
                push_linear(
                    &mut segments,
                    &mut step,
                    &mut cur,
                    &[format!(
                        "scale={out_w}:{out_h}:force_original_aspect_ratio=decrease,pad={out_w}:{out_h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1"
                    )],
                );
            }
            AspectFitMode::PadWhite => {
                push_linear(
                    &mut segments,
                    &mut step,
                    &mut cur,
                    &[format!(
                        "scale={out_w}:{out_h}:force_original_aspect_ratio=decrease,pad={out_w}:{out_h}:(ow-iw)/2:(oh-ih)/2:color=white,setsar=1"
                    )],
                );
            }
            AspectFitMode::PadBlur => {
                step += 1;
                let next = format!("[s{step}]");
                let bw = ((out_w / 18).clamp(8, 96) & !1).max(4);
                let bh = ((out_h / 18).clamp(8, 96) & !1).max(4);
                segments.push(format!(
                    "{cur}split[abg][afg];\
                     [abg]scale={out_w}:{out_h}:force_original_aspect_ratio=increase,crop={out_w}:{out_h},scale={bw}:{bh},scale={out_w}:{out_h}:flags=bicubic,eq=brightness=-0.06[ablur];\
                     [afg]scale={out_w}:{out_h}:force_original_aspect_ratio=decrease[amain];\
                     [ablur][amain]overlay=(W-w)/2:(H-h)/2,setsar=1{next}"
                ));
                cur = next;
            }
        }
    }

    // 3. Picture enhancement & color EQ.
    let mut color_chain = Vec::new();
    match opts.denoise {
        DenoiseMode::Off => {}
        DenoiseMode::Light => color_chain.push("hqdn3d=2:1.5:3:2.25".to_owned()),
        DenoiseMode::Medium => color_chain.push("hqdn3d=4:3:6:4.5".to_owned()),
        DenoiseMode::Strong => color_chain.push("hqdn3d=8:6:12:9".to_owned()),
    }
    match opts.sharpen {
        SharpenMode::Off => {}
        SharpenMode::Light => color_chain.push("unsharp=5:5:0.5:5:5:0.0".to_owned()),
        SharpenMode::Medium => color_chain.push("unsharp=5:5:1.0:5:5:0.0".to_owned()),
        SharpenMode::Strong => color_chain.push("unsharp=5:5:1.5:5:5:0.0".to_owned()),
        SharpenMode::Adaptive => color_chain.push("cas=0.45".to_owned()),
    }
    if opts.deband {
        color_chain.push("deband".to_owned());
    }
    if opts.colorspace_bt709 && filter::find("colorspace").is_some() {
        color_chain.push("colorspace=all=bt709:iall=bt2020:fast=1".to_owned());
    }
    let sat = if opts.grayscale { 0. } else { opts.saturation };
    let color_changed = opts.grayscale
        || (opts.brightness.is_finite() && opts.brightness.abs() > 0.005)
        || (opts.contrast.is_finite() && (opts.contrast - 1.).abs() > 0.005)
        || (sat.is_finite() && (sat - 1.).abs() > 0.005);
    if color_changed {
        color_chain.push(format!(
            "eq=brightness={:.3}:contrast={:.3}:saturation={:.3}",
            opts.brightness.clamp(-0.5, 0.5),
            opts.contrast.clamp(0.5, 2.0),
            sat.clamp(0.0, 2.0),
        ));
    }
    push_linear(&mut segments, &mut step, &mut cur, &color_chain);

    // 4. Optional localized blur / mosaic region (e.g. hide corner logo or sensitive text).
    if let Some(region) = opts.blur_region.filter(|r| r.is_active()) {
        let rx =
            ((f64::from(region.x) * coord_scale.0).round() as u32).min(out_w.saturating_sub(2));
        let ry =
            ((f64::from(region.y) * coord_scale.1).round() as u32).min(out_h.saturating_sub(2));
        let rw = ((f64::from(region.width) * coord_scale.0).round() as u32)
            .clamp(2, out_w.saturating_sub(rx).max(2));
        let rh = ((f64::from(region.height) * coord_scale.1).round() as u32)
            .clamp(2, out_h.saturating_sub(ry).max(2));
        let block = u32::from(region.strength.clamp(1, 10)) * 3;
        let sw = (rw / block).max(2);
        let sh = (rh / block).max(2);
        let flag = if region.mosaic { "neighbor" } else { "bicubic" };
        step += 1;
        let next = format!("[s{step}]");
        segments.push(format!(
            "{cur}split[bbase][broi];\
             [broi]crop={rw}:{rh}:{rx}:{ry},scale={sw}:{sh},scale={rw}:{rh}:flags={flag}[bmask];\
             [bbase][bmask]overlay={rx}:{ry}{next}"
        ));
        cur = next;
    }

    // 5. Subtitles & optional ASS text watermark (rendered before setpts so subtitle timestamps align).
    let mut overlay_text_filters = Vec::new();
    if let Some(sub_filter) = subtitle_burn_filter(opts, source_path) {
        overlay_text_filters.push(sub_filter);
    }
    if let Some(twm) = opts
        .text_watermark
        .as_ref()
        .filter(|w| !w.text.trim().is_empty())
    {
        let mut scaled_twm = twm.clone();
        let font_scale = coord_scale.1.clamp(0.1, 1.0);
        scaled_twm.font_size =
            ((f64::from(twm.font_size.max(12)) * font_scale).round() as u32).clamp(10, 240);
        scaled_twm.margin_px = ((f64::from(twm.margin_px) * font_scale).round() as u32).max(4);
        let ass_tmp = build_text_watermark_ass(&scaled_twm, out_w, out_h)?;
        let escaped = escape_subtitle_path(&ass_tmp);
        overlay_text_filters.push(format!("ass=filename='{escaped}'"));
        temps.push(ass_tmp);
    }
    push_linear(&mut segments, &mut step, &mut cur, &overlay_text_filters);

    // 6. Optional PNG/WebP/JPG image watermark overlay.
    let active_wm = opts
        .watermark
        .as_ref()
        .filter(|w| !w.image_path.as_os_str().is_empty());
    let wm_decoded = if let Some(wm) = active_wm {
        let wm_frame = decode_watermark_frame(&wm.image_path)?;
        let wm_fmt = wm_frame
            .format()
            .descriptor()
            .ok_or(av::Error::InvalidData)?
            .name();
        let wm_args = format!(
            "video_size={}x{}:pix_fmt={wm_fmt}:time_base=1/1:pixel_aspect=1/1",
            wm_frame.width(),
            wm_frame.height(),
        );
        let scale_pct = wm.scale_percent.clamp(5, 80) as f64 / 100.0;
        let wm_w = ((out_w as f64 * scale_pct).round() as u32).max(16);
        let wm_h = ((wm_w as f64 * wm_frame.height() as f64 / wm_frame.width().max(1) as f64)
            .round() as u32)
            .max(16);
        let opacity = wm.opacity.clamp(0.05, 1.0);
        let m = ((f64::from(wm.margin_px) * coord_scale.1.clamp(0.1, 1.0)).round() as u32).max(2);
        let pos = match wm.position {
            WatermarkPosition::TopLeft => format!("x={m}:y={m}"),
            WatermarkPosition::TopRight => format!("x=W-w-{m}:y={m}"),
            WatermarkPosition::BottomLeft => format!("x={m}:y=H-h-{m}"),
            WatermarkPosition::BottomRight => format!("x=W-w-{m}:y=H-h-{m}"),
            WatermarkPosition::Center => "x=(W-w)/2:y=(H-h)/2".to_owned(),
        };
        step += 1;
        let next = format!("[s{step}]");
        segments.push(format!(
            "[wm]format=rgba,colorchannelmixer=aa={opacity:.3},scale={wm_w}:{wm_h}[ov];\
             {cur}[ov]overlay={pos}:eof_action=repeat:shortest=0{next}"
        ));
        cur = next;
        Some((wm_frame, wm_args))
    } else {
        None
    };

    // 7. Post-timing filters (setpts, video fade-in/fade-out).
    push_linear(&mut segments, &mut step, &mut cur, post_timing_filters);

    // 8. Optional GIF palette generation & application.
    if let Some(gp) = gif_post {
        step += 1;
        let next = format!("[s{step}]");
        segments.push(format!("{cur}{gp}{next}"));
        cur = next;
    }

    // 9. Final pixel format into buffersink.
    segments.push(format!("{cur}format={final_format}[out]"));
    let spec = segments.join(";");

    let mut graph = if let Some((wm_frame, wm_args)) = wm_decoded {
        let mut g = filters_two_in(
            "buffer",
            buffer_args,
            "wm",
            "buffer",
            &wm_args,
            "buffersink",
            &spec,
        )?;
        g.get("wm").ok_or(av::Error::Bug)?.source().add(&wm_frame)?;
        let _ = g.get("wm").ok_or(av::Error::Bug)?.source().flush();
        g
    } else {
        filters("buffer", buffer_args, "buffersink", &spec)?
    };
    let _ = &mut graph;
    Ok(BuiltVideoGraph {
        graph,
        _temps: temps,
    })
}

/// Decompose playback speed (`0.25..=4.0`) into valid FFmpeg `atempo` (`0.5..=2.0`) stages.
pub(super) fn push_atempo_filters(chain: &mut Vec<String>, speed: f64) {
    if !speed.is_finite() || (speed - 1.0).abs() <= 0.005 {
        return;
    }
    let mut rem = speed.clamp(0.25, 4.0);
    while rem > 2.0 + 1e-6 {
        chain.push("atempo=2.0".to_owned());
        rem /= 2.0;
    }
    while rem < 0.5 - 1e-6 {
        chain.push("atempo=0.5".to_owned());
        rem /= 0.5;
    }
    if (rem - 1.0).abs() > 0.005 {
        chain.push(format!("atempo={rem:.4}"));
    }
}

/// Push shared audio processing filters (`atempo`, `silenceremove`, `pan` vocal removal,
/// `acompressor`, `afade`, `volume`, `loudnorm`, and A/V sync delay offset).
pub(super) fn push_audio_effects(
    chain: &mut Vec<String>,
    opts: &TranscodeOptions,
    expected_duration: f64,
) {
    push_atempo_filters(chain, opts.speed);
    if opts.audio_highpass_hz >= 20 && opts.audio_highpass_hz <= 2000 {
        chain.push(format!("highpass=f={}", opts.audio_highpass_hz));
    }
    if opts.audio_remove_vocals {
        chain.push("pan=stereo|c0=c0-c1|c1=c1-c0".to_owned());
    }
    if opts.audio_trim_silence {
        let thresh = opts.audio_silence_threshold_db.clamp(-80.0, -5.0);
        chain.push(format!(
            "silenceremove=start_periods=1:start_duration=0.1:start_threshold={thresh:.1}dB:stop_periods=-1:stop_duration=0.5:stop_threshold={thresh:.1}dB"
        ));
    }
    let effective_dur = if opts.speed.is_finite() && opts.speed > 0.1 {
        expected_duration / opts.speed.clamp(0.25, 4.0)
    } else {
        expected_duration
    };
    if opts.audio_fade_in_seconds.is_finite() && opts.audio_fade_in_seconds > 0.01 {
        chain.push(format!(
            "afade=t=in:st=0:d={:.3}",
            opts.audio_fade_in_seconds
        ));
    }
    if opts.audio_fade_out_seconds.is_finite()
        && opts.audio_fade_out_seconds > 0.01
        && effective_dur > opts.audio_fade_out_seconds + 0.05
    {
        let start = (effective_dur - opts.audio_fade_out_seconds).max(0.0);
        chain.push(format!(
            "afade=t=out:st={start:.3}:d={:.3}",
            opts.audio_fade_out_seconds
        ));
    }
    if opts.audio_compress {
        chain.push("acompressor=threshold=-20dB:ratio=4:attack=5:release=100:makeup=2".to_owned());
    }
    if opts.audio_gain_db.is_finite() && opts.audio_gain_db.abs() > 0.05 {
        chain.push(format!("volume={:.2}dB", opts.audio_gain_db));
    }
    if opts.audio_normalize {
        chain.push("loudnorm=I=-16:TP=-1.5:LRA=11".to_owned());
    }
    if opts.audio_delay_ms != 0 {
        let delay_sec = f64::from(opts.audio_delay_ms.clamp(-10_000, 10_000)) / 1000.0;
        if delay_sec > 0.001 {
            chain.push(format!("asetpts=PTS+({delay_sec:.3})/TB"));
        } else if delay_sec < -0.001 {
            let cut = -delay_sec;
            chain.push(format!("atrim=start={cut:.3},asetpts=PTS-STARTPTS"));
        }
    }
}

fn trim_range_only(opts: &TranscodeOptions, origin: f64) -> String {
    let start = origin + opts.trim_start_seconds;
    let end = opts
        .trim_end_seconds
        .map(|end| format!(":end={}", origin + end))
        .unwrap_or_default();
    format!("trim=start={start}{end}")
}

fn trim(opts: &TranscodeOptions, audio: bool, origin: f64) -> String {
    let start = origin + opts.trim_start_seconds;
    let end = opts
        .trim_end_seconds
        .map(|end| format!(":end={}", origin + end))
        .unwrap_or_default();
    let prefix = if audio { "a" } else { "" };
    format!("{prefix}trim=start={start}{end},{prefix}setpts=PTS-({start})/TB")
}

fn software_video_encoder_name(opts: &TranscodeOptions) -> &'static str {
    match opts.output_format {
        OutputFormat::Jpeg => "mjpeg",
        OutputFormat::Png => "png",
        OutputFormat::Webp => "libwebp",
        OutputFormat::Gif => "gif",
        OutputFormat::Webm => "libvpx-vp9",
        _ => match opts.video_codec {
            VideoEncoder::H264 => "libx264",
            VideoEncoder::H265 => "libx265",
            VideoEncoder::Vp9 => "libvpx-vp9",
            VideoEncoder::Av1 => "libaom-av1",
        },
    }
}

fn video_encoder_candidates(
    opts: &TranscodeOptions,
    single_image: bool,
    gif: bool,
    pass: Option<(u8, &str)>,
) -> Vec<&'static str> {
    let sw = software_video_encoder_name(opts);
    if single_image
        || gif
        || opts.output_format == OutputFormat::Webm
        || opts.video_codec == VideoEncoder::Vp9
        || pass.is_some()
        || opts.ten_bit
    {
        return vec![sw];
    }
    let nvenc = match opts.video_codec {
        VideoEncoder::H264 => Some("h264_nvenc"),
        VideoEncoder::H265 => Some("hevc_nvenc"),
        VideoEncoder::Av1 => Some("av1_nvenc"),
        VideoEncoder::Vp9 => None,
    };
    let amf = match opts.video_codec {
        VideoEncoder::H264 => Some("h264_amf"),
        VideoEncoder::H265 => Some("hevc_amf"),
        VideoEncoder::Av1 => Some("av1_amf"),
        VideoEncoder::Vp9 => None,
    };
    let mf = match opts.video_codec {
        VideoEncoder::H264 => Some("h264_mf"),
        VideoEncoder::H265 => Some("hevc_mf"),
        VideoEncoder::Vp9 | VideoEncoder::Av1 => None,
    };
    let vt = match opts.video_codec {
        VideoEncoder::H264 => Some("h264_videotoolbox"),
        VideoEncoder::H265 => Some("hevc_videotoolbox"),
        VideoEncoder::Vp9 | VideoEncoder::Av1 => None,
    };
    let mut list = Vec::new();
    match opts.hardware_acceleration {
        HardwareAcceleration::Software => {
            list.push(sw);
        }
        HardwareAcceleration::Nvenc => {
            if let Some(name) = nvenc {
                list.push(name);
            }
            list.push(sw);
        }
        HardwareAcceleration::Amf => {
            if let Some(name) = amf {
                list.push(name);
            }
            list.push(sw);
        }
        HardwareAcceleration::MediaFoundation => {
            if let Some(name) = mf {
                list.push(name);
            }
            list.push(sw);
        }
        HardwareAcceleration::VideoToolbox => {
            if let Some(name) = vt {
                list.push(name);
            }
            list.push(sw);
        }
        HardwareAcceleration::Auto
        | HardwareAcceleration::D3d11va
        | HardwareAcceleration::Dxva2
        | HardwareAcceleration::Vaapi => {
            for name in [vt, nvenc, amf, mf].into_iter().flatten() {
                if av::encoder::find_by_name(name).is_some() {
                    list.push(name);
                }
            }
            list.push(sw);
        }
    }
    list
}

fn is_hardware_encoder(name: &str) -> bool {
    name.ends_with("_nvenc")
        || name.ends_with("_amf")
        || name.ends_with("_mf")
        || name.ends_with("_videotoolbox")
}

fn select_pixel_format(
    name: &str,
    codec: av::Codec,
    opts: &TranscodeOptions,
) -> (format::Pixel, &'static str) {
    match opts.output_format {
        OutputFormat::Jpeg => (format::Pixel::YUVJ420P, "yuvj420p"),
        OutputFormat::Png => (format::Pixel::RGBA, "rgba"),
        OutputFormat::Gif => (format::Pixel::PAL8, "pal8"),
        OutputFormat::Webp => (format::Pixel::BGRA, "bgra"),
        OutputFormat::Webm if opts.alpha_split.outputs_true_alpha() => {
            (format::Pixel::YUVA420P, "yuva420p")
        }
        _ if is_hardware_encoder(name) => (format::Pixel::NV12, "nv12"),
        _ => {
            if opts.ten_bit
                && let Ok(video) = codec.video()
                && video
                    .formats()
                    .is_some_and(|mut fmts| fmts.any(|f| f == format::Pixel::YUV420P10LE))
            {
                return (format::Pixel::YUV420P10LE, "yuv420p10le");
            }
            (format::Pixel::YUV420P, "yuv420p")
        }
    }
}

fn nvenc_preset(preset: &str) -> &'static str {
    match preset {
        "ultrafast" | "superfast" => "p1",
        "veryfast" => "p2",
        "faster" => "p3",
        "fast" => "p4",
        "medium" => "p5",
        "slow" => "p6",
        "slower" | "veryslow" => "p7",
        _ => "p5",
    }
}

fn amf_quality(preset: &str) -> &'static str {
    match preset {
        "ultrafast" | "superfast" | "veryfast" | "faster" | "fast" => "speed",
        "slow" | "slower" | "veryslow" => "quality",
        _ => "balanced",
    }
}

fn vpx_cpu_used(preset: &str) -> &'static str {
    match preset {
        "ultrafast" | "superfast" | "veryfast" => "5",
        "faster" | "fast" => "4",
        "medium" => "2",
        "slow" => "1",
        "slower" | "veryslow" => "0",
        _ => "2",
    }
}

fn aom_cpu_used(preset: &str) -> &'static str {
    match preset {
        "ultrafast" | "superfast" | "veryfast" => "8",
        "faster" | "fast" => "7",
        "medium" => "6",
        "slow" => "4",
        "slower" | "veryslow" => "3",
        _ => "6",
    }
}

fn apply_extra_options(dict: &mut av::Dictionary, extra: &str) {
    for pair in extra.split([':', ',']) {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        if let Some((key, value)) = pair.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if !key.is_empty() && !value.is_empty() {
                dict.set(key, value);
            }
        }
    }
}

fn audio_encoder_name(opts: &TranscodeOptions) -> &'static str {
    let pcm_name = match opts.audio_bit_depth {
        crate::config::AudioBitDepth::Bit24 => "pcm_s24le",
        crate::config::AudioBitDepth::Float32 => "pcm_f32le",
        _ => "pcm_s16le",
    };
    match opts.audio_codec {
        AudioCodecChoice::Auto => match opts.output_format {
            OutputFormat::Mp3 => "libmp3lame",
            OutputFormat::Ogg => "libvorbis",
            OutputFormat::Wav => pcm_name,
            OutputFormat::Flac => "flac",
            OutputFormat::Webm | OutputFormat::Opus => "libopus",
            _ => "aac",
        },
        AudioCodecChoice::Aac => "aac",
        AudioCodecChoice::Opus => "libopus",
        AudioCodecChoice::Mp3 => "libmp3lame",
        AudioCodecChoice::Ac3 => "ac3",
        AudioCodecChoice::Eac3 => "eac3",
        AudioCodecChoice::Flac => "flac",
        AudioCodecChoice::Vorbis => "libvorbis",
        AudioCodecChoice::Pcm => pcm_name,
    }
}

struct VideoPostProcessor {
    alpha_split: crate::pro_pipeline::AlphaSplitMode,
    hdr_tonemap: crate::cinema_audio::HdrToneMap,
    builtin_look: crate::cinema_audio::BuiltinLook,
    lut: Option<crate::cinema_audio::CubeLut3D>,
    lut_intensity: f32,
    out_w: u32,
    out_h: u32,
    target_pixel: format::Pixel,
    scaler: Option<av::software::scaling::Context>,
}

impl VideoPostProcessor {
    fn new(
        opts: &TranscodeOptions,
        out_w: u32,
        out_h: u32,
        target_pixel: format::Pixel,
    ) -> Result<Self> {
        let lut = match opts.lut_path.as_deref() {
            Some(p) if !p.as_os_str().is_empty() => Some(
                crate::cinema_audio::CubeLut3D::from_file(p).map_err(|_| av::Error::InvalidData)?,
            ),
            _ => None,
        };
        let scaler = if target_pixel == format::Pixel::RGBA {
            None
        } else {
            Some(av::software::scaling::Context::get(
                format::Pixel::RGBA,
                out_w,
                out_h,
                target_pixel,
                out_w,
                out_h,
                av::software::scaling::Flags::BILINEAR,
            )?)
        };
        Ok(Self {
            alpha_split: opts.alpha_split,
            hdr_tonemap: opts.hdr_tonemap,
            builtin_look: opts.builtin_look,
            lut,
            lut_intensity: opts.lut_intensity,
            out_w,
            out_h,
            target_pixel,
            scaler,
        })
    }

    fn process(&mut self, input: &frame::Video) -> Result<frame::Video> {
        let in_w = input.width() as usize;
        let in_h = input.height() as usize;
        let in_stride = input.stride(0);
        let in_data = input.data(0);
        let in_row_bytes = in_w * 4;
        let mut rgba = vec![0u8; in_row_bytes * in_h];
        for y in 0..in_h {
            let s = y * in_stride;
            let d = y * in_row_bytes;
            if s + in_row_bytes <= in_data.len() {
                rgba[d..d + in_row_bytes].copy_from_slice(&in_data[s..s + in_row_bytes]);
            }
        }
        crate::cinema_audio::apply_color_grade_rgba(
            &mut rgba,
            self.hdr_tonemap,
            self.builtin_look,
            self.lut.as_ref(),
            self.lut_intensity,
        );
        let (out_rgba, tr_w, tr_h) = if self.alpha_split.requires_rgba_transform() {
            crate::pro_pipeline::transform_alpha_split_rgba(
                &rgba,
                input.width(),
                input.height(),
                self.alpha_split,
            )
        } else {
            (rgba, input.width(), input.height())
        };
        let mut rgba_frame = frame::Video::new(format::Pixel::RGBA, self.out_w, self.out_h);
        let out_stride = rgba_frame.stride(0);
        let copy_w = (tr_w.min(self.out_w) as usize) * 4;
        let copy_h = tr_h.min(self.out_h) as usize;
        let tr_row_bytes = (tr_w as usize) * 4;
        let dst_data = rgba_frame.data_mut(0);
        for y in 0..copy_h {
            let s = y * tr_row_bytes;
            let d = y * out_stride;
            if s + copy_w <= out_rgba.len() && d + copy_w <= dst_data.len() {
                dst_data[d..d + copy_w].copy_from_slice(&out_rgba[s..s + copy_w]);
            }
        }
        if let Some(scaler) = self.scaler.as_mut() {
            let mut converted = frame::Video::new(self.target_pixel, self.out_w, self.out_h);
            scaler.run(&rgba_frame, &mut converted)?;
            converted.set_pts(input.pts());
            Ok(converted)
        } else {
            rgba_frame.set_pts(input.pts());
            Ok(rgba_frame)
        }
    }
}

pub(super) struct Encoder {
    decoder: av::decoder::Opened,
    graph: filter::Graph,
    _temps: Vec<tempfile::TempPath>,
    encoder: av::encoder::Encoder,
    post_processor: Option<VideoPostProcessor>,
    pub output: usize,
    is_audio: bool,
    single_image: bool,
    pub finished: bool,
    time_base: Rational,
}

impl Encoder {
    pub fn audio(
        input: &format::stream::Stream,
        output: &mut format::context::Output,
        opts: &TranscodeOptions,
        origin: f64,
        expected_duration: f64,
    ) -> Result<Self> {
        let mut ctx = codec::Context::from_parameters(input.parameters())?.decoder();
        ctx.set_packet_time_base(input.time_base());
        let decoder = ctx.audio()?;
        let name = audio_encoder_name(opts);
        let codec = av::encoder::find_by_name(name)
            .ok_or(av::Error::EncoderNotFound)?
            .audio()?;
        let mut encoder = codec::Context::new_with_codec(*codec).encoder().audio()?;
        let mut layout = decoder.channel_layout();
        if layout.bits() == 0 {
            layout = av::ChannelLayout::default(decoder.channels().into());
        }
        let requested_layout = match opts.audio_mixdown {
            AudioMixdown::Original => layout,
            AudioMixdown::Mono => av::ChannelLayout::MONO,
            AudioMixdown::Stereo => av::ChannelLayout::STEREO,
            AudioMixdown::Surround51 => av::ChannelLayout::_5POINT1,
        };
        let out_layout = codec
            .channel_layouts()
            .map(|ls| ls.best(requested_layout.channels()))
            .unwrap_or(requested_layout);
        let target_rate = opts
            .audio_sample_rate
            .filter(|&r| r > 0)
            .unwrap_or_else(|| decoder.rate()) as i32;
        let rate = codec
            .rates()
            .and_then(|rs| rs.min_by_key(|r| r.abs_diff(target_rate)))
            .unwrap_or(target_rate);
        let fmt = if name == "flac" && opts.audio_bit_depth == crate::config::AudioBitDepth::Bit24 {
            codec
                .formats()
                .and_then(|mut fs| fs.find(|f| matches!(f, format::Sample::I32(_))))
                .or_else(|| codec.formats().and_then(|mut fs| fs.next()))
                .ok_or(av::Error::InvalidData)?
        } else {
            codec
                .formats()
                .and_then(|mut fs| fs.next())
                .ok_or(av::Error::InvalidData)?
        };
        encoder.set_rate(rate);
        encoder.set_format(fmt);
        encoder.set_channel_layout(out_layout);
        encoder.set_time_base((1, rate));
        if !matches!(name, "pcm_s16le" | "pcm_s24le" | "pcm_f32le" | "flac") {
            encoder.set_bit_rate(opts.audio_bitrate_kbps as usize * 1000);
        }
        if output
            .format()
            .flags()
            .contains(format::Flags::GLOBAL_HEADER)
        {
            encoder.set_flags(codec::Flags::GLOBAL_HEADER);
        }
        let encoder = encoder.open_as(codec)?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base((1, rate));
        let args = format!(
            "time_base={}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            input.time_base(),
            decoder.rate(),
            decoder.format().name(),
            layout.bits()
        );
        let mut chain_parts = vec![trim(opts, true, origin)];
        push_audio_effects(&mut chain_parts, opts, expected_duration);
        chain_parts.push(format!(
            "aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}",
            fmt.name(),
            rate,
            out_layout.bits()
        ));
        let chain = chain_parts.join(",");
        let mut graph = filters("abuffer", &args, "abuffersink", &chain)?;
        if encoder.frame_size() > 0 {
            graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .set_frame_size(encoder.frame_size());
        }
        Ok(Self {
            decoder: decoder.0,
            graph,
            _temps: Vec::new(),
            encoder: encoder.0.0,
            post_processor: None,
            output: stream.index(),
            is_audio: true,
            single_image: false,
            finished: false,
            time_base: Rational(1, rate),
        })
    }

    pub fn audio_external(
        input: &format::stream::Stream,
        output: &mut format::context::Output,
        opts: &TranscodeOptions,
        origin: f64,
        volume_db: f32,
        max_duration: Option<f64>,
    ) -> Result<Self> {
        let mut ctx = codec::Context::from_parameters(input.parameters())?.decoder();
        ctx.set_packet_time_base(input.time_base());
        let decoder = ctx.audio()?;
        let name = audio_encoder_name(opts);
        let codec = av::encoder::find_by_name(name)
            .ok_or(av::Error::EncoderNotFound)?
            .audio()?;
        let mut encoder = codec::Context::new_with_codec(*codec).encoder().audio()?;
        let mut layout = decoder.channel_layout();
        if layout.bits() == 0 {
            layout = av::ChannelLayout::default(decoder.channels().into());
        }
        let requested_layout = match opts.audio_mixdown {
            AudioMixdown::Original => layout,
            AudioMixdown::Mono => av::ChannelLayout::MONO,
            AudioMixdown::Stereo => av::ChannelLayout::STEREO,
            AudioMixdown::Surround51 => av::ChannelLayout::_5POINT1,
        };
        let out_layout = codec
            .channel_layouts()
            .map(|ls| ls.best(requested_layout.channels()))
            .unwrap_or(requested_layout);
        let target_rate = opts
            .audio_sample_rate
            .filter(|&r| r > 0)
            .unwrap_or_else(|| decoder.rate()) as i32;
        let rate = codec
            .rates()
            .and_then(|rs| rs.min_by_key(|r| r.abs_diff(target_rate)))
            .unwrap_or(target_rate);
        let fmt = if name == "flac" && opts.audio_bit_depth == crate::config::AudioBitDepth::Bit24 {
            codec
                .formats()
                .and_then(|mut fs| fs.find(|f| matches!(f, format::Sample::I32(_))))
                .or_else(|| codec.formats().and_then(|mut fs| fs.next()))
                .ok_or(av::Error::InvalidData)?
        } else {
            codec
                .formats()
                .and_then(|mut fs| fs.next())
                .ok_or(av::Error::InvalidData)?
        };
        encoder.set_rate(rate);
        encoder.set_format(fmt);
        encoder.set_channel_layout(out_layout);
        encoder.set_time_base((1, rate));
        if !matches!(name, "pcm_s16le" | "pcm_s24le" | "pcm_f32le" | "flac") {
            encoder.set_bit_rate(opts.audio_bitrate_kbps as usize * 1000);
        }
        if output
            .format()
            .flags()
            .contains(format::Flags::GLOBAL_HEADER)
        {
            encoder.set_flags(codec::Flags::GLOBAL_HEADER);
        }
        let encoder = encoder.open_as(codec)?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base((1, rate));
        let args = format!(
            "time_base={}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            input.time_base(),
            decoder.rate(),
            decoder.format().name(),
            layout.bits()
        );
        let mut chain_parts = vec![format!("asetpts=PTS-({origin})/TB")];
        if let Some(dur) = max_duration.filter(|&d| d > 0.05) {
            chain_parts.push(format!("atrim=start=0:end={dur},asetpts=PTS-STARTPTS"));
        }
        if volume_db.is_finite() && volume_db.abs() > 0.05 {
            chain_parts.push(format!("volume={:.2}dB", volume_db.clamp(-40.0, 20.0)));
        }
        push_audio_effects(&mut chain_parts, opts, max_duration.unwrap_or(0.));
        chain_parts.push(format!(
            "aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}",
            fmt.name(),
            rate,
            out_layout.bits()
        ));
        let chain = chain_parts.join(",");
        let mut graph = filters("abuffer", &args, "abuffersink", &chain)?;
        if encoder.frame_size() > 0 {
            graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .set_frame_size(encoder.frame_size());
        }
        Ok(Self {
            decoder: decoder.0,
            graph,
            _temps: Vec::new(),
            encoder: encoder.0.0,
            post_processor: None,
            output: stream.index(),
            is_audio: true,
            single_image: false,
            finished: false,
            time_base: Rational(1, rate),
        })
    }

    pub fn reset_decoder_for_loop(&mut self) {
        self.decoder.flush();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn video(
        input: &format::stream::Stream,
        source_path: &Path,
        output: &mut format::context::Output,
        opts: &TranscodeOptions,
        origin: f64,
        expected_duration: f64,
        pass: Option<(u8, &str)>,
        encoder_threads: usize,
    ) -> Result<Self> {
        let mut ctx = codec::Context::from_parameters(input.parameters())?.decoder();
        ctx.set_packet_time_base(input.time_base());
        let decoder = ctx.video()?;
        let single_image = matches!(
            opts.output_format,
            OutputFormat::Jpeg | OutputFormat::Png | OutputFormat::Webp
        );
        let gif = opts.output_format == OutputFormat::Gif;

        // Validate crop margins and compute effective source dimensions after crop + rotation.
        let crop = opts.crop;
        let cropped_w = decoder.width().saturating_sub(crop.left + crop.right);
        let cropped_h = decoder.height().saturating_sub(crop.top + crop.bottom);
        if cropped_w < 2 || cropped_h < 2 {
            return Err(av::Error::InvalidData);
        }
        let (eff_w, eff_h) = match opts.rotation {
            VideoRotation::Rotate90 | VideoRotation::Rotate270 => (cropped_h, cropped_w),
            VideoRotation::None | VideoRotation::Rotate180 => (cropped_w, cropped_h),
        };
        let (width, height) = compute_target_dimensions(eff_w, eff_h, opts, !(single_image || gif));
        let src_fmt = decoder
            .format()
            .descriptor()
            .ok_or(av::Error::InvalidData)?
            .name();
        let src_rate = input.avg_frame_rate();
        let src_rate = if src_rate.0 > 0 && src_rate.1 > 0 {
            src_rate
        } else {
            input.rate()
        };
        let src_fps = if src_rate.0 > 0 && src_rate.1 > 0 {
            Some(src_rate.0 as f64 / src_rate.1 as f64)
        } else {
            None
        };
        let effective_fps = opts
            .frame_rate
            .filter(|&target| match opts.frame_rate_mode {
                FrameRateMode::Constant => true,
                FrameRateMode::Peak => src_fps.is_none_or(|src| src > f64::from(target) + 0.05),
            })
            .or_else(|| {
                if opts.vfr_to_cfr && !single_image && !gif {
                    let approx = src_fps.unwrap_or(30.0);
                    let snapped = [24u32, 25, 30, 50, 60, 120]
                        .into_iter()
                        .min_by(|a, b| {
                            (f64::from(*a) - approx)
                                .abs()
                                .total_cmp(&(f64::from(*b) - approx).abs())
                        })
                        .unwrap_or(30);
                    Some(snapped)
                } else {
                    None
                }
            });
        let sar = decoder.aspect_ratio();
        let sar = if sar.0 > 0 && sar.1 > 0 {
            sar
        } else {
            Rational(1, 1)
        };
        let args = format!(
            "video_size={}x{}:pix_fmt={src_fmt}:time_base={}:pixel_aspect={sar}",
            decoder.width(),
            decoder.height(),
            input.time_base()
        );
        let prefix_filters = vec![trim_range_only(opts, origin)];
        let start = origin + opts.trim_start_seconds;
        let speed = if opts.speed.is_finite() && (opts.speed - 1.0).abs() > 0.005 {
            opts.speed.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let mut post_timing = Vec::new();
        if (speed - 1.0).abs() > 0.005 {
            post_timing.push(format!("setpts=(PTS-({start})/TB)/{speed:.6}"));
        } else {
            post_timing.push(format!("setpts=PTS-({start})/TB"));
        }
        let effective_dur = expected_duration / speed;
        if !single_image
            && opts.video_fade_in_seconds.is_finite()
            && opts.video_fade_in_seconds > 0.01
        {
            post_timing.push(format!(
                "fade=t=in:st=0:d={:.3}",
                opts.video_fade_in_seconds
            ));
        }
        if !single_image
            && opts.video_fade_out_seconds.is_finite()
            && opts.video_fade_out_seconds > 0.01
            && effective_dur > opts.video_fade_out_seconds + 0.05
        {
            let fade_start = (effective_dur - opts.video_fade_out_seconds).max(0.0);
            post_timing.push(format!(
                "fade=t=out:st={fade_start:.3}:d={:.3}",
                opts.video_fade_out_seconds
            ));
        }
        let gif_post = if gif {
            let colors = opts.gif_max_colors.clamp(16, 256);
            match opts.gif_palette {
                GifPaletteMode::Diff => Some(format!(
                    "split[a][b];[a]palettegen=max_colors={colors}:stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle"
                )),
                GifPaletteMode::Full => Some(format!(
                    "split[a][b];[a]palettegen=max_colors={colors}:stats_mode=full[p];[b][p]paletteuse=dither=sierra2_4a"
                )),
                GifPaletteMode::Single => Some(format!(
                    "split[a][b];[a]palettegen=max_colors={colors}:stats_mode=single[p];[b][p]paletteuse=new=1"
                )),
            }
        } else {
            None
        };
        let out_rate = effective_fps
            .map(|f| Rational(f as i32, 1))
            .unwrap_or(src_rate);

        let has_color_grade = opts.hdr_tonemap.is_active()
            || opts.builtin_look.is_active()
            || opts
                .lut_path
                .as_deref()
                .is_some_and(|p| !p.as_os_str().is_empty());
        let needs_rgba_post =
            !gif && (opts.alpha_split.requires_rgba_transform() || has_color_grade);
        let (enc_width, enc_height) = if !gif && opts.alpha_split.requires_rgba_transform() {
            opts.alpha_split.output_dimensions(width, height)
        } else {
            (width, height)
        };
        let candidates = video_encoder_candidates(opts, single_image, gif, pass);
        let mut last_error = av::Error::EncoderNotFound;
        let mut opened: Option<(
            av::Codec,
            BuiltVideoGraph,
            av::encoder::Video,
            Rational,
            Option<VideoPostProcessor>,
        )> = None;

        for name in candidates {
            let Some(codec) = av::encoder::find_by_name(name) else {
                last_error = av::Error::EncoderNotFound;
                continue;
            };
            let (pixel, pixel_name) = select_pixel_format(name, codec, opts);
            let graph_pixel_name = if needs_rgba_post { "rgba" } else { pixel_name };
            let mut built = build_full_video_graph(
                &args,
                &prefix_filters,
                opts,
                Some(source_path),
                cropped_w,
                cropped_h,
                width,
                height,
                (1.0, 1.0),
                effective_fps,
                &post_timing,
                gif_post.as_deref(),
                graph_pixel_name,
            )?;
            let time_base = built
                .graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .time_base();
            let mut encoder = codec::Context::new_with_codec(codec).encoder().video()?;
            if !is_hardware_encoder(name) {
                encoder.set_threading(codec::threading::Config::count(encoder_threads));
            }
            encoder.set_format(pixel);
            encoder.set_width(enc_width);
            encoder.set_height(enc_height);
            encoder.set_aspect_ratio(if opts.aspect_ratio == AspectRatio::Original {
                sar
            } else {
                Rational(1, 1)
            });
            if out_rate.0 > 0 && out_rate.1 > 0 {
                encoder.set_frame_rate(Some(out_rate));
            }
            encoder.set_time_base(time_base);
            let global_header = output
                .format()
                .flags()
                .contains(format::Flags::GLOBAL_HEADER);
            if global_header {
                encoder.set_flags(codec::Flags::GLOBAL_HEADER);
            }
            let mut dict = av::Dictionary::new();
            match opts.output_format {
                OutputFormat::Jpeg => {
                    let q = 2 + i32::from(100u8.saturating_sub(opts.crf)) * 29 / 100;
                    encoder.set_qmin(q);
                    encoder.set_qmax(q);
                }
                OutputFormat::Png => encoder.set_compression(Some(opts.png_level.into())),
                OutputFormat::Webp => {
                    if opts.webp_lossless {
                        dict.set("lossless", "1");
                    } else {
                        dict.set("quality", &opts.crf.to_string());
                    }
                }
                OutputFormat::Gif => {}
                _ => {
                    if name.ends_with("_nvenc") {
                        dict.set("preset", nvenc_preset(&opts.preset));
                        if let Some(rate) = opts.video_bitrate_kbps {
                            encoder.set_bit_rate(rate as usize * 1000);
                        } else {
                            encoder.set_bit_rate(0);
                            dict.set("rc", "vbr");
                            dict.set("cq", &opts.crf.to_string());
                        }
                        if let Some(profile) = opts.profile.as_deref().filter(|s| !s.is_empty()) {
                            dict.set("profile", profile);
                        }
                    } else if name.ends_with("_amf") {
                        dict.set("quality", amf_quality(&opts.preset));
                        if let Some(rate) = opts.video_bitrate_kbps {
                            encoder.set_bit_rate(rate as usize * 1000);
                        } else {
                            let qp = opts.crf.clamp(1, 51).to_string();
                            dict.set("rc", "cqp");
                            dict.set("qp_i", &qp);
                            dict.set("qp_p", &qp);
                            dict.set("qp_b", &qp);
                        }
                    } else if name.ends_with("_mf") {
                        if let Some(rate) = opts.video_bitrate_kbps {
                            encoder.set_bit_rate(rate as usize * 1000);
                        } else {
                            let quality = (100u32.saturating_sub(u32::from(opts.crf) * 2))
                                .clamp(10, 100)
                                .to_string();
                            dict.set("rate_control", "quality");
                            dict.set("quality", &quality);
                        }
                    } else {
                        if matches!(name, "libx264" | "libx265") {
                            dict.set("preset", &opts.preset);
                            if let Some(tune) = opts.tune.as_deref().filter(|s| !s.is_empty()) {
                                dict.set("tune", tune);
                            }
                            if let Some(profile) = opts.profile.as_deref().filter(|s| !s.is_empty())
                            {
                                dict.set("profile", profile);
                            }
                        } else if name == "libvpx-vp9" {
                            dict.set("cpu-used", vpx_cpu_used(&opts.preset));
                            dict.set("row-mt", "1");
                        } else if name == "libaom-av1" {
                            dict.set("cpu-used", aom_cpu_used(&opts.preset));
                            dict.set("row-mt", "1");
                        }
                        if let Some(rate) = opts.video_bitrate_kbps {
                            encoder.set_bit_rate(rate as usize * 1000);
                        } else {
                            encoder.set_bit_rate(0);
                            dict.set("crf", &opts.crf.to_string());
                        }
                        if let Some((pass_num, log)) = pass {
                            encoder.set_flags(
                                (if global_header {
                                    codec::Flags::GLOBAL_HEADER
                                } else {
                                    codec::Flags::empty()
                                }) | if pass_num == 1 {
                                    codec::Flags::PASS1
                                } else {
                                    codec::Flags::PASS2
                                },
                            );
                            let key = match (name, pass_num) {
                                ("libvpx-vp9", 1) => "libff-stats-file",
                                ("libvpx-vp9", _) => "libff-stats-in",
                                _ => "stats",
                            };
                            dict.set(key, log);
                        }
                    }
                    apply_extra_options(&mut dict, &opts.extra_encoder_options);
                }
            }
            match encoder.open_with(dict) {
                Ok(opened_enc) => {
                    let post = if needs_rgba_post {
                        Some(VideoPostProcessor::new(opts, enc_width, enc_height, pixel)?)
                    } else {
                        None
                    };
                    opened = Some((codec, built, opened_enc, time_base, post));
                    break;
                }
                Err(err) => {
                    last_error = err;
                }
            }
        }

        let (codec, built, encoder, time_base, post_processor) = opened.ok_or(last_error)?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        if out_rate.0 > 0 && out_rate.1 > 0 {
            stream.set_rate(out_rate);
            stream.set_avg_frame_rate(out_rate);
        }
        Ok(Self {
            decoder: decoder.0,
            graph: built.graph,
            _temps: built._temps,
            encoder: encoder.0.0,
            post_processor,
            output: stream.index(),
            is_audio: false,
            single_image,
            finished: false,
            time_base,
        })
    }

    pub fn process(
        &mut self,
        packet: Option<&Packet>,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        if let Some(packet) = packet {
            self.decoder.send_packet(packet)?;
        } else {
            self.decoder.send_eof()?;
        }
        if self.is_audio {
            self.decode(&mut frame::Audio::empty(), output, cancel)?;
        } else {
            self.decode(&mut frame::Video::empty(), output, cancel)?;
        }
        if packet.is_none() || self.finished {
            match self.graph.get("in").ok_or(av::Error::Bug)?.source().flush() {
                Ok(()) | Err(av::Error::Eof) => {}
                Err(error) => return Err(error),
            }
            self.drain(output, cancel)?;
            self.encoder.send_eof()?;
            self.mux(output)?;
            self.finished = true;
        }
        Ok(())
    }

    fn decode(
        &mut self,
        decoded: &mut av::Frame,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        while !self.finished && ready(self.decoder.receive_frame(decoded))? {
            let pts = decoded.timestamp().or_else(|| decoded.pts());
            decoded.set_pts(pts);
            match self
                .graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(decoded)
            {
                Ok(()) => {}
                Err(av::Error::Eof) => {
                    self.finished = true;
                    break;
                }
                Err(error) => return Err(error),
            }
            self.drain(output, cancel)?;
        }
        Ok(())
    }

    fn drain(
        &mut self,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.is_audio {
            self.encode_audio(&mut frame::Audio::empty(), output, cancel)
        } else {
            self.encode_video(&mut frame::Video::empty(), output, cancel)
        }
    }

    fn encode_audio(
        &mut self,
        filtered: &mut frame::Audio,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        while !self.finished
            && ready(
                self.graph
                    .get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .frame(filtered),
            )?
        {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let tb = self
                .graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .time_base();
            let pts = filtered.pts().map(|v| v.rescale(tb, self.time_base));
            filtered.set_pts(pts);
            self.encoder.send_frame(filtered)?;
            self.mux(output)?;
        }
        Ok(())
    }

    fn encode_video(
        &mut self,
        filtered: &mut frame::Video,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        while !self.finished
            && ready(
                self.graph
                    .get("out")
                    .ok_or(av::Error::Bug)?
                    .sink()
                    .frame(filtered),
            )?
        {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let tb = self
                .graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .time_base();
            let pts = filtered.pts().map(|v| v.rescale(tb, self.time_base));
            filtered.set_pts(pts);
            if let Some(post) = self.post_processor.as_mut() {
                let transformed = post.process(filtered)?;
                self.encoder.send_frame(&transformed)?;
            } else {
                self.encoder.send_frame(filtered)?;
            }
            self.mux(output)?;
            self.finished = self.single_image;
        }
        Ok(())
    }

    fn mux(&mut self, output: &mut format::context::Output) -> Result<()> {
        let mut packet = Packet::empty();
        let tb = output
            .stream(self.output)
            .ok_or(av::Error::Bug)?
            .time_base();
        while ready(self.encoder.receive_packet(&mut packet))? {
            packet.rescale_ts(self.time_base, tb);
            packet.set_stream(self.output);
            packet.write_interleaved(output)?;
        }
        Ok(())
    }
}

/// Mixes main source audio with an external audio track (e.g. background music) via `amix`.
pub(super) struct AudioMixer {
    main_decoder: av::decoder::Opened,
    bgm_decoder: av::decoder::Opened,
    graph: filter::Graph,
    encoder: av::encoder::Encoder,
    pub output: usize,
    time_base: Rational,
    bgm_pts_offset: i64,
    bgm_last_pts: i64,
    bgm_time_base: Rational,
    bgm_flushed: bool,
    pub finished: bool,
}

impl AudioMixer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        main_stream: &format::stream::Stream,
        bgm_stream: &format::stream::Stream,
        output: &mut format::context::Output,
        opts: &TranscodeOptions,
        main_origin: f64,
        bgm_origin: f64,
        bgm_volume_db: f32,
        expected_duration: f64,
    ) -> Result<Self> {
        let mut main_ctx = codec::Context::from_parameters(main_stream.parameters())?.decoder();
        main_ctx.set_packet_time_base(main_stream.time_base());
        let main_dec = main_ctx.audio()?;

        let mut bgm_ctx = codec::Context::from_parameters(bgm_stream.parameters())?.decoder();
        bgm_ctx.set_packet_time_base(bgm_stream.time_base());
        let bgm_dec = bgm_ctx.audio()?;

        let name = audio_encoder_name(opts);
        let codec = av::encoder::find_by_name(name)
            .ok_or(av::Error::EncoderNotFound)?
            .audio()?;
        let mut encoder = codec::Context::new_with_codec(*codec).encoder().audio()?;

        let mut main_layout = main_dec.channel_layout();
        if main_layout.bits() == 0 {
            main_layout = av::ChannelLayout::default(main_dec.channels().into());
        }
        let mut bgm_layout = bgm_dec.channel_layout();
        if bgm_layout.bits() == 0 {
            bgm_layout = av::ChannelLayout::default(bgm_dec.channels().into());
        }
        let requested_layout = match opts.audio_mixdown {
            AudioMixdown::Original => main_layout,
            AudioMixdown::Mono => av::ChannelLayout::MONO,
            AudioMixdown::Stereo => av::ChannelLayout::STEREO,
            AudioMixdown::Surround51 => av::ChannelLayout::_5POINT1,
        };
        let out_layout = codec
            .channel_layouts()
            .map(|ls| ls.best(requested_layout.channels()))
            .unwrap_or(requested_layout);
        let target_rate = opts
            .audio_sample_rate
            .filter(|&r| r > 0)
            .unwrap_or_else(|| main_dec.rate()) as i32;
        let rate = codec
            .rates()
            .and_then(|rs| rs.min_by_key(|r| r.abs_diff(target_rate)))
            .unwrap_or(target_rate);
        let fmt = if name == "flac" && opts.audio_bit_depth == crate::config::AudioBitDepth::Bit24 {
            codec
                .formats()
                .and_then(|mut fs| fs.find(|f| matches!(f, format::Sample::I32(_))))
                .or_else(|| codec.formats().and_then(|mut fs| fs.next()))
                .ok_or(av::Error::InvalidData)?
        } else {
            codec
                .formats()
                .and_then(|mut fs| fs.next())
                .ok_or(av::Error::InvalidData)?
        };
        encoder.set_rate(rate);
        encoder.set_format(fmt);
        encoder.set_channel_layout(out_layout);
        encoder.set_time_base((1, rate));
        if !matches!(name, "pcm_s16le" | "pcm_s24le" | "pcm_f32le" | "flac") {
            encoder.set_bit_rate(opts.audio_bitrate_kbps as usize * 1000);
        }
        if output
            .format()
            .flags()
            .contains(format::Flags::GLOBAL_HEADER)
        {
            encoder.set_flags(codec::Flags::GLOBAL_HEADER);
        }
        let encoder = encoder.open_as(codec)?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base((1, rate));

        let main_args = format!(
            "time_base={}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            main_stream.time_base(),
            main_dec.rate(),
            main_dec.format().name(),
            main_layout.bits()
        );
        let bgm_args = format!(
            "time_base={}:sample_rate={}:sample_fmt={}:channel_layout=0x{:x}",
            bgm_stream.time_base(),
            bgm_dec.rate(),
            bgm_dec.format().name(),
            bgm_layout.bits()
        );
        let mut main_chain = vec![trim(opts, true, main_origin)];
        push_audio_effects(&mut main_chain, opts, expected_duration);
        let bgm_vol = bgm_volume_db.clamp(-40.0, 20.0);
        let bgm_chain = format!("asetpts=PTS-STARTPTS,volume={bgm_vol:.2}dB");
        let spec = format!(
            "[in]{}[a0];[bgm]{}[a1];[a0][a1]amix=inputs=2:duration=first:dropout_transition=2:normalize=0,aformat=sample_fmts={}:sample_rates={}:channel_layouts=0x{:x}[out]",
            main_chain.join(","),
            bgm_chain,
            fmt.name(),
            rate,
            out_layout.bits(),
        );
        let _ = bgm_origin;
        let mut graph = filters_two_in(
            "abuffer",
            &main_args,
            "bgm",
            "abuffer",
            &bgm_args,
            "abuffersink",
            &spec,
        )?;
        if encoder.frame_size() > 0 {
            graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .set_frame_size(encoder.frame_size());
        }
        Ok(Self {
            main_decoder: main_dec.0,
            bgm_decoder: bgm_dec.0,
            graph,
            encoder: encoder.0.0,
            output: stream.index(),
            time_base: Rational(1, rate),
            bgm_pts_offset: 0,
            bgm_last_pts: 0,
            bgm_time_base: bgm_stream.time_base(),
            bgm_flushed: false,
            finished: false,
        })
    }

    pub fn push_main(
        &mut self,
        packet: Option<&Packet>,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        if let Some(pkt) = packet {
            self.main_decoder.send_packet(pkt)?;
        } else {
            self.main_decoder.send_eof()?;
        }
        let mut decoded = frame::Audio::empty();
        while ready(self.main_decoder.receive_frame(&mut decoded))? {
            let pts = decoded.timestamp().or_else(|| decoded.pts());
            decoded.set_pts(pts);
            match self
                .graph
                .get("in")
                .ok_or(av::Error::Bug)?
                .source()
                .add(&decoded)
            {
                Ok(()) => {}
                Err(av::Error::Eof) => {
                    self.finished = true;
                    break;
                }
                Err(e) => return Err(e),
            }
            self.drain(output, cancel)?;
        }
        if packet.is_none() || self.finished {
            let _ = self.graph.get("in").ok_or(av::Error::Bug)?.source().flush();
            if !self.bgm_flushed {
                let _ = self
                    .graph
                    .get("bgm")
                    .ok_or(av::Error::Bug)?
                    .source()
                    .flush();
                self.bgm_flushed = true;
            }
            self.drain(output, cancel)?;
            self.encoder.send_eof()?;
            self.mux(output)?;
            self.finished = true;
        }
        Ok(())
    }

    pub fn bgm_seconds(&self) -> f64 {
        self.bgm_last_pts as f64 * f64::from(self.bgm_time_base)
    }

    pub fn push_bgm_packet(
        &mut self,
        packet: &Packet,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.finished || self.bgm_flushed {
            return Ok(());
        }
        self.bgm_decoder.send_packet(packet)?;
        self.drain_bgm_decoder(output, cancel)
    }

    fn drain_bgm_decoder(
        &mut self,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut decoded = frame::Audio::empty();
        while ready(self.bgm_decoder.receive_frame(&mut decoded))? {
            let samples_tb = if self.bgm_time_base.0 > 0 && decoded.rate() > 0 {
                (decoded.samples() as i64 * i64::from(self.bgm_time_base.1))
                    / (i64::from(decoded.rate()) * i64::from(self.bgm_time_base.0)).max(1)
            } else {
                1
            };
            let pts = self.bgm_last_pts;
            self.bgm_last_pts = pts.saturating_add(samples_tb.max(1));
            decoded.set_pts(Some(pts));
            match self
                .graph
                .get("bgm")
                .ok_or(av::Error::Bug)?
                .source()
                .add(&decoded)
            {
                Ok(()) => {}
                Err(av::Error::Eof) => {
                    self.bgm_flushed = true;
                    break;
                }
                Err(e) => return Err(e),
            }
            self.drain(output, cancel)?;
        }
        Ok(())
    }

    pub fn prepare_bgm_loop(
        &mut self,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _ = self.bgm_decoder.send_eof();
        let _ = self.drain_bgm_decoder(output, cancel);
        self.bgm_pts_offset = self.bgm_last_pts;
        self.bgm_decoder.flush();
        Ok(())
    }

    pub fn flush_bgm(
        &mut self,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if !self.bgm_flushed {
            let _ = self.bgm_decoder.send_eof();
            let _ = self.drain_bgm_decoder(output, cancel);
            let _ = self
                .graph
                .get("bgm")
                .ok_or(av::Error::Bug)?
                .source()
                .flush();
            self.bgm_flushed = true;
        }
        Ok(())
    }

    fn drain(
        &mut self,
        output: &mut format::context::Output,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut filtered = frame::Audio::empty();
        while ready(
            self.graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .frame(&mut filtered),
        )? {
            if cancel.is_cancelled() {
                return Err(av::Error::Exit);
            }
            let tb = self
                .graph
                .get("out")
                .ok_or(av::Error::Bug)?
                .sink()
                .time_base();
            let pts = filtered.pts().map(|v| v.rescale(tb, self.time_base));
            filtered.set_pts(pts);
            self.encoder.send_frame(&filtered)?;
            self.mux(output)?;
        }
        Ok(())
    }

    fn mux(&mut self, output: &mut format::context::Output) -> Result<()> {
        let mut packet = Packet::empty();
        let tb = output
            .stream(self.output)
            .ok_or(av::Error::Bug)?
            .time_base();
        while ready(self.encoder.receive_packet(&mut packet))? {
            packet.rescale_ts(self.time_base, tb);
            packet.set_stream(self.output);
            packet.write_interleaved(output)?;
        }
        Ok(())
    }
}
