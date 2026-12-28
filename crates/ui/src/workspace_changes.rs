use super::*;

#[derive(Clone)]
pub(in crate::workspace) struct ModifiedParam {
    pub key: &'static str,
    pub tab: ParamTab,
    pub label: String,
}

impl TrialWorkspace {
    pub(in crate::workspace) fn modified_params(&self, s: &Settings) -> Vec<ModifiedParam> {
        let base = Settings::new(self.mode);
        let mut out = Vec::new();
        let zh = !self.english;

        if self.mode == Mode::Pdf {
            let p = &s.pdf;
            let bp = &base.pdf;
            if p.action != bp.action {
                out.push(ModifiedParam {
                    key: "pdf_action",
                    tab: ParamTab::General,
                    label: match p.action {
                        core::PdfAction::Compress => {
                            if zh {
                                "压缩瘦身"
                            } else {
                                "Compress"
                            }
                        }
                        core::PdfAction::Merge => {
                            if zh {
                                "合并 PDF"
                            } else {
                                "Merge"
                            }
                        }
                        core::PdfAction::Split => {
                            if zh {
                                "拆分提取"
                            } else {
                                "Split"
                            }
                        }
                        core::PdfAction::ToImages => {
                            if zh {
                                "PDF 转图片"
                            } else {
                                "To images"
                            }
                        }
                        core::PdfAction::FromImages => {
                            if zh {
                                "图片转 PDF"
                            } else {
                                "From images"
                            }
                        }
                        core::PdfAction::Rotate => {
                            if zh {
                                "旋转页面"
                            } else {
                                "Rotate"
                            }
                        }
                        core::PdfAction::DeletePages => {
                            if zh {
                                "删除页面"
                            } else {
                                "Delete pages"
                            }
                        }
                        core::PdfAction::ExtractImages => {
                            if zh {
                                "提取内嵌图"
                            } else {
                                "Extract images"
                            }
                        }
                        core::PdfAction::Watermark => {
                            if zh {
                                "水印 / 页码"
                            } else {
                                "Watermark"
                            }
                        }
                    }
                    .into(),
                });
            }
            if p.compression != bp.compression {
                out.push(ModifiedParam {
                    key: "pdf_compression",
                    tab: ParamTab::General,
                    label: match p.compression {
                        core::libff::PdfCompressionLevel::Lossless => {
                            if zh {
                                "无损压缩"
                            } else {
                                "Lossless"
                            }
                        }
                        core::libff::PdfCompressionLevel::Balanced => {
                            if zh {
                                "均衡压缩"
                            } else {
                                "Balanced"
                            }
                        }
                        core::libff::PdfCompressionLevel::Strong => {
                            if zh {
                                "强力压缩"
                            } else {
                                "Strong"
                            }
                        }
                    }
                    .into(),
                });
            }
            if p.jpeg_quality != bp.jpeg_quality {
                out.push(ModifiedParam {
                    key: "pdf_quality",
                    tab: ParamTab::General,
                    label: format!("Q{}", p.jpeg_quality),
                });
            }
            if p.max_image_dim != 0 {
                out.push(ModifiedParam {
                    key: "pdf_max_dim",
                    tab: ParamTab::General,
                    label: format!("≤{}px", p.max_image_dim),
                });
            }
            if !p.page_range.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "pdf_pages",
                    tab: ParamTab::General,
                    label: if zh {
                        format!("页码 {}", p.page_range.trim())
                    } else {
                        format!("Pages {}", p.page_range.trim())
                    },
                });
            }
            if p.pages_per_file != bp.pages_per_file {
                out.push(ModifiedParam {
                    key: "pdf_pages_per_file",
                    tab: ParamTab::General,
                    label: if zh {
                        format!("每 {} 页", p.pages_per_file)
                    } else {
                        format!("{} pg/file", p.pages_per_file)
                    },
                });
            }
            if p.dpi != bp.dpi {
                out.push(ModifiedParam {
                    key: "pdf_dpi",
                    tab: ParamTab::General,
                    label: format!("{} DPI", p.dpi),
                });
            }
            if p.image_format != bp.image_format {
                out.push(ModifiedParam {
                    key: "pdf_image_format",
                    tab: ParamTab::General,
                    label: p.image_format.extension().to_uppercase(),
                });
            }
            if p.page_size != bp.page_size || p.orientation != bp.orientation || p.margin_pt > 0.1 {
                out.push(ModifiedParam {
                    key: "pdf_page_layout",
                    tab: ParamTab::General,
                    label: if zh { "纸张排版" } else { "Page layout" }.into(),
                });
            }
            if p.rotation != bp.rotation {
                out.push(ModifiedParam {
                    key: "pdf_rotation",
                    tab: ParamTab::General,
                    label: format!("{}°", p.rotation.degrees()),
                });
            }
            if !p.watermark_text.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "pdf_watermark",
                    tab: ParamTab::General,
                    label: if zh { "文字水印" } else { "Watermark" }.into(),
                });
            }
            if p.page_numbers {
                out.push(ModifiedParam {
                    key: "pdf_page_numbers",
                    tab: ParamTab::General,
                    label: if zh { "页码标注" } else { "Page numbers" }.into(),
                });
            }
            if s.clear_metadata {
                out.push(ModifiedParam {
                    key: "clear_metadata",
                    tab: ParamTab::General,
                    label: if zh { "清元数据" } else { "Strip meta" }.into(),
                });
            }
            return out;
        }

        if s.format != base.format {
            out.push(ModifiedParam {
                key: "format",
                tab: ParamTab::General,
                label: s.format.extension().to_uppercase(),
            });
        }
        if s.stream_copy {
            out.push(ModifiedParam {
                key: "stream_copy",
                tab: ParamTab::General,
                label: if zh { "流复制" } else { "Stream copy" }.into(),
            });
        }
        if s.format == Format::Png && s.png_level != base.png_level {
            out.push(ModifiedParam {
                key: "png_level",
                tab: ParamTab::General,
                label: format!("PNG L{}", s.png_level),
            });
        } else if (s.video_encoding() || self.mode == Mode::Image) && s.goal != base.goal {
            let label = match s.goal {
                Goal::Quality(q) if self.mode == Mode::Image => {
                    if zh {
                        format!("质量 {q}")
                    } else {
                        format!("Q {q}")
                    }
                }
                Goal::Quality(q) => format!("CRF {q}"),
                Goal::Bitrate(k) => format!("{k} kb/s"),
                Goal::TargetMiB(m) => {
                    if zh {
                        format!("目标 {m:.1} MiB")
                    } else {
                        format!("{m:.1} MiB")
                    }
                }
                Goal::SourcePercent(p) => {
                    if zh {
                        format!("占源 {p}%")
                    } else {
                        format!("{p}% src")
                    }
                }
                Goal::AudioBitrate => String::new(),
            };
            if !label.is_empty() {
                out.push(ModifiedParam {
                    key: "goal",
                    tab: ParamTab::General,
                    label,
                });
            }
        }
        if s.two_pass {
            out.push(ModifiedParam {
                key: "two_pass",
                tab: ParamTab::General,
                label: if zh { "两遍编码" } else { "2-pass" }.into(),
            });
        }
        if self.mode == Mode::Image && s.image_target_kib > 0. {
            out.push(ModifiedParam {
                key: "image_target",
                tab: ParamTab::General,
                label: if zh {
                    format!("限 {:.0} KiB", s.image_target_kib)
                } else {
                    format!("≤{:.0} KiB", s.image_target_kib)
                },
            });
        }
        if s.video_encoding() && s.format != Format::Webm && s.codec != base.codec {
            let label = match s.codec {
                core::VideoCodec::H264 => "H.264",
                core::VideoCodec::H265 => "H.265",
                core::VideoCodec::Vp9 => "VP9",
                core::VideoCodec::Av1 => "AV1",
            };
            out.push(ModifiedParam {
                key: "codec",
                tab: ParamTab::General,
                label: label.into(),
            });
        }
        if s.video_encoding() && s.format != Format::Webm && s.hw_accel != base.hw_accel {
            let label = match s.hw_accel {
                core::HardwareAccel::Software => "CPU",
                core::HardwareAccel::Auto | core::HardwareAccel::MediaFoundation => {
                    if zh {
                        "自动 GPU"
                    } else {
                        "Auto GPU"
                    }
                }
                core::HardwareAccel::Nvenc => "NVENC",
                core::HardwareAccel::Amf => "AMF",
                core::HardwareAccel::VideoToolbox => "VideoToolbox",
            };
            out.push(ModifiedParam {
                key: "hw_accel",
                tab: ParamTab::General,
                label: label.into(),
            });
        }
        if matches!(s.format, Format::Mp4 | Format::Mov) && !s.web_optimize {
            out.push(ModifiedParam {
                key: "web_optimize",
                tab: ParamTab::General,
                label: if zh { "关 faststart" } else { "No faststart" }.into(),
            });
        }
        if s.trim_start > 0.05 || s.trim_end.is_some() {
            let label = match (s.trim_start > 0.05, s.trim_end) {
                (true, Some(e)) => format!("{:.1}s–{:.1}s", s.trim_start, e),
                (true, None) => {
                    if zh {
                        format!("起点 {:.1}s", s.trim_start)
                    } else {
                        format!("In {:.1}s", s.trim_start)
                    }
                }
                (false, Some(e)) => {
                    if zh {
                        format!("终点 {:.1}s", e)
                    } else {
                        format!("Out {:.1}s", e)
                    }
                }
                (false, None) => String::new(),
            };
            out.push(ModifiedParam {
                key: "trim",
                tab: ParamTab::General,
                label,
            });
        }
        if s.clear_metadata {
            out.push(ModifiedParam {
                key: "clear_metadata",
                tab: ParamTab::General,
                label: if zh { "清元数据" } else { "No meta" }.into(),
            });
        }
        if self.mode != Mode::Image && !s.stream_copy && (s.speed - 1.0).abs() > 0.005 {
            out.push(ModifiedParam {
                key: "speed",
                tab: ParamTab::General,
                label: format!("{:.2}", s.speed)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
                    + "×",
            });
        }
        if s.format == Format::Gif && s.gif_palette != core::GifPalette::Diff {
            out.push(ModifiedParam {
                key: "gif_palette",
                tab: ParamTab::General,
                label: format!(
                    "GIF {}",
                    match s.gif_palette {
                        core::GifPalette::Diff => "Diff",
                        core::GifPalette::Full => "Full",
                        core::GifPalette::Single => "Single",
                    }
                ),
            });
        }

        // Picture tab
        if !s.stream_copy && !s.format.audio_only() {
            if s.max_width > 0 || s.max_height > 0 {
                let label = match (s.max_width, s.max_height) {
                    (w, h) if w > 0 && h > 0 => format!("≤{w}×{h}"),
                    (0, h) => format!("{h}p"),
                    (w, 0) => {
                        if zh {
                            format!("宽≤{w}")
                        } else {
                            format!("W≤{w}")
                        }
                    }
                    _ => String::new(),
                };
                out.push(ModifiedParam {
                    key: "dimensions",
                    tab: ParamTab::Picture,
                    label,
                });
            }
            if s.fps > 0 && self.mode != Mode::Image {
                let mode = if s.fps_mode == core::FrameRateMode::Constant {
                    " CFR"
                } else {
                    ""
                };
                out.push(ModifiedParam {
                    key: "fps",
                    tab: ParamTab::Picture,
                    label: format!("{} fps{mode}", s.fps),
                });
            }
            if s.rotation != core::Rotation::None || s.flip_h || s.flip_v {
                let mut parts = Vec::new();
                match s.rotation {
                    core::Rotation::None => {}
                    core::Rotation::Rotate90 => parts.push("90°"),
                    core::Rotation::Rotate180 => parts.push("180°"),
                    core::Rotation::Rotate270 => parts.push("270°"),
                }
                if s.flip_h {
                    parts.push(if zh { "镜像" } else { "FlipH" });
                }
                if s.flip_v {
                    parts.push(if zh { "翻转" } else { "FlipV" });
                }
                out.push(ModifiedParam {
                    key: "orientation",
                    tab: ParamTab::Picture,
                    label: parts.join(" "),
                });
            }
            if !s.crop.is_empty() {
                out.push(ModifiedParam {
                    key: "crop",
                    tab: ParamTab::Picture,
                    label: format!(
                        "{} {}/{}/{}/{}",
                        if zh { "裁切" } else { "Crop" },
                        s.crop.top,
                        s.crop.bottom,
                        s.crop.left,
                        s.crop.right
                    ),
                });
            }
            if s.auto_crop {
                out.push(ModifiedParam {
                    key: "auto_crop",
                    tab: ParamTab::Picture,
                    label: if zh { "自动去黑边" } else { "Auto crop" }.into(),
                });
            }
            if s.aspect_ratio != core::AspectRatio::Original {
                let ar = match s.aspect_ratio {
                    core::AspectRatio::Ratio16x9 => "16:9",
                    core::AspectRatio::Ratio9x16 => "9:16",
                    core::AspectRatio::Ratio1x1 => "1:1",
                    core::AspectRatio::Ratio4x3 => "4:3",
                    core::AspectRatio::Ratio4x5 => "4:5",
                    core::AspectRatio::Ratio21x9 => "21:9",
                    core::AspectRatio::Original => "",
                };
                out.push(ModifiedParam {
                    key: "aspect_ratio",
                    tab: ParamTab::Picture,
                    label: format!("{} {ar}", if zh { "画幅" } else { "Aspect" }),
                });
            }
        }

        // Filters tab
        if !s.stream_copy
            && self.mode == Mode::Media
            && !s.format.audio_only()
            && s.format != Format::Gif
        {
            if s.deinterlace != core::Deinterlace::Off {
                let lv = match s.deinterlace {
                    core::Deinterlace::Fast => {
                        if zh {
                            "快速"
                        } else {
                            "Fast"
                        }
                    }
                    core::Deinterlace::Default => {
                        if zh {
                            "标准"
                        } else {
                            "Bwdif"
                        }
                    }
                    core::Deinterlace::Bob => {
                        if zh {
                            "倍帧"
                        } else {
                            "Bob"
                        }
                    }
                    core::Deinterlace::Off => "",
                };
                out.push(ModifiedParam {
                    key: "deinterlace",
                    tab: ParamTab::Filters,
                    label: format!("{}: {lv}", if zh { "去隔行" } else { "Deint" }),
                });
            }
            if s.denoise != core::Denoise::Off {
                let lv = match s.denoise {
                    core::Denoise::Light => {
                        if zh {
                            "轻度"
                        } else {
                            "Light"
                        }
                    }
                    core::Denoise::Medium => {
                        if zh {
                            "中度"
                        } else {
                            "Med"
                        }
                    }
                    core::Denoise::Strong => {
                        if zh {
                            "强力"
                        } else {
                            "Strong"
                        }
                    }
                    core::Denoise::Off => "",
                };
                out.push(ModifiedParam {
                    key: "denoise",
                    tab: ParamTab::Filters,
                    label: format!("{}: {lv}", if zh { "降噪" } else { "Denoise" }),
                });
            }
            if s.sharpen != core::Sharpen::Off {
                let lv = match s.sharpen {
                    core::Sharpen::Light => {
                        if zh {
                            "轻锐"
                        } else {
                            "Light"
                        }
                    }
                    core::Sharpen::Medium => {
                        if zh {
                            "中锐"
                        } else {
                            "Med"
                        }
                    }
                    core::Sharpen::Strong => {
                        if zh {
                            "强锐"
                        } else {
                            "Strong"
                        }
                    }
                    core::Sharpen::Adaptive => "CAS",
                    core::Sharpen::Off => "",
                };
                out.push(ModifiedParam {
                    key: "sharpen",
                    tab: ParamTab::Filters,
                    label: format!("{}: {lv}", if zh { "锐化" } else { "Sharp" }),
                });
            }
            if s.deband {
                out.push(ModifiedParam {
                    key: "deband",
                    tab: ParamTab::Filters,
                    label: if zh { "去色带" } else { "Deband" }.into(),
                });
            }
            if s.grayscale {
                out.push(ModifiedParam {
                    key: "grayscale",
                    tab: ParamTab::Filters,
                    label: if zh { "黑白灰度" } else { "Grayscale" }.into(),
                });
            }
            if s.brightness.abs() > 0.005
                || (s.contrast - 1.).abs() > 0.005
                || (s.saturation - 1.).abs() > 0.005
            {
                out.push(ModifiedParam {
                    key: "color_eq",
                    tab: ParamTab::Filters,
                    label: if zh { "色彩 EQ" } else { "Color EQ" }.into(),
                });
            }
            if !s.watermark_path.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "watermark",
                    tab: ParamTab::Filters,
                    label: if zh {
                        "图片水印"
                    } else {
                        "Image watermark"
                    }
                    .into(),
                });
            }
            if !s.text_watermark.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "text_watermark",
                    tab: ParamTab::Filters,
                    label: if zh { "文字水印" } else { "Text watermark" }.into(),
                });
            }
            if s.blur_region.is_some_and(|r| r.is_active()) {
                out.push(ModifiedParam {
                    key: "blur_region",
                    tab: ParamTab::Filters,
                    label: if zh { "局部打码" } else { "Blur mask" }.into(),
                });
            }
            if s.video_fade_in > 0.01 || s.video_fade_out > 0.01 {
                out.push(ModifiedParam {
                    key: "video_fade",
                    tab: ParamTab::Filters,
                    label: if zh {
                        "画面淡入淡出"
                    } else {
                        "Video fade"
                    }
                    .into(),
                });
            }
        }

        // Video advanced tab
        if s.video_encoding() {
            if s.encoder_preset != core::EncoderPreset::Medium {
                out.push(ModifiedParam {
                    key: "encoder_preset",
                    tab: ParamTab::Video,
                    label: format!(
                        "{}: {}",
                        if zh { "速度" } else { "Preset" },
                        s.encoder_preset.as_str()
                    ),
                });
            }
            if s.encoder_tune != core::EncoderTune::None
                && let Some(tune) = s.encoder_tune.as_str()
            {
                out.push(ModifiedParam {
                    key: "encoder_tune",
                    tab: ParamTab::Video,
                    label: format!("Tune: {tune}"),
                });
            }
            if s.ten_bit {
                out.push(ModifiedParam {
                    key: "ten_bit",
                    tab: ParamTab::Video,
                    label: "10-bit".into(),
                });
            }
            if !s.encoder_profile.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "encoder_profile",
                    tab: ParamTab::Video,
                    label: format!("Profile: {}", s.encoder_profile.trim()),
                });
            }
            if !s.extra_options.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "extra_options",
                    tab: ParamTab::Video,
                    label: if zh { "进阶参数" } else { "Extra args" }.into(),
                });
            }
        }

        // Audio & subtitles tab
        if self.mode != Mode::Image && s.format != Format::Gif {
            if self.mode == Mode::Media && !s.format.audio_only() && s.audio != Audio::Transcode {
                let label = match s.audio {
                    Audio::Copy => {
                        if zh {
                            "复制音轨"
                        } else {
                            "Copy audio"
                        }
                    }
                    Audio::Remove => {
                        if zh {
                            "移除音轨"
                        } else {
                            "No audio"
                        }
                    }
                    Audio::Transcode => "",
                };
                out.push(ModifiedParam {
                    key: "audio_mode",
                    tab: ParamTab::Audio,
                    label: label.into(),
                });
            }
            if self.mode == Mode::Media
                && !s.format.audio_only()
                && s.audio != Audio::Remove
                && s.audio_tracks != core::AudioTracks::First
            {
                out.push(ModifiedParam {
                    key: "audio_tracks",
                    tab: ParamTab::Audio,
                    label: if zh { "全部音轨" } else { "All audio" }.into(),
                });
            }
            if self.mode == Mode::Audio || s.format.audio_only() || s.audio == Audio::Transcode {
                if s.audio_codec != core::AudioCodec::Auto {
                    out.push(ModifiedParam {
                        key: "audio_codec",
                        tab: ParamTab::Audio,
                        label: format!("{:?}", s.audio_codec),
                    });
                }
                if s.audio_kbps != base.audio_kbps
                    && !matches!(s.format, Format::Wav | Format::Flac)
                {
                    out.push(ModifiedParam {
                        key: "audio_kbps",
                        tab: ParamTab::Audio,
                        label: format!("{}k", s.audio_kbps),
                    });
                }
                if s.audio_mixdown != core::AudioMixdown::Original {
                    let label = match s.audio_mixdown {
                        core::AudioMixdown::Stereo => {
                            if zh {
                                "立体声"
                            } else {
                                "Stereo"
                            }
                        }
                        core::AudioMixdown::Mono => {
                            if zh {
                                "单声道"
                            } else {
                                "Mono"
                            }
                        }
                        core::AudioMixdown::Surround51 => "5.1",
                        core::AudioMixdown::Original => "",
                    };
                    out.push(ModifiedParam {
                        key: "audio_mixdown",
                        tab: ParamTab::Audio,
                        label: label.into(),
                    });
                }
                if s.audio_sample_rate != 0 {
                    out.push(ModifiedParam {
                        key: "audio_sample_rate",
                        tab: ParamTab::Audio,
                        label: format!("{:.1}kHz", s.audio_sample_rate as f64 / 1000.),
                    });
                }
                if s.audio_gain_db.abs() > 0.05 {
                    out.push(ModifiedParam {
                        key: "audio_gain",
                        tab: ParamTab::Audio,
                        label: format!("{:+.1}dB", s.audio_gain_db),
                    });
                }
                if s.audio_normalize {
                    out.push(ModifiedParam {
                        key: "audio_normalize",
                        tab: ParamTab::Audio,
                        label: if zh { "响度归一" } else { "Loudnorm" }.into(),
                    });
                }
                if s.audio_compress {
                    out.push(ModifiedParam {
                        key: "audio_compress",
                        tab: ParamTab::Audio,
                        label: if zh { "动态压缩" } else { "Compressor" }.into(),
                    });
                }
                if s.audio_remove_vocals {
                    out.push(ModifiedParam {
                        key: "audio_remove_vocals",
                        tab: ParamTab::Audio,
                        label: if zh { "消除人声" } else { "Vocal removal" }.into(),
                    });
                }
                if s.audio_delay_ms != 0 {
                    out.push(ModifiedParam {
                        key: "audio_delay_ms",
                        tab: ParamTab::Audio,
                        label: format!("A/V {:+}ms", s.audio_delay_ms),
                    });
                }
                if s.audio_fade_in > 0.01 || s.audio_fade_out > 0.01 {
                    out.push(ModifiedParam {
                        key: "audio_fade",
                        tab: ParamTab::Audio,
                        label: if zh { "淡入淡出" } else { "Fade" }.into(),
                    });
                }
                if s.audio_trim_silence {
                    out.push(ModifiedParam {
                        key: "audio_trim_silence",
                        tab: ParamTab::Audio,
                        label: if zh { "裁静音" } else { "Trim silence" }.into(),
                    });
                }
            }
            if self.mode == Mode::Media
                && !s.format.audio_only()
                && s.subtitles != core::Subtitles::None
            {
                let label = match s.subtitles {
                    core::Subtitles::CopyFirst => {
                        if zh {
                            "首条字幕"
                        } else {
                            "1st sub"
                        }
                    }
                    core::Subtitles::CopyAll => {
                        if zh {
                            "全部字幕"
                        } else {
                            "All subs"
                        }
                    }
                    core::Subtitles::BurnFirst => {
                        if zh {
                            "烧录内嵌字幕"
                        } else {
                            "Burn 1st sub"
                        }
                    }
                    core::Subtitles::None => "",
                };
                out.push(ModifiedParam {
                    key: "subtitles",
                    tab: ParamTab::Audio,
                    label: label.into(),
                });
            }
            if self.mode == Mode::Media
                && !s.format.audio_only()
                && !s.subtitle_burn_in.trim().is_empty()
            {
                out.push(ModifiedParam {
                    key: "subtitle_burn_in",
                    tab: ParamTab::Audio,
                    label: if zh { "外挂硬字幕" } else { "Hardsub" }.into(),
                });
            }
            if self.mode == Mode::Media
                && !s.format.audio_only()
                && !s.subtitle_embed_path.trim().is_empty()
            {
                out.push(ModifiedParam {
                    key: "subtitle_embed",
                    tab: ParamTab::Audio,
                    label: if zh { "封装外挂字幕" } else { "Soft sub" }.into(),
                });
            }
            if !s.keep_chapters && matches!(self.mode, Mode::Media | Mode::Audio) {
                out.push(ModifiedParam {
                    key: "keep_chapters",
                    tab: ParamTab::General,
                    label: if zh { "移除章节" } else { "Drop chapters" }.into(),
                });
            }
            if !s.stream_copy && self.mode == Mode::Media && !s.format.audio_only() {
                if s.colorspace_bt709 {
                    out.push(ModifiedParam {
                        key: "colorspace_bt709",
                        tab: ParamTab::Video,
                        label: "BT.709".into(),
                    });
                }
                if s.vfr_to_cfr && s.fps > 0 {
                    out.push(ModifiedParam {
                        key: "vfr_to_cfr",
                        tab: ParamTab::Picture,
                        label: if zh { "VFR→CFR 恒帧" } else { "VFR→CFR" }.into(),
                    });
                }
                if s.alpha_split.is_active() {
                    out.push(ModifiedParam {
                        key: "alpha_split",
                        tab: ParamTab::Video,
                        label: if zh {
                            "透明通道拼合"
                        } else {
                            "Alpha split"
                        }
                        .into(),
                    });
                }
                if s.hdr_tonemap.is_active() {
                    out.push(ModifiedParam {
                        key: "hdr_tonemap",
                        tab: ParamTab::Picture,
                        label: if zh {
                            "HDR 色调映射"
                        } else {
                            "HDR tonemap"
                        }
                        .into(),
                    });
                }
                if s.builtin_look != core::libff::BuiltinLook::None {
                    out.push(ModifiedParam {
                        key: "builtin_look",
                        tab: ParamTab::Picture,
                        label: if zh { "色彩风格" } else { "Film look" }.into(),
                    });
                }
                if !s.lut_path.trim().is_empty() {
                    let pct = (s.lut_intensity * 100.0).round() as u32;
                    out.push(ModifiedParam {
                        key: "lut_path",
                        tab: ParamTab::General,
                        label: if pct < 100 {
                            format!("3D LUT {pct}%")
                        } else {
                            "3D LUT".into()
                        },
                    });
                }
            }
            if matches!(self.mode, Mode::Media | Mode::Audio) && s.format != Format::Gif {
                if s.audio == Audio::Transcode
                    && s.audio_bit_depth != core::libff::AudioBitDepth::Auto
                {
                    let label = match s.audio_bit_depth {
                        core::libff::AudioBitDepth::Bit16 => "16-bit PCM",
                        core::libff::AudioBitDepth::Bit24 => "24-bit PCM",
                        core::libff::AudioBitDepth::Float32 => "32-bit Float",
                        core::libff::AudioBitDepth::Auto => "Auto",
                    };
                    out.push(ModifiedParam {
                        key: "audio_bit_depth",
                        tab: ParamTab::Audio,
                        label: label.into(),
                    });
                }
                if s.audio == Audio::Transcode && s.audio_highpass_hz > 0 {
                    out.push(ModifiedParam {
                        key: "audio_highpass",
                        tab: ParamTab::Audio,
                        label: if zh {
                            format!("高通 {}Hz", s.audio_highpass_hz)
                        } else {
                            format!("HPF {}Hz", s.audio_highpass_hz)
                        },
                    });
                }
                if !s.external_audio_path.trim().is_empty() {
                    out.push(ModifiedParam {
                        key: "external_audio",
                        tab: ParamTab::Audio,
                        label: if zh {
                            match s.external_audio_mode {
                                core::ExternalAudioMode::Replace => "替换音轨",
                                core::ExternalAudioMode::Mix => "混入音轨",
                            }
                        } else {
                            match s.external_audio_mode {
                                core::ExternalAudioMode::Replace => "Replace audio",
                                core::ExternalAudioMode::Mix => "Mix audio",
                            }
                        }
                        .into(),
                    });
                }
                if !s.preserve_cover_art {
                    out.push(ModifiedParam {
                        key: "preserve_cover_art",
                        tab: ParamTab::Audio,
                        label: if zh { "移除封面" } else { "Drop cover" }.into(),
                    });
                }
            }
        }

        if self.mode == Mode::Image {
            if s.webp_lossless && s.format == Format::Webp {
                out.push(ModifiedParam {
                    key: "webp_lossless",
                    tab: ParamTab::General,
                    label: if zh { "WebP 无损" } else { "Lossless WebP" }.into(),
                });
            }
            if !s.image_bg_color.trim().is_empty() {
                out.push(ModifiedParam {
                    key: "image_bg_color",
                    tab: ParamTab::General,
                    label: if zh {
                        format!("底色 {}", s.image_bg_color.trim())
                    } else {
                        format!("BG {}", s.image_bg_color.trim())
                    },
                });
            }
            if s.format.is_icon_pack() && s.icon != base.icon {
                out.push(ModifiedParam {
                    key: "icon_style",
                    tab: ParamTab::General,
                    label: if zh { "图标样式" } else { "Icon style" }.into(),
                });
            }
            if s.texture != base.texture {
                out.push(ModifiedParam {
                    key: "texture_ops",
                    tab: ParamTab::General,
                    label: if zh { "贴图管线" } else { "Texture ops" }.into(),
                });
            }
            if matches!(s.format, Format::Dds | Format::Ktx2)
                && (s.gpu_texture.compression != base.gpu_texture.compression
                    || s.gpu_texture.generate_mipmaps != base.gpu_texture.generate_mipmaps)
            {
                out.push(ModifiedParam {
                    key: "gpu_texture",
                    tab: ParamTab::General,
                    label: if zh {
                        "GPU 压缩设置"
                    } else {
                        "GPU texture"
                    }
                    .into(),
                });
            }
        }

        out
    }

    pub(in crate::workspace) fn reset_single_param(
        &mut self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let base = Settings::new(self.mode);
        let cur = self.current_mut();
        match key {
            "format" => {
                cur.format = base.format;
                cur.goal = base.goal;
            }
            "stream_copy" => cur.stream_copy = false,
            "png_level" => cur.png_level = base.png_level,
            "goal" => {
                cur.goal = base.goal;
                cur.two_pass = false;
            }
            "two_pass" => cur.two_pass = false,
            "image_target" => {
                cur.image_target_kib = 0.;
                cur.allow_image_resize = false;
            }
            "codec" => {
                cur.codec = base.codec;
                cur.two_pass &= cur.supports_two_pass();
            }
            "hw_accel" => cur.hw_accel = base.hw_accel,
            "web_optimize" => cur.web_optimize = base.web_optimize,
            "trim" => {
                cur.trim_start = 0.;
                cur.trim_end = None;
            }
            "clear_metadata" => cur.clear_metadata = false,
            "dimensions" => {
                cur.max_width = 0;
                cur.max_height = 0;
            }
            "fps" => {
                cur.fps = 0;
                cur.fps_mode = core::FrameRateMode::Peak;
                cur.vfr_to_cfr = false;
            }
            "vfr_to_cfr" => cur.vfr_to_cfr = false,
            "keep_chapters" => cur.keep_chapters = true,
            "colorspace_bt709" => cur.colorspace_bt709 = false,
            "alpha_split" => cur.alpha_split = core::libff::AlphaSplitMode::None,
            "hdr_tonemap" => cur.hdr_tonemap = core::libff::HdrToneMap::Off,
            "builtin_look" => cur.builtin_look = core::libff::BuiltinLook::None,
            "lut_path" => {
                cur.lut_path.clear();
                cur.lut_intensity = 1.0;
            }
            "external_audio" => {
                cur.external_audio_path.clear();
                cur.external_audio_mode = core::ExternalAudioMode::Replace;
                cur.external_audio_volume_db = 0.;
                cur.external_audio_loop = true;
            }
            "audio_bit_depth" => cur.audio_bit_depth = core::libff::AudioBitDepth::Auto,
            "audio_highpass" => cur.audio_highpass_hz = 0,
            "preserve_cover_art" => cur.preserve_cover_art = true,
            "webp_lossless" => cur.webp_lossless = false,
            "image_bg_color" => cur.image_bg_color.clear(),
            "icon_style" => cur.icon = base.icon,
            "texture_ops" => cur.texture = base.texture,
            "gpu_texture" => cur.gpu_texture = base.gpu_texture,
            "orientation" => {
                cur.rotation = core::Rotation::None;
                cur.flip_h = false;
                cur.flip_v = false;
            }
            "crop" => cur.crop = core::Crop::default(),
            "auto_crop" => cur.auto_crop = false,
            "aspect_ratio" => {
                cur.aspect_ratio = core::AspectRatio::Original;
                cur.aspect_fit_mode = core::AspectFitMode::PadBlur;
            }
            "deinterlace" => cur.deinterlace = core::Deinterlace::Off,
            "denoise" => cur.denoise = core::Denoise::Off,
            "sharpen" => cur.sharpen = core::Sharpen::Off,
            "deband" => cur.deband = false,
            "grayscale" => cur.grayscale = false,
            "color_eq" => {
                cur.brightness = 0.;
                cur.contrast = 1.;
                cur.saturation = 1.;
            }
            "encoder_preset" => cur.encoder_preset = core::EncoderPreset::Medium,
            "encoder_tune" => cur.encoder_tune = core::EncoderTune::None,
            "ten_bit" => cur.ten_bit = false,
            "encoder_profile" => cur.encoder_profile.clear(),
            "extra_options" => cur.extra_options.clear(),
            "audio_mode" => cur.audio = Audio::Transcode,
            "audio_tracks" => cur.audio_tracks = core::AudioTracks::First,
            "audio_codec" => cur.audio_codec = core::AudioCodec::Auto,
            "audio_kbps" => cur.audio_kbps = base.audio_kbps,
            "audio_mixdown" => cur.audio_mixdown = core::AudioMixdown::Original,
            "audio_sample_rate" => cur.audio_sample_rate = 0,
            "audio_gain" => cur.audio_gain_db = 0.,
            "audio_normalize" => cur.audio_normalize = false,
            "audio_compress" => cur.audio_compress = false,
            "audio_remove_vocals" => cur.audio_remove_vocals = false,
            "audio_delay_ms" => cur.audio_delay_ms = 0,
            "audio_fade" => {
                cur.audio_fade_in = 0.;
                cur.audio_fade_out = 0.;
            }
            "audio_trim_silence" => {
                cur.audio_trim_silence = false;
                cur.audio_silence_threshold_db = -40.;
            }
            "subtitles" => cur.subtitles = core::Subtitles::None,
            "subtitle_burn_in" => {
                cur.subtitle_burn_in.clear();
                cur.subtitle_font_size = 0;
                cur.subtitle_margin_v = 0;
            }
            "subtitle_embed" => cur.subtitle_embed_path.clear(),
            "watermark" => {
                cur.watermark_path.clear();
                cur.watermark_margin_px = 16;
                cur.watermark_opacity = 0.75;
                cur.watermark_scale_percent = 15;
            }
            "text_watermark" => {
                cur.text_watermark.clear();
                cur.text_watermark_position = core::WatermarkPosition::BottomRight;
                cur.text_watermark_font_size = 36;
                cur.text_watermark_color = "#FFFFFF".into();
                cur.text_watermark_opacity = 0.85;
                cur.text_watermark_margin_px = 24;
            }
            "blur_region" => cur.blur_region = None,
            "video_fade" => {
                cur.video_fade_in = 0.;
                cur.video_fade_out = 0.;
            }
            "speed" => cur.speed = 1.0,
            "gif_palette" => cur.gif_palette = core::GifPalette::Diff,
            "pdf_action" => cur.pdf.action = base.pdf.action,
            "pdf_compression" => cur.pdf.compression = base.pdf.compression,
            "pdf_quality" => cur.pdf.jpeg_quality = base.pdf.jpeg_quality,
            "pdf_max_dim" => cur.pdf.max_image_dim = 0,
            "pdf_pages" => cur.pdf.page_range.clear(),
            "pdf_pages_per_file" => cur.pdf.pages_per_file = base.pdf.pages_per_file,
            "pdf_dpi" => cur.pdf.dpi = base.pdf.dpi,
            "pdf_image_format" => cur.pdf.image_format = base.pdf.image_format,
            "pdf_page_layout" => {
                cur.pdf.page_size = base.pdf.page_size;
                cur.pdf.orientation = base.pdf.orientation;
                cur.pdf.margin_pt = 0.0;
            }
            "pdf_rotation" => cur.pdf.rotation = base.pdf.rotation,
            "pdf_watermark" => cur.pdf.watermark_text.clear(),
            "pdf_page_numbers" => cur.pdf.page_numbers = false,
            _ => {}
        }
        self.load_editor(window, cx);
        cx.notify();
    }

    pub(super) fn modified_summary_strip(
        &self,
        mods: &[ModifiedParam],
        show_media_tabs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let has_mods = !mods.is_empty();
        let scope_key = (self.mode, self.scope());
        // Snapshot the last non-empty modified items & measured outer height scoped by (mode, scope)
        // so collapsing never flashes "0 modified" / empties chips, and switching modes never replays
        // stale chips from the previous mode.
        let snapshot_state =
            window.use_keyed_state("trial-modified-summary-snapshot", cx, |_, _| {
                std::rc::Rc::new(std::cell::RefCell::new((
                    scope_key,
                    Vec::<ModifiedParam>::new(),
                    72.0f32,
                )))
            });
        let snapshot_rc = snapshot_state.read(cx).clone();
        {
            let mut snap = snapshot_rc.borrow_mut();
            if snap.0 != scope_key {
                snap.0 = scope_key;
                snap.1.clear();
                snap.2 = 72.0;
            }
            if has_mods {
                snap.1 = mods.to_vec();
            }
        }
        let Some((progress, content_alpha, _)) =
            motion::collapse_progress("trial-modified-summary-collapse", has_mods, window, cx)
        else {
            snapshot_rc.borrow_mut().2 = 72.0;
            return None;
        };

        let display_mods = if has_mods {
            mods.to_vec()
        } else {
            snapshot_rc.borrow().1.clone()
        };
        if display_mods.is_empty() {
            return None;
        }
        let interactive = has_mods && !self.busy();
        let dark = cx.theme().mode.is_dark();
        let count = display_mods.len();
        let chip_bg = if dark {
            gpui_kit::white().opacity(0.07)
        } else {
            gpui_kit::white().opacity(0.75)
        };
        let chip_border = if dark {
            gpui_kit::white().opacity(0.14)
        } else {
            cx.theme().primary.opacity(0.24)
        };

        let mut chips = div().flex().flex_wrap().gap(px(5.)).min_w_0();
        for (i, item) in display_mods.iter().enumerate() {
            let key = item.key;
            let tab = item.tab;
            let jump_enabled = interactive
                && ((show_media_tabs && self.param_tab != tab)
                    || self.section_for_param_key(key).is_some());
            chips = chips.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded_full()
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chip_border)
                    .child(
                        div()
                            .id(("trial-mod-jump", i))
                            .h_full()
                            .px(px(6.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .caption()
                            .text_color(cx.theme().foreground)
                            .when(jump_enabled, |el| {
                                el.cursor_pointer()
                                    .hover(|s| {
                                        s.bg(cx.theme().primary.opacity(if dark {
                                            0.18
                                        } else {
                                            0.11
                                        }))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if show_media_tabs {
                                            this.param_tab = tab;
                                        }
                                        if let Some(sec) = this.section_for_param_key(key) {
                                            this.expanded_sections.insert(sec);
                                        }
                                        cx.notify();
                                    }))
                            })
                            .child(item.label.clone()),
                    )
                    .child(
                        div()
                            .id(("trial-mod-reset", i))
                            .size(px(18.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .caption()
                            .text_color(cx.theme().muted_foreground)
                            .when(interactive, |el| {
                                el.cursor_pointer()
                                    .hover(|s| {
                                        s.bg(cx.theme().danger.opacity(if dark {
                                            0.22
                                        } else {
                                            0.14
                                        }))
                                        .text_color(cx.theme().danger)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.reset_single_param(key, window, cx);
                                    }))
                            })
                            .child("×"),
                    ),
            );
        }

        let measure_rc = snapshot_rc.clone();
        let summary_box = div()
            .id("trial-modified-summary")
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(Space::CONTROL)
            .rounded(Radius::CONTROL)
            .bg(cx.theme().primary.opacity(if dark { 0.08 } else { 0.055 }))
            .border_1()
            .border_color(cx.theme().primary.opacity(if dark { 0.22 } else { 0.18 }))
            .opacity(content_alpha)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(3.))
                                    .h(px(11.))
                                    .rounded_full()
                                    .bg(cx.theme().primary),
                            )
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().primary)
                                    .child(if self.english {
                                        format!("{count} modified")
                                    } else {
                                        format!("已修改 {count} 项")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("trial-mod-reset-all")
                            .caption()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .text_color(cx.theme().muted_foreground)
                            .when(interactive, |el| {
                                el.cursor_pointer()
                                    .hover(|s| {
                                        s.bg(if dark {
                                            gpui_kit::white().opacity(0.08)
                                        } else {
                                            cx.theme().primary.opacity(0.10)
                                        })
                                        .text_color(cx.theme().foreground)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_current_settings(window, cx);
                                    }))
                            })
                            .child(self.text("全部还原", "Reset all")),
                    ),
            )
            .child(chips)
            .when(has_mods && progress >= 0.995, |el| {
                // Record exact rendered height while fully open so the collapse animation starts
                // from the exact pixel height without any first-frame jump.
                el.child(
                    gpui_kit::canvas(
                        move |bounds, _, _| {
                            let h = f32::from(bounds.size.height);
                            if h > 20.0 {
                                measure_rc.borrow_mut().2 = h;
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            });

        // Carry bottom spacing inside the strip itself so removing the node at progress==0
        // never snaps a parent flex gap.
        let spacing = f32::from(Space::CARD.to_pixels(window.rem_size()));
        if has_mods && progress >= 0.995 {
            Some(
                div()
                    .w_full()
                    .pb(Space::CARD)
                    .child(summary_box)
                    .into_any_element(),
            )
        } else {
            let measured = snapshot_rc.borrow().2.max(48.0);
            let total_h = (measured + spacing) * progress;
            Some(
                div()
                    .w_full()
                    .h(px(total_h))
                    .overflow_hidden()
                    .child(div().w_full().pb(Space::CARD).child(summary_box))
                    .into_any_element(),
            )
        }
    }
}
