use super::*;

pub(super) struct BatchRows {
    items: Rc<[(String, String, String)]>,
    list: gpui_kit::ListState,
}

impl BatchRows {
    fn new(items: Vec<(String, String, String)>) -> Self {
        let list = gpui_kit::ListState::new(items.len(), gpui_kit::ListAlignment::Top, px(120.));
        Self {
            items: items.into(),
            list,
        }
    }
    fn view(&self) -> impl IntoElement {
        let items = self.items.clone();
        gpui_kit::list(self.list.clone(), move |index, _, cx| {
            let (input, description, detail) = &items[index];
            div()
                .w_full()
                .min_w_0()
                .p(Space::CONTROL)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .body_text()
                        .child(selectable_text(("batch-row-in", index), input.clone())),
                )
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .body_text()
                        .child(selectable_text(
                            ("batch-row-desc", index),
                            description.clone(),
                        )),
                )
                .when(!detail.is_empty(), |row| {
                    row.child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .caption()
                            .text_color(cx.theme().muted_foreground)
                            .child(selectable_text(("batch-row-detail", index), detail.clone())),
                    )
                })
                .into_any_element()
        })
        .flex_1()
        .w_full()
        .min_h_0()
    }
}

pub(super) enum Content {
    Settings(Entity<SettingsPanel>),
    Presets,
    Preview,
    Hardware,
    Mcp,
    AiAssistant,
    Diagnostics,
    Summary,
    Help {
        title: &'static str,
        body: &'static str,
    },
    Review {
        batch: Option<PendingRun>,
        entries: BatchRows,
    },
    Report(u64, BatchRows),
}

pub(crate) struct WorkspaceSheet {
    content: Content,
    focus: FocusHandle,
    previous: FocusHandle,
    started: Instant,
    closing_from: Option<f32>,
    selection_scope: TextSelectionScopeId,
}

impl WorkspaceSheet {
    pub(in crate::workspace) fn selection_scope(&self) -> TextSelectionScopeId {
        self.selection_scope
    }

    pub(in crate::workspace) fn is_preview_theater(&self) -> bool {
        matches!(self.content, Content::Preview)
    }

    #[cfg(test)]
    pub(in crate::workspace) fn is_mcp(&self) -> bool {
        matches!(self.content, Content::Mcp)
    }

    pub(in crate::workspace) fn is_ai_assistant(&self) -> bool {
        matches!(self.content, Content::AiAssistant)
    }

    #[cfg(test)]
    pub(in crate::workspace) fn is_settings(&self) -> bool {
        matches!(self.content, Content::Settings(_))
    }

    fn opacity(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        match self.closing_from {
            Some(from) => from * (1. - motion::ease_exit(elapsed / (0.155 * from).max(0.001))),
            None => motion::ease_enter(elapsed / 0.220),
        }
    }
}

impl TrialWorkspace {
    pub(in crate::workspace) fn show_presets_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::Presets, window, cx);
    }

    pub(in crate::workspace) fn show_preview_theater(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::Preview, window, cx);
    }

    pub(in crate::workspace) fn show_hardware_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::Hardware, window, cx);
    }

    pub(in crate::workspace) fn show_mcp_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::Mcp, window, cx);
    }

    pub(in crate::workspace) fn show_ai_assistant_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::AiAssistant, window, cx);
    }

    pub(in crate::workspace) fn show_diagnostics_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(Content::Diagnostics, window, cx);
    }

    pub(super) fn show_sheet(
        &mut self,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // When replacing an already-open sheet (e.g. MCP status -> Settings), keep the original
        // pre-sheet focus handle so closing the new sheet restores focus cleanly to the workspace.
        let previous = self
            .sheet
            .as_ref()
            .filter(|s| s.closing_from.is_none())
            .map(|s| s.previous.clone())
            .or_else(|| window.focused(cx))
            .unwrap_or_else(|| self.focus.clone());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        TextSelection::clear(window, cx);
        let selection_scope = if matches!(content, Content::AiAssistant) {
            self.ai_assistant.selection_scope
        } else {
            TextSelectionScopeId::new()
        };
        self.sheet = Some(WorkspaceSheet {
            content,
            focus,
            previous,
            started: cx.background_executor().now(),
            closing_from: None,
            selection_scope,
        });
        cx.notify();
    }

    pub(in crate::workspace) fn review_batch(
        &mut self,
        batch: PendingRun,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entries = batch
            .requests
            .iter()
            .map(|request| {
                let directory = batch
                    .options
                    .directory
                    .clone()
                    .unwrap_or_else(|| request.input.with_file_name("FFCraft-output"));
                let destination =
                    core::output_name(&request.input, &batch.options.pattern, &request.settings)
                        .map(|name| format!("→ {}", core::display_path(&directory.join(name))))
                        .unwrap_or_else(|error| error);
                (
                    core::display_path(&request.input),
                    destination,
                    self.describe_settings(&request.settings),
                )
            })
            .collect();
        self.show_sheet(
            Content::Review {
                batch: Some(batch),
                entries: BatchRows::new(entries),
            },
            window,
            cx,
        );
    }

    fn describe_settings(&self, s: &Settings) -> String {
        let mut parts = vec![s.format.extension().to_uppercase()];
        if s.video_encoding() {
            let codec = if s.format == Format::Webm {
                core::VideoCodec::Vp9
            } else {
                s.codec
            };
            parts.push(codec.encoder().into());
            if s.hw_accel != core::HardwareAccel::Software {
                parts.push(format!("GPU:{:?}", s.hw_accel));
            }
            if s.encoder_preset != core::EncoderPreset::Medium {
                parts.push(s.encoder_preset.as_str().into());
            }
            if s.ten_bit {
                parts.push("10-bit".into());
            }
        }
        if s.stream_copy {
            parts.push(self.text("视频流复制", "Copy video stream").into());
        }
        if s.format == Format::Png {
            parts.push(format!(
                "{} {}",
                self.text("压缩级别", "Compression level"),
                s.png_level
            ));
        } else if s.video_encoding() || s.format.mode() == Mode::Image {
            match s.goal {
                Goal::Quality(q) => parts.push(format!("{} {q}", self.text("质量", "Quality"))),
                Goal::Bitrate(k) => parts.push(format!("{k} kb/s")),
                Goal::SourcePercent(p) => {
                    parts.push(format!("{} {p}%", self.text("源体积占比", "Source size")))
                }
                Goal::TargetMiB(m) => {
                    parts.push(format!("{} {m} MiB", self.text("目标", "Target")))
                }
                Goal::AudioBitrate => {}
            }
        }
        if s.format.audio_only() || (s.format.mode() != Mode::Image && s.format != Format::Gif) {
            let audio = if s.format.audio_only() {
                Audio::Transcode
            } else {
                s.audio
            };
            parts.push(match audio {
                Audio::Copy => self.text("复制音轨", "Copy audio").into(),
                Audio::Remove => self.text("移除音轨", "Remove audio").into(),
                Audio::Transcode if matches!(s.format, Format::Wav | Format::Flac) => {
                    self.text("无损音频", "Lossless audio").into()
                }
                Audio::Transcode => format!(
                    "{} {} kb/s",
                    self.text("音频转码", "Encode audio"),
                    s.audio_kbps
                ),
            });
        }
        if s.two_pass {
            parts.push(self.text("两遍编码", "Two-pass encoding").into());
        }
        if s.max_height > 0 || s.max_width > 0 {
            parts.push(format!(
                "{} {}×{}",
                self.text("尺寸上限", "Max size"),
                if s.max_width > 0 {
                    s.max_width.to_string()
                } else {
                    "auto".into()
                },
                if s.max_height > 0 {
                    s.max_height.to_string()
                } else {
                    "auto".into()
                }
            ));
        }
        if !s.crop.is_empty() {
            parts.push(format!(
                "{} {}/{}/{}/{}",
                self.text("裁剪", "Crop"),
                s.crop.top,
                s.crop.bottom,
                s.crop.left,
                s.crop.right
            ));
        }
        if s.auto_crop {
            parts.push(self.text("自动去黑边", "Auto crop").into());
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
            parts.push(format!("{} {ar}", self.text("画幅", "Aspect")));
        }
        if s.rotation != core::Rotation::None || s.flip_h || s.flip_v {
            parts.push(self.text("旋转/翻转", "Rotate/Flip").into());
        }
        if s.has_filter_edits() {
            parts.push(self.text("视频滤镜", "Video filters").into());
        }
        if s.blur_region.is_some_and(|r| r.is_active()) {
            parts.push(self.text("局部打码", "Blur mask").into());
        }
        if s.video_fade_in > 0.01 || s.video_fade_out > 0.01 {
            parts.push(self.text("画面淡入淡出", "Video fade").into());
        }
        if s.audio_normalize {
            parts.push("Loudnorm".into());
        }
        if s.audio_compress {
            parts.push(self.text("动态压缩", "Compressor").into());
        }
        if s.audio_remove_vocals {
            parts.push(self.text("消除人声", "Vocal removal").into());
        }
        if s.audio_delay_ms != 0 {
            parts.push(format!("A/V {:+}ms", s.audio_delay_ms));
        }
        if s.subtitles != core::Subtitles::None {
            parts.push(
                match s.subtitles {
                    core::Subtitles::BurnFirst => self.text("烧录内嵌字幕", "Burn embedded sub"),
                    _ => self.text("保留字幕", "Keep subtitles"),
                }
                .into(),
            );
        }
        if !s.subtitle_burn_in.trim().is_empty() {
            parts.push(self.text("外挂硬字幕", "Hardsub").into());
        }
        if !s.subtitle_embed_path.trim().is_empty() {
            parts.push(self.text("封装外挂软字幕", "Soft subtitle").into());
        }
        if !s.watermark_path.trim().is_empty() {
            parts.push(self.text("图片水印", "Image watermark").into());
        }
        if !s.text_watermark.trim().is_empty() {
            parts.push(self.text("文字水印", "Text watermark").into());
        }
        if (s.speed - 1.0).abs() > 0.005 {
            parts.push(format!("{:.2}×", s.speed));
        }
        if s.fps > 0 {
            if s.vfr_to_cfr {
                parts.push(format!("{} fps (CFR)", s.fps));
            } else {
                parts.push(format!("{} fps", s.fps));
            }
        }
        if !s.stream_copy {
            if s.colorspace_bt709 {
                parts.push("BT.709".into());
            }
            if s.alpha_split.is_active() {
                parts.push(self.text("透明通道拼合", "Alpha split").into());
            }
            if s.hdr_tonemap.is_active() {
                parts.push(self.text("HDR 色调映射", "HDR tonemap").into());
            }
            if s.builtin_look != core::libff::BuiltinLook::None {
                parts.push(self.text("色彩风格", "Film look").into());
            }
            if !s.lut_path.trim().is_empty() {
                parts.push("3D LUT".into());
            }
        }
        if s.audio == Audio::Transcode && s.audio_bit_depth != core::libff::AudioBitDepth::Auto {
            parts.push(
                match s.audio_bit_depth {
                    core::libff::AudioBitDepth::Bit16 => "16-bit PCM",
                    core::libff::AudioBitDepth::Bit24 => "24-bit PCM",
                    core::libff::AudioBitDepth::Float32 => "32-bit Float",
                    core::libff::AudioBitDepth::Auto => "Auto",
                }
                .into(),
            );
        }
        if s.audio == Audio::Transcode && s.audio_highpass_hz > 0 {
            parts.push(format!("HPF {}Hz", s.audio_highpass_hz));
        }
        if !s.preserve_cover_art {
            parts.push(self.text("移除封面", "Drop cover").into());
        }
        if !s.keep_chapters {
            parts.push(self.text("移除章节", "Drop chapters").into());
        }
        if s.format.mode() == Mode::Image {
            if s.webp_lossless && s.format == Format::Webp {
                parts.push(self.text("WebP 无损", "Lossless WebP").into());
            }
            if !s.image_bg_color.trim().is_empty() {
                parts.push(format!("BG {}", s.image_bg_color.trim()));
            }
            if s.texture.is_active() {
                parts.push(self.text("游戏贴图处理", "Texture ops").into());
            }
            if matches!(s.format, Format::Dds | Format::Ktx2) {
                let comp = match s.gpu_texture.compression {
                    core::libff::GpuTextureCompression::Bc1 => "BC1",
                    core::libff::GpuTextureCompression::Bc3 => "BC3",
                    core::libff::GpuTextureCompression::Bc4 => "BC4",
                    core::libff::GpuTextureCompression::Bc5 => "BC5",
                    core::libff::GpuTextureCompression::Rgba8 => "RGBA8",
                };
                parts.push(if s.gpu_texture.generate_mipmaps {
                    format!("{comp} + Mips")
                } else {
                    comp.into()
                });
            }
        }
        if s.image_target_kib > 0. {
            parts.push(format!(
                "{} {} KiB",
                self.text("体积上限", "Size limit"),
                s.image_target_kib
            ));
            if s.allow_image_resize {
                parts.push(self.text("允许缩小", "Allow resizing").into());
            }
        }
        if s.trim_start > 0. || s.trim_end.is_some() {
            let end = s
                .trim_end
                .map(timecode)
                .unwrap_or_else(|| self.text("片尾", "End").into());
            parts.push(format!("{} – {end}", timecode(s.trim_start)));
        }
        parts.push(
            if s.clear_metadata {
                self.text("清除元数据", "Strip metadata")
            } else {
                self.text("保留元数据", "Keep metadata")
            }
            .into(),
        );
        parts.join(" · ")
    }

    fn review_content(
        &self,
        entries: &BatchRows,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = entries.view();
        div()
            .flex()
            .flex_col()
            .h_full()
            .gap(Space::CONTROL)
            .child(format!(
                "{} · {}",
                self.text("文件数", "Files"),
                entries.items.len()
            ))
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(checkbox(
                        "batch-skip-confirm",
                        self.text("下次不再提示", "Skip future confirmations"),
                        !self.options.confirm,
                        false,
                        cx.listener(|this, checked: &bool, _, cx| {
                            if let Err(error) = this.update_options(|o| o.confirm = !*checked, cx) {
                                this.notice = error.to_string().into();
                            }
                        }),
                        window,
                        cx,
                    ))
                    .child(
                        action("batch-review-submit", Treatment::Primary, cx)
                            .label(self.text("确认并全部开始", "Confirm & Start All"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(WorkspaceSheet {
                                    content: Content::Review { batch, .. },
                                    closing_from: None,
                                    ..
                                }) = &mut this.sheet
                                    && let Some(batch) = batch.take()
                                {
                                    this.dismiss_sheet(cx);
                                    this.submit_batch(batch, window, cx);
                                }
                            })),
                    ),
            )
    }

    pub(in crate::workspace) fn open_report(
        &mut self,
        run: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sheet) = &self.sheet {
            if matches!(sheet.content,Content::Report(active,_) if active==run)
                && sheet.closing_from.is_none()
            {
                return;
            }
            if !matches!(sheet.content, Content::Report(..)) && sheet.closing_from.is_none() {
                self.suspended_sheet = self.sheet.take();
            }
        }
        self.report_queue.retain(|id| *id != run);
        let entries = self.result_rows(run);
        self.show_sheet(Content::Report(run, entries), window, cx);
    }

    pub(in crate::workspace) fn announce_reports(&mut self, cx: &mut Context<Self>) {
        if self.completed_runs.is_empty() {
            return;
        }
        while let Some(run) = self.completed_runs.pop_front() {
            let report = &self.reports[&run];
            let (done, failed, cancelled) = report.counts();
            if (done > 0 && self.options.notify_done)
                || (failed > 0 && self.options.notify_failed)
                || (cancelled > 0 && self.options.notify_cancelled)
            {
                cx.show_system_notification(gpui_kit::SystemNotification {
                    tag: format!("libff-run-{run}").into(),
                    title: format!(
                        "FFCraft · {} #{run}",
                        self.text("处理结果", "Batch results")
                    )
                    .into(),
                    body: report.summary(self.english).into(),
                    actions: Vec::new(),
                });
            }
            self.report_queue.push_back(run);
        }
        while self.reports.len() > 100 {
            let visible = self.sheet.as_ref().and_then(|s| match s.content {
                Content::Report(id, _) => Some(id),
                _ => None,
            });
            let expired = self.reports.iter().find(|(id, report)| {
                report.results.len() == report.expected
                    && Some(**id) != visible
                    && !self.report_queue.contains(id)
            });
            let Some((&id, _)) = expired else {
                break;
            };
            self.reports.remove(&id);
            cx.dismiss_system_notification(&format!("libff-run-{id}"));
        }
        cx.notify();
    }

    fn result_rows(&self, run: u64) -> BatchRows {
        let entries = self.reports[&run]
            .results
            .iter()
            .map(|(input, outcome)| {
                let description = match outcome {
                    Outcome::Completed {
                        output,
                        bytes,
                        warning,
                    } => format!(
                        "{} · {} · {}{}",
                        self.text("已完成", "Completed"),
                        file_size(*bytes),
                        core::display_path(output),
                        warning
                            .as_deref()
                            .map(|w| format!(" · ⚠ {w}"))
                            .unwrap_or_default()
                    ),
                    Outcome::Failed(error) => format!("{} · {error}", self.text("失败", "Failed")),
                    Outcome::Cancelled => self.text("已中断", "Cancelled").into(),
                };
                (core::display_path(input), description, String::new())
            })
            .collect();
        BatchRows::new(entries)
    }

    fn report_content(&self, run: u64, entries: &BatchRows) -> Div {
        let report = &self.reports[&run];
        let list = entries.view();
        div()
            .flex()
            .flex_col()
            .h_full()
            .gap(Space::CONTROL)
            .child(format!(
                "#{run} · {} · {:.1} s",
                report.summary(self.english),
                report.elapsed.as_secs_f64()
            ))
            .child(list)
    }

    pub(in crate::workspace) fn dismiss_sheet(&mut self, cx: &mut Context<Self>) {
        self.ai_assistant.agent_menu_open = false;
        self.close_ai_path_picker(cx);
        self.ai_assistant.renaming_session_id = None;
        if let Some(sheet) = self.sheet.as_mut()
            && sheet.closing_from.is_none()
        {
            if sheet.is_preview_theater() {
                self.on_preview_theater_closed();
            }
            if let Some(sheet) = self.sheet.as_mut() {
                let now = cx.background_executor().now();
                sheet.closing_from = Some(sheet.opacity(now));
                sheet.started = now;
            }
            cx.notify();
        }
    }

    #[inline(never)]
    fn presets_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let renaming = self.editing_preset_id.is_some();
        let customs: Vec<core::Preset> = self
            .custom_presets
            .iter()
            .filter(|p| p.mode == self.mode)
            .cloned()
            .collect();
        let list_scroll = scroll_handle("presets-list-scroll", window, cx);
        let mut list = div().flex().flex_col().gap(Space::CONTROL).w_full();
        if customs.is_empty() {
            list = list.child(
                div()
                    .p(Space::PANEL)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.45))
                    .bg(cx.theme().muted.opacity(0.28))
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.text(
                        "当前模式尚无自定义预设。在上方输入名称即可将当前参数保存为可复用方案。",
                        "No custom presets for this mode yet. Enter a name above to save current settings.",
                    )),
            );
        } else {
            for (idx, preset) in customs.into_iter().enumerate() {
                let id_apply = preset.clone();
                let id_update = preset.id.clone();
                let id_rename = preset.id.clone();
                let id_delete = preset.id.clone();
                let is_editing = self.editing_preset_id.as_deref() == Some(preset.id.as_str());
                let is_active = preset.settings == *self.current();
                let summary = self.describe_settings(&preset.settings);
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::TIGHT)
                        .p(Space::CARD)
                        .rounded(Radius::CONTROL)
                        .border_1()
                        .border_color(if is_editing {
                            cx.theme().ring
                        } else if is_active {
                            cx.theme().success.opacity(0.45)
                        } else {
                            cx.theme().border.opacity(0.55)
                        })
                        .bg(cx.theme().muted.opacity(0.32))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(Space::CONTROL)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .body_text()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(preset.label(self.english).to_owned()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(Space::TIGHT)
                                        .flex_shrink_0()
                                        .child(
                                            ui_button::compact_action(
                                                ("preset-apply", idx),
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("套用", "Apply"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.apply_preset(id_apply.clone(), window, cx);
                                                    this.dismiss_sheet(cx);
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui_button::compact_action(
                                                ("preset-update", idx),
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("更新", "Update"))
                                            .tooltip(self.text(
                                                "用当前处理参数覆盖此预设",
                                                "Overwrite this preset with current settings",
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.update_custom_preset_settings(
                                                        &id_update, cx,
                                                    );
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui_button::compact_action(
                                                ("preset-rename", idx),
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("改名", "Rename"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.begin_rename_preset(
                                                        id_rename.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui_button::compact_action(
                                                ("preset-del", idx),
                                                Treatment::SoftDanger,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("删除", "Delete"))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.delete_custom_preset(&id_delete, cx);
                                                }),
                                            ),
                                        )
                                        .when(is_active, |row| {
                                            row.child(
                                                Icon::default()
                                                    .data(include_bytes!(
                                                        "../assets/glisse/check.svg"
                                                    ))
                                                    .size(px(16.))
                                                    .flex_shrink_0()
                                                    .text_color(cx.theme().success),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .whitespace_normal()
                                .child(selectable_text(("preset-summary", idx), summary)),
                        ),
                );
            }
        }

        let name_editor = input_field(
            &self.preset_name_input,
            "trial.preset-name",
            Input::new(&self.preset_name_input)
                .id("trial.preset-name")
                .accessibility_id("trial.preset-name")
                .aria_label(self.text("预设名称", "Preset name"))
                .disabled(self.busy()),
            !self.busy(),
            window,
            cx,
        );
        let note_editor = input_field(
            &self.preset_note_input,
            "trial.preset-note",
            Input::new(&self.preset_note_input)
                .id("trial.preset-note")
                .accessibility_id("trial.preset-note")
                .aria_label(self.text("备注", "Note"))
                .disabled(self.busy()),
            !self.busy(),
            window,
            cx,
        );

        div()
            .flex()
            .flex_col()
            .h_full()
            .min_h_0()
            .gap(Space::CARD)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(Space::CONTROL)
                    .p(Space::CARD)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.55))
                    .bg(cx.theme().muted.opacity(0.24))
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(if renaming {
                                self.text("重命名自定义预设", "Rename custom preset")
                            } else {
                                self.text(
                                    "将当前参数保存为新预设",
                                    "Save current settings as preset",
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(Space::CONTROL)
                            .child(div().flex_1().min_w_0().child(name_editor))
                            .child(div().flex_1().min_w_0().child(note_editor)),
                    )
                    .when_some(self.preset_error.clone(), |el, err| {
                        el.child(div().caption().text_color(cx.theme().danger).child(err))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(Space::CONTROL)
                            .when(renaming, |row| {
                                row.child(
                                    action("preset-cancel-rename", Treatment::Secondary, cx)
                                        .label(self.text("取消重命名", "Cancel rename"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel_rename_preset(window, cx)
                                        })),
                                )
                            })
                            .child(
                                action("preset-submit-form", Treatment::Primary, cx)
                                    .accessibility_id("trial.preset-save-confirm")
                                    .label(if renaming {
                                        self.text("保存新名称", "Save name")
                                    } else {
                                        self.text("保存为新预设", "Save new preset")
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_preset_form(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .caption()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().muted_foreground)
                    .child(self.text("我的自定义预设", "My custom presets")),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("presets-list-viewport")
                            .size_full()
                            .pr(px(6.))
                            .overflow_y_scroll()
                            .track_scroll(&list_scroll)
                            .child(list),
                    )
                    .vertical_scrollbar(&list_scroll),
            )
    }

    #[inline(never)]
    fn hardware_content(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::white().opacity(0.04)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x4a5d7c)).opacity(0.05)
        };
        let card_border = if dark {
            gpui_kit::white().opacity(0.10)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x4a5d7c)).opacity(0.14)
        };
        let current_hw = self.current().hw_accel;
        let current_hw_label = match current_hw {
            core::HardwareAccel::Software => {
                self.text("CPU 软件编码（默认）", "CPU Software (default)")
            }
            core::HardwareAccel::Auto | core::HardwareAccel::MediaFoundation => self.text(
                "自动 GPU（失败自动回退 CPU）",
                "Auto GPU (safe CPU fallback)",
            ),
            core::HardwareAccel::Nvenc => self.text("优先 NVIDIA NVENC", "Prefer NVIDIA NVENC"),
            core::HardwareAccel::Amf => self.text("优先 AMD AMF", "Prefer AMD AMF"),
            core::HardwareAccel::VideoToolbox => {
                self.text("优先 Apple VideoToolbox", "Prefer Apple VideoToolbox")
            }
        };

        let mut backends = div().flex().flex_col().gap(px(6.));
        for (dev_idx, dev) in self.hardware_support.devices.iter().enumerate() {
            let (title, desc) = match dev.acceleration {
                core::libff::HardwareAcceleration::Nvenc => (
                    "NVIDIA NVENC",
                    self.text(
                        "支持 H.264 / H.265 / AV1 硬件编码，适用于具备 NVENC 单元的 NVIDIA 独立显卡",
                        "H.264 / H.265 / AV1 hardware encoding on supported NVIDIA GPUs",
                    ),
                ),
                core::libff::HardwareAcceleration::Amf => (
                    "AMD AMF",
                    self.text(
                        "支持 H.264 / H.265 / AV1 硬件编码，适用于 AMD Radeon 独显与核显",
                        "H.264 / H.265 / AV1 hardware encoding on supported AMD Radeon GPUs",
                    ),
                ),
                core::libff::HardwareAcceleration::MediaFoundation => (
                    "Windows MediaFoundation",
                    self.text(
                        "Windows 系统级硬件编码接口（H.264 / H.265），可作为 Intel / 混合显卡通用后备",
                        "Windows system hardware encoder interface (H.264 / H.265) for Intel or hybrid GPUs",
                    ),
                ),
                core::libff::HardwareAcceleration::VideoToolbox => (
                    "Apple VideoToolbox",
                    self.text(
                        "macOS / iOS 系统原生硬件编解码引擎（H.264 / H.265），支持 Apple Silicon 极速低功耗导出",
                        "Native macOS / iOS hardware encoder (H.264 / H.265) for fast, low-power Apple Silicon exports",
                    ),
                ),
                core::libff::HardwareAcceleration::Software => (
                    self.text("CPU 软件引擎", "CPU Software Engine"),
                    self.text(
                        "内置 libx264 / libx265 / libvpx-vp9 / libaom-av1，画质压缩率最佳且支持两遍编码",
                        "Built-in libx264 / libx265 / libvpx-vp9 / libaom-av1 for best quality and 2-pass",
                    ),
                ),
                _ => (
                    dev.name.as_str(),
                    self.text("系统硬件加速后端", "System hardware acceleration backend"),
                ),
            };
            backends = backends.child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .px(Space::CONTROL)
                    .py(px(8.))
                    .rounded(Radius::CONTROL)
                    .bg(card_bg)
                    .border_1()
                    .border_color(card_border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w_0()
                            .child(
                                div()
                                    .body_text()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title.to_owned()),
                            )
                            .child(
                                div()
                                    .caption()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(selectable_text(("hw-backend-desc", dev_idx), desc)),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .caption()
                            .bg(if dev.available {
                                cx.theme().success.opacity(0.16)
                            } else {
                                cx.theme().muted.opacity(0.6)
                            })
                            .text_color(if dev.available {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(if dev.available {
                                self.text("引擎已集成", "Integrated")
                            } else {
                                self.text("不可用", "Unavailable")
                            }),
                    ),
            );
        }

        let scroll = scroll_handle("hardware-sheet-scroll", window, cx);
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .id("hardware-sheet-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .pr(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(Space::CARD)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .p(Space::CARD)
                                    .rounded(Radius::CONTROL)
                                    .bg(cx.theme().primary.opacity(if dark { 0.10 } else { 0.06 }))
                                    .border_1()
                                    .border_color(cx.theme().primary.opacity(if dark {
                                        0.24
                                    } else {
                                        0.18
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(Space::TIGHT)
                                            .child(
                                                div()
                                                    .size(px(8.))
                                                    .rounded_full()
                                                    .bg(if self.has_hardware_encoder {
                                                        cx.theme().success
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .body_text()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(if self.has_hardware_encoder {
                                                        self.text(
                                                            "已启用 GPU 硬件编码通道支持",
                                                            "GPU hardware encoding backends enabled",
                                                        )
                                                    } else {
                                                        self.text(
                                                            "当前仅启用 CPU 软件编码引擎",
                                                            "Running CPU software encoding only",
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .caption()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(selectable_text(
                                                "hw-overview-desc",
                                                self.text(
                                                    "此标识表示内置 libff 引擎已集成 Windows GPU 硬编码能力（实际加速效果取决于本机显卡驱动及当前选择的编码器）。解码与实时滤镜预览默认使用软件管线以保证 1:1 画质一致。",
                                                    "This badge indicates that the built-in libff engine ships with Windows GPU hardware encoder support (actual acceleration depends on your GPU driver and chosen codec). Decoding and live filter preview run in software for 1:1 WYSIWYG accuracy.",
                                                ),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .caption()
                                            .pt(px(2.))
                                            .text_color(cx.theme().foreground)
                                            .child(selectable_text(
                                                "hw-current-mode",
                                                format!(
                                                    "{}{}",
                                                    self.text("当前任务设置：", "Current task mode: "),
                                                    current_hw_label
                                                ),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .caption()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(cx.theme().muted_foreground)
                                            .child(self.text(
                                                "已集成的编码后端",
                                                "Integrated encoder backends",
                                            )),
                                    )
                                    .child(backends),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .p(Space::CARD)
                                    .rounded(Radius::CONTROL)
                                    .bg(card_bg)
                                    .border_1()
                                    .border_color(card_border)
                                    .child(
                                        div()
                                            .caption()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(self.text(
                                                "如何切换与自动回退机制",
                                                "How to switch & safe fallback",
                                            )),
                                    )
                                    .child(
                                        div()
                                            .caption()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(selectable_text(
                                                "hw-fallback-notes",
                                                self.text(
                                                    "• 在「处理参数 → 常用 → 编码器与封装 → 硬件加速」中可随时切换 CPU / 自动 GPU / NVENC / AMF。\n• 选择「自动 GPU」时，引擎会按 NVENC → AMF → MediaFoundation 顺序尝试硬编码；若本机显卡或当前格式不支持，会自动平滑回退到 CPU 软件编码，不会导致任务失败。\n• 建议：追求高画质与更小体积选 CPU（默认）；批量处理大视频追求极速导出选「自动 GPU」。",
                                                    "• Switch between CPU / Auto GPU / NVENC / AMF under Parameters → Main → Encoder & container → Hardware.\n• In Auto GPU mode, libff tries NVENC → AMF → MediaFoundation and safely falls back to CPU software encoding if unsupported.\n• Tip: Use CPU (default) for maximum compression efficiency, or Auto GPU for fast batch exports.",
                                                ),
                                            )),
                                    ),
                            ),
                    ),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    #[inline(never)]
    fn mcp_content(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::white().opacity(0.035)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.035)
        };
        let card_border = cx.theme().border;
        let overview = &self.mcp_overview;
        let (dot_color, status_title, status_desc) = match overview.summary {
            core::McpConnectionSummary::Busy => (
                cx.theme().primary,
                self.text("MCP 正在处理 AI 任务", "MCP is actively processing a task"),
                self.text(
                    "外部 AI 客户端已接入并正在调用本机媒体处理管线，任务完成后将自动恢复空闲状态。",
                    "A connected AI client is running a media tool in-process; status returns to idle when finished.",
                ),
            ),
            core::McpConnectionSummary::Connected => (
                cx.theme().success,
                self.text("MCP 已连接", "MCP Connected"),
                self.text(
                    "至少有一个 AI 客户端会话正在运行并保持实时心跳。你可以直接在 AI 客户端用自然语言下达音视频与图片处理指令。",
                    "One or more AI client sessions are live with active heartbeats. Send plain-language media requests directly from your AI client.",
                ),
            ),
            core::McpConnectionSummary::Standby => (
                cx.theme().warning,
                self.text("MCP 待机就绪（已配置客户端）", "MCP Standby (Clients Configured)"),
                self.text(
                    "已检测到本机 AI 客户端完成接入配置，当客户端启动并向 FFCraft 发起请求时，此处和右下角状态会自动亮起绿灯。",
                    "Detected configured AI client(s). Status lights up green automatically as soon as the client starts an MCP session.",
                ),
            ),
            core::McpConnectionSummary::Disconnected => (
                cx.theme().muted_foreground,
                self.text("MCP 未连接", "MCP Not Connected"),
                self.text(
                    "当前没有活跃的 AI 客户端连接。前往「设置 → AI / MCP 与 CLI」可一键写入 Claude Desktop、Cursor、Windsurf 或复制通用配置。",
                    "No active AI client sessions detected. Open Settings → AI / MCP & CLI for one-click setup with Claude Desktop, Cursor, Windsurf, or Codex.",
                ),
            ),
            core::McpConnectionSummary::Unavailable => (
                cx.theme().muted_foreground,
                self.text("未检测到 ffc.exe 服务程序", "ffc.exe Server Not Found"),
                self.text(
                    "当前程序目录中未找到同目录的 ffc.exe（Windows 便携发布包默认自带）。请确认发布文件完整。",
                    "ffc.exe was not found next to this executable (bundled automatically in release packages).",
                ),
            ),
        };

        let mut sessions_col = div().flex().flex_col().gap(px(6.));
        if overview.sessions.is_empty() {
            sessions_col = sessions_col.child(
                div()
                    .px(Space::CONTROL)
                    .py(px(10.))
                    .rounded(Radius::CONTROL)
                    .bg(card_bg)
                    .border_1()
                    .border_color(card_border)
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .child(selectable_text(
                        "mcp-empty-sessions",
                        self.text(
                            "暂无活跃会话。启动已接入的 AI 客户端后，实时会话信息会自动显示在这里。",
                            "No live sessions right now. Start a configured AI client to see live session details here.",
                        ),
                    )),
            );
        } else {
            for (sess_idx, sess) in overview.sessions.iter().enumerate() {
                let busy = sess.state == core::McpSessionState::Busy || sess.active_tool.is_some();
                let badge_text = if let Some(tool) = sess.active_tool.as_deref() {
                    if self.english {
                        format!("Running: {tool}")
                    } else {
                        format!("运行中: {tool}")
                    }
                } else {
                    self.text("已连接", "Connected").to_owned()
                };
                let subtitle = if self.english {
                    format!(
                        "PID {} · Protocol {} · {} calls completed",
                        sess.pid,
                        if sess.protocol_version.is_empty() {
                            "MCP"
                        } else {
                            &sess.protocol_version
                        },
                        sess.calls_completed
                    )
                } else {
                    format!(
                        "进程 {} · 协议 {} · 已完成 {} 次调用",
                        sess.pid,
                        if sess.protocol_version.is_empty() {
                            "MCP"
                        } else {
                            &sess.protocol_version
                        },
                        sess.calls_completed
                    )
                };
                sessions_col = sessions_col.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::CONTROL)
                        .px(Space::CONTROL)
                        .py(px(8.))
                        .rounded(Radius::CONTROL)
                        .bg(card_bg)
                        .border_1()
                        .border_color(card_border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .min_w_0()
                                .child(
                                    div()
                                        .body_text()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(sess.display_client()),
                                )
                                .child(
                                    div()
                                        .caption()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(selectable_text(
                                            ("mcp-sess-sub", sess_idx),
                                            subtitle,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(if busy {
                                    cx.theme().primary.opacity(0.18)
                                } else {
                                    cx.theme().success.opacity(0.16)
                                })
                                .text_color(if busy {
                                    cx.theme().primary
                                } else {
                                    cx.theme().success
                                })
                                .child(badge_text),
                        ),
                );
            }
        }

        let mut clients_col = div().flex().flex_col().gap(px(6.));
        for (client_idx, client) in overview.clients.iter().enumerate() {
            clients_col = clients_col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .px(Space::CONTROL)
                    .py(px(7.))
                    .rounded(Radius::CONTROL)
                    .bg(card_bg)
                    .border_1()
                    .border_color(card_border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .min_w_0()
                            .child(div().body_text().font_weight(FontWeight::MEDIUM).child(
                                if self.english {
                                    client.name_en
                                } else {
                                    client.name_zh
                                },
                            ))
                            .child(
                                div()
                                    .caption()
                                    .text_color(cx.theme().muted_foreground)
                                    .whitespace_normal()
                                    .child(selectable_text(
                                        ("mcp-client-path", client_idx),
                                        core::display_path(&client.config_path),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .caption()
                            .bg(if client.configured {
                                cx.theme().success.opacity(0.16)
                            } else {
                                cx.theme().muted.opacity(0.6)
                            })
                            .text_color(if client.configured {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(if client.configured {
                                self.text("已配置", "Configured")
                            } else {
                                self.text("未配置", "Not configured")
                            }),
                    ),
            );
        }

        let mcp_json_copy = core::find_mcp_server_executable(
            self.cached_desktop_exe
                .as_deref()
                .or(self.cached_cli_path.as_deref()),
        )
        .map(|mcp_bin| {
            serde_json::to_string_pretty(&serde_json::json!({
                "mcpServers": {
                    "ffcraft": {
                        "command": core::display_path(&mcp_bin),
                        "args": []
                    }
                }
            }))
            .unwrap_or_default()
        });

        let scroll = scroll_handle("mcp-sheet-scroll", window, cx);
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(Space::CONTROL)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("mcp-sheet-body")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .pr(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(Space::CARD)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .p(Space::CARD)
                                            .rounded(Radius::CONTROL)
                                            .bg(cx.theme().primary.opacity(if dark {
                                                0.10
                                            } else {
                                                0.06
                                            }))
                                            .border_1()
                                            .border_color(cx.theme().primary.opacity(if dark {
                                                0.24
                                            } else {
                                                0.18
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(Space::TIGHT)
                                                    .child(
                                                        div()
                                                            .size(px(8.))
                                                            .rounded_full()
                                                            .bg(dot_color),
                                                    )
                                                    .child(
                                                        div()
                                                            .body_text()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(status_title),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .caption()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(selectable_text(
                                                        "mcp-status-desc",
                                                        status_desc,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .caption()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(self.text(
                                                        "实时活跃会话",
                                                        "Active MCP Sessions",
                                                    )),
                                            )
                                            .child(sessions_col),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .caption()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(if self.english {
                                                                format!(
                                                                    "Recent MCP Tool Logs ({})",
                                                                    self.mcp_events.len()
                                                                )
                                                            } else {
                                                                format!(
                                                                    "最近 MCP 调用日志 ({})",
                                                                    self.mcp_events.len()
                                                                )
                                                            }),
                                                    )
                                                    .when(!self.mcp_events.is_empty(), |row| {
                                                        row.child(
                                                            ui_button::button("mcp-sheet-clear-logs")
                                                                .ghost()
                                                                .h(px(22.))
                                                                .px(px(6.))
                                                                .caption()
                                                                .text_color(cx.theme().muted_foreground)
                                                                .label(self.text("清空日志", "Clear"))
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.clear_mcp_events_async(cx);
                                                                })),
                                                        )
                                                    }),
                                            )
                                            .child(if self.mcp_events.is_empty() {
                                                div()
                                                    .px(Space::CONTROL)
                                                    .py(px(10.))
                                                    .rounded(Radius::CONTROL)
                                                    .bg(card_bg)
                                                    .border_1()
                                                    .border_color(card_border)
                                                    .caption()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(selectable_text(
                                                        "mcp-logs-empty",
                                                        self.text(
                                                            "暂无 MCP 调用日志。通过 FFCraft AI 或外部客户端调用工具后，日志将实时显示于此。",
                                                            "No MCP logs yet. Tool calls from FFCraft AI or external clients appear here live.",
                                                        ),
                                                    ))
                                            } else {
                                                let mut log_col = div().flex().flex_col().gap(px(5.));
                                                for (ev_idx, ev) in
                                                    self.mcp_events.iter().rev().take(25).enumerate()
                                                {
                                                    let badge_color = if ev.ok {
                                                        cx.theme().success
                                                    } else {
                                                        cx.theme().danger
                                                    };
                                                    let client_name = if ev.client.is_empty() {
                                                        "MCP"
                                                    } else {
                                                        ev.client.as_str()
                                                    };
                                                    let ts_label =
                                                        crate::ai_history::format_timestamp(
                                                            ev.timestamp_unix_ms,
                                                        );
                                                    log_col = log_col.child(
                                                        div()
                                                            .px(Space::CONTROL)
                                                            .py(px(7.))
                                                            .rounded(Radius::CONTROL)
                                                            .bg(card_bg)
                                                            .border_1()
                                                            .border_color(card_border)
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(2.))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .gap(px(6.))
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .items_center()
                                                                            .gap(px(6.))
                                                                            .min_w_0()
                                                                            .child(
                                                                                div()
                                                                                    .caption()
                                                                                    .font_weight(
                                                                                        FontWeight::SEMIBOLD,
                                                                                    )
                                                                                    .text_color(
                                                                                        badge_color,
                                                                                    )
                                                                                    .child(if ev.ok {
                                                                                        "[OK]"
                                                                                    } else {
                                                                                        "[ERR]"
                                                                                    }),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .caption()
                                                                                    .font_family(
                                                                                        cx.theme()
                                                                                            .mono_font_family
                                                                                            .clone(),
                                                                                    )
                                                                                    .text_color(
                                                                                        cx.theme()
                                                                                            .primary,
                                                                                    )
                                                                                    .truncate()
                                                                                    .child(selectable_text(
                                                                                        ("mcp-ev-tool", ev_idx),
                                                                                        ev.tool.clone(),
                                                                                    )),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .caption()
                                                                            .flex_none()
                                                                            .text_color(
                                                                                cx.theme()
                                                                                    .muted_foreground,
                                                                            )
                                                                            .child(selectable_text(
                                                                                ("mcp-ev-meta", ev_idx),
                                                                                format!(
                                                                                    "{client_name} · {}ms · {ts_label}",
                                                                                    ev.duration_ms
                                                                                ),
                                                                            )),
                                                                    ),
                                                            )
                                                            .when(!ev.summary.is_empty(), |card| {
                                                                card.child(
                                                                    div()
                                                                        .caption()
                                                                        .text_color(
                                                                            cx.theme()
                                                                                .foreground
                                                                                .opacity(0.86),
                                                                        )
                                                                        .whitespace_normal()
                                                                        .child(selectable_text(
                                                                            ("mcp-ev-sum", ev_idx),
                                                                            ev.summary.clone(),
                                                                        )),
                                                                )
                                                            })
                                                            .when(
                                                                !ev.output_preview.is_empty(),
                                                                |card| {
                                                                    card.child(
                                                                        div()
                                                                            .font_family(
                                                                                cx.theme()
                                                                                    .mono_font_family
                                                                                    .clone(),
                                                                            )
                                                                            .text_size(scaled_px(
                                                                                10.5,
                                                                            ))
                                                                            .text_color(
                                                                                cx.theme()
                                                                                    .muted_foreground,
                                                                            )
                                                                            .whitespace_normal()
                                                                            .child(selectable_text(
                                                                                ("mcp-ev-out", ev_idx),
                                                                                ev.output_preview
                                                                                    .clone(),
                                                                            )),
                                                                    )
                                                                },
                                                            ),
                                                    );
                                                }
                                                log_col
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .caption()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(self.text(
                                                        "已检测的本机 AI 客户端配置",
                                                        "Detected Local AI Client Configs",
                                                    )),
                                            )
                                            .child(clients_col),
                                    ),
                            ),
                    )
                    .vertical_scrollbar(&scroll),
            )
            .child(
                div()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(card_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .child(
                                action("mcp-sheet-refresh", Treatment::Secondary, cx)
                                    .label(self.text("刷新状态", "Refresh"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_mcp_overview(cx);
                                        this.refresh_mcp_events_async(cx);
                                    })),
                            )
                            .when_some(mcp_json_copy, |row, json_text| {
                                row.child(
                                    action("mcp-sheet-copy-json", Treatment::Secondary, cx)
                                        .label(self.text("复制 MCP JSON", "Copy MCP JSON"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                json_text.clone(),
                                            ));
                                            this.notice = UiMessage::translated(
                                                "已复制 MCP 配置 JSON，可直接粘贴至 AI 客户端",
                                                "Copied MCP JSON config to clipboard",
                                            );
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        action("mcp-sheet-open-settings", Treatment::Primary, cx)
                            .label(self.text("打开 AI / MCP 设置", "Open AI / MCP Settings"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_mcp_settings(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn diagnostics_content(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let scroll = scroll_handle("diagnostics-sheet-scroll", window, cx);
        let invalid_fields = self.invalid_field_entries();
        let failed_rows = self.failed_rows_in_mode();
        let full_notice = self.notice.text(self.english).to_owned();
        let editor_error = self.editor_error.clone();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let sub_bg = cx.theme().muted.opacity(0.32);

        let mut report_lines = Vec::new();
        if let Some(err) = editor_error.as_deref() {
            report_lines.push(format!("[Parameter Error] {err}"));
        }
        for (_, label, reason) in &invalid_fields {
            report_lines.push(format!("  - {label}: {reason}"));
        }
        for (_, name, err) in &failed_rows {
            report_lines.push(format!("[Failed File] {name}: {err}"));
        }
        if !full_notice.is_empty() {
            report_lines.push(format!("[Status] {full_notice}"));
        }
        let copy_text = if report_lines.is_empty() {
            self.footer_status()
        } else {
            report_lines.join("\n")
        };

        let mut body = div().flex().flex_col().gap(Space::CARD).w_full().min_w_0();

        if !invalid_fields.is_empty() || editor_error.is_some() {
            let mut card = div()
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .p(Space::CARD)
                .rounded(Radius::CONTROL)
                .border_1()
                .border_color(cx.theme().danger.opacity(0.45))
                .bg(cx.theme().danger.opacity(0.06))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .flex_none()
                                .bg(cx.theme().danger),
                        )
                        .child(
                            div()
                                .body_text()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().danger)
                                .child(self.text(
                                    "参数校验错误（请修正后开始处理）",
                                    "Parameter validation errors",
                                )),
                        ),
                );
            if invalid_fields.is_empty()
                && let Some(err) = editor_error
            {
                card = card.child(
                    div()
                        .caption()
                        .text_color(cx.theme().foreground)
                        .whitespace_normal()
                        .child(selectable_text("diag-editor-err", err)),
                );
            } else {
                for (field_idx, label, reason) in invalid_fields {
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(Space::CONTROL)
                            .p(Space::CONTROL)
                            .rounded(Radius::CONTROL)
                            .bg(cx.theme().background.opacity(0.55))
                            .border_1()
                            .border_color(border.opacity(0.5))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .caption()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .caption()
                                            .text_color(cx.theme().danger)
                                            .whitespace_normal()
                                            .child(selectable_text(
                                                ("diag-field-reason", field_idx),
                                                reason,
                                            )),
                                    ),
                            )
                            .child(
                                ui_button::compact_action(
                                    ("diag-loc-field", field_idx),
                                    Treatment::Secondary,
                                    cx,
                                )
                                .flex_shrink_0()
                                .caption()
                                .label(self.text("定位此参数 →", "Locate →"))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.locate_invalid_field(field_idx, window, cx);
                                    },
                                )),
                            ),
                    );
                }
            }
            body = body.child(card);
        }

        if !failed_rows.is_empty() {
            let mut card = div()
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .p(Space::CARD)
                .rounded(Radius::CONTROL)
                .border_1()
                .border_color(cx.theme().danger.opacity(0.4))
                .bg(sub_bg)
                .child(
                    div()
                        .caption()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().danger)
                        .child(if self.english {
                            format!("Failed tasks ({})", failed_rows.len())
                        } else {
                            format!("处理失败的任务（{} 项）", failed_rows.len())
                        }),
                );
            for (row_id, name, err) in failed_rows {
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::TIGHT)
                        .p(Space::CONTROL)
                        .rounded(Radius::CONTROL)
                        .bg(cx.theme().background.opacity(0.55))
                        .border_1()
                        .border_color(border.opacity(0.5))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(Space::CONTROL)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .body_text()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(Space::TIGHT)
                                        .flex_shrink_0()
                                        .child(
                                            ui_button::compact_action(
                                                ("diag-loc-row", row_id),
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("定位文件", "Locate"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.locate_failed_row(
                                                        row_id, false, window, cx,
                                                    );
                                                }),
                                            ),
                                        )
                                        .child(
                                            ui_button::compact_action(
                                                ("diag-detail-row", row_id),
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .caption()
                                            .label(self.text("查看详情", "Details"))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.locate_failed_row(
                                                        row_id, true, window, cx,
                                                    );
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .caption()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(cx.theme().danger)
                                .whitespace_normal()
                                .child(selectable_text(("diag-row-err", row_id), err)),
                        ),
                );
            }
            body = body.child(card);
        }

        let status_body = if !full_notice.is_empty() {
            full_notice
        } else {
            self.footer_status()
        };
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(Space::TIGHT)
                .p(Space::CARD)
                .rounded(Radius::CONTROL)
                .border_1()
                .border_color(border.opacity(0.6))
                .bg(sub_bg)
                .child(
                    div()
                        .caption()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(self.text("当前状态与最近消息", "Current status & notice")),
                )
                .child(
                    div()
                        .body_text()
                        .whitespace_normal()
                        .child(selectable_text("diag-status-body", status_body)),
                ),
        );

        div()
            .flex()
            .flex_col()
            .gap(Space::CONTROL)
            .size_full()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("diagnostics-sheet-body")
                            .track_scroll(&scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .pr(px(6.))
                            .child(body),
                    )
                    .child(scroll_edges(
                        scroll.clone(),
                        Surface::Sheet
                            .background(cx)
                            .as_solid()
                            .unwrap_or(cx.theme().colors.list),
                    ))
                    .vertical_scrollbar(&scroll),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(Space::TIGHT)
                    .pt(Space::TIGHT)
                    .border_t_1()
                    .border_color(border.opacity(0.55))
                    .child(
                        ui_button::compact_action("diag-copy-all", Treatment::Secondary, cx)
                            .h(px(30.))
                            .px(px(12.))
                            .caption()
                            .icon(IconName::Copy)
                            .label(self.text("复制完整信息", "Copy details"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                                this.notice = UiMessage::translated(
                                    "已复制状态与错误诊断信息",
                                    "Copied diagnostics to clipboard",
                                );
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn render_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if self.sheet.is_none()
            && self.details.is_none()
            && !self.closing
            && let Some(run) = self.report_queue.pop_front()
        {
            self.open_report(run, window, cx);
        }
        let sheet = self.sheet.as_ref()?;
        let now = cx.background_executor().now();
        let alpha = sheet.opacity(now);
        if sheet.closing_from.is_some() && alpha <= 0. {
            TextSelection::clear(window, cx);
            self.sheet.take()?.previous.focus(window, cx);
            if let Some(previous) = self.suspended_sheet.take() {
                previous.focus.focus(window, cx);
                self.sheet = Some(previous);
            }
            cx.notify();
            return None;
        }
        let is_ai_studio = matches!(sheet.content, Content::AiAssistant);
        let ai_elapsed_secs = now.saturating_duration_since(sheet.started).as_secs_f32();
        let ai_active_anim = is_ai_studio
            && !cx.reduce_motion()
            && (self.ai_assistant.running || self.ai_assistant.probing);
        if alpha < 1. || sheet.closing_from.is_some() || ai_active_anim {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let (title, width, height, content) = match &sheet.content {
            Content::Settings(panel) => (
                self.text("设置", "Settings"),
                px(760.),
                px(500.),
                panel.clone().into_any_element(),
            ),
            Content::Presets => (
                self.text("管理自定义预设", "Custom presets"),
                px(560.),
                px(460.),
                self.presets_content(window, cx).into_any_element(),
            ),
            Content::Preview => (
                self.text("大图预览", "Theater preview"),
                px(880.),
                px(610.),
                self.preview_stage(true, window, cx).unwrap_or_else(|| {
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.text(
                            "当前未选中可预览的媒体文件",
                            "No previewable media selected",
                        ))
                        .into_any_element()
                }),
            ),
            Content::Hardware => (
                self.text("硬件加速与编码引擎说明", "Hardware acceleration & engine"),
                px(540.),
                px(470.),
                self.hardware_content(window, cx),
            ),
            Content::Mcp => (
                self.text("MCP 实时连接状态", "MCP Connection Status"),
                px(560.),
                px(520.),
                self.mcp_content(window, cx),
            ),
            Content::AiAssistant => (
                "FFCraft AI",
                (viewport.width * 0.90)
                    .max(gpui_kit::px(820.))
                    .min((viewport.width - gpui_kit::px(24.)).max(gpui_kit::px(420.))),
                (viewport.height * 0.88)
                    .max(gpui_kit::px(540.))
                    .min((viewport.height - gpui_kit::px(24.)).max(gpui_kit::px(360.))),
                self.ai_assistant_content(ai_elapsed_secs, window, cx),
            ),
            Content::Diagnostics => (
                self.text("状态与错误诊断", "Status & Diagnostics"),
                px(600.),
                px(460.),
                self.diagnostics_content(window, cx),
            ),
            Content::Review { entries, .. } => (
                self.text("确认处理任务", "Review batch"),
                px(680.),
                px(490.),
                self.review_content(entries, window, cx).into_any_element(),
            ),
            Content::Report(run, entries) => (
                self.text("处理结果", "Batch results"),
                px(680.),
                px(480.),
                self.report_content(*run, entries).into_any_element(),
            ),
            Content::Help { title, body } => (
                *title,
                px(422.),
                px(190.),
                div()
                    .id("parameter-help-text")
                    .h_full()
                    .overflow_y_scroll()
                    .body_text()
                    .child(selectable_text("parameter-help-body", *body))
                    .into_any_element(),
            ),
            Content::Summary => (
                self.text("当前输入摘要", "Input summary"),
                px(440.),
                px(310.),
                self.summary_content(cx).into_any_element(),
            ),
        };
        let lift_y = if cx.reduce_motion() {
            px(0.)
        } else {
            px(12. * (1. - alpha))
        };
        let header_row = (!is_ai_studio).then(|| {
            div()
                .px(px(18.))
                .pt(px(18.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("workspace-sheet-title")
                        .role(Role::Heading)
                        .heading()
                        .child(title),
                )
                .child(
                    ui_button::button("workspace-sheet-close")
                        .accessibility_id("trial.sheet.close")
                        .ghost()
                        .icon(IconName::Close)
                        .accessibility_label(self.text("关闭", "Close"))
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_sheet(cx))),
                )
        });
        let ai_drag_active =
            is_ai_studio && self.file_drag_seen_at.is_some() && cx.has_active_drag();
        if ai_drag_active && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let ai_drop_veil = ai_drag_active.then(|| {
            let dark = cx.theme().mode.is_dark();
            let primary = cx.theme().primary;
            let elapsed = now
                .saturating_duration_since(self.file_drag_started_at)
                .as_secs_f32();
            let phase_px = if cx.reduce_motion() {
                0.0
            } else {
                elapsed * 48.0
            };
            let ripple_elapsed = if cx.reduce_motion() { 0.0 } else { elapsed };
            div()
                .absolute()
                .inset_0()
                .rounded(px(14.))
                .bg(if dark {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x101520)).opacity(0.82)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xf4f8ff)).opacity(0.86)
                })
                .on_drag_move(cx.listener(Self::note_external_file_drag))
                .on_drop(cx.listener(Self::accept_drop))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let inset = gpui_kit::px(12.);
                            let frame = Rect::new(
                                point(bounds.origin.x + inset, bounds.origin.y + inset),
                                size(
                                    (bounds.size.width - inset * 2.).max(gpui_kit::px(10.)),
                                    (bounds.size.height - inset * 2.).max(gpui_kit::px(10.)),
                                ),
                            );
                            paint_marching_dashed_rounded_rect(
                                window,
                                frame,
                                DashStroke {
                                    radius: 12.0,
                                    stroke_width: gpui_kit::px(2.4),
                                    dash_len: 12.0,
                                    gap_len: 8.0,
                                    phase_px,
                                    color: primary.opacity(0.92),
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .px(px(24.))
                        .py(px(18.))
                        .rounded(px(12.))
                        .bg(Surface::Sheet.background(cx))
                        .border_1()
                        .border_color(primary.opacity(0.45))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .relative()
                                .size(px(56.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, window, _| {
                                            let cx_pt = bounds.center();
                                            let r = px(26.);
                                            let turns = ripple_elapsed * 0.38;
                                            let on_ring = |turn: f32| {
                                                let angle = turn * std::f32::consts::TAU;
                                                point(
                                                    cx_pt.x + r * angle.cos(),
                                                    cx_pt.y + r * angle.sin(),
                                                )
                                            };
                                            let mut path = gpui_kit::PathBuilder::stroke(px(2.0));
                                            for dash in 0..8 {
                                                let from = turns + dash as f32 / 8.;
                                                path.move_to(on_ring(from));
                                                path.arc_to(
                                                    point(r, r),
                                                    px(0.),
                                                    false,
                                                    true,
                                                    on_ring(from + 0.072),
                                                );
                                            }
                                            if let Ok(built) = path.build() {
                                                window.paint_path(
                                                    built,
                                                    primary.opacity(if dark { 0.85 } else { 0.78 }),
                                                );
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .child(
                                    div()
                                        .size(px(44.))
                                        .rounded_full()
                                        .bg(primary.opacity(if dark { 0.20 } else { 0.12 }))
                                        .border_1()
                                        .border_color(primary.opacity(0.38))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::FolderOpen)
                                                .size(px(22.))
                                                .text_color(if dark {
                                                    cx.theme().sidebar_primary_foreground
                                                } else {
                                                    primary
                                                }),
                                        ),
                                ),
                        )
                        .child(div().panel_heading().child(self.text(
                            "松开即可添加到 FFCraft AI 上下文",
                            "Drop files to attach to FFCraft AI",
                        )))
                        .child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text(
                                "同时导入工作区队列 · 支持音视频、图片、PDF 或文件夹",
                                "Also imports to workspace queue · Media, images, PDF, or folders",
                            )),
                        ),
                )
        });
        let is_preview_theater = sheet.is_preview_theater();
        let popup = div()
            .id("workspace-sheet-popup")
            .occlude()
            .relative()
            .top(lift_y)
            .flex()
            .flex_col()
            .w(width.min(viewport.width - gpui_kit::px(24.)))
            .h(height.min(viewport.height - gpui_kit::px(24.)))
            .when(!is_ai_studio, |el| el.gap(Space::CONTROL))
            .rounded(if is_ai_studio { px(14.) } else { Radius::PANEL })
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .bg(Surface::Sheet.background(cx))
            .shadow_lg()
            .opacity(alpha)
            .when(is_preview_theater, |el| {
                el.on_key_down(
                    cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                        match ev.keystroke.key.as_str() {
                            "space" => {
                                this.toggle_preview_playback(window, cx);
                                cx.stop_propagation();
                            }
                            "left" => {
                                let step = if ev.keystroke.modifiers.shift {
                                    -5.0
                                } else {
                                    -1.0
                                };
                                this.step_preview_time(step, window, cx);
                                cx.stop_propagation();
                            }
                            "right" => {
                                let step = if ev.keystroke.modifiers.shift {
                                    5.0
                                } else {
                                    1.0
                                };
                                this.step_preview_time(step, window, cx);
                                cx.stop_propagation();
                            }
                            "m" => {
                                let next = !this
                                    .preview
                                    .audio_muted
                                    .load(std::sync::atomic::Ordering::Relaxed);
                                this.preview
                                    .audio_muted
                                    .store(next, std::sync::atomic::Ordering::Relaxed);
                                cx.notify();
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }),
                )
            })
            .when(is_ai_studio, |el| {
                el.on_drag_move(cx.listener(Self::note_external_file_drag))
                    .on_drop(cx.listener(Self::accept_drop))
                    // Capture phase: only intercept ↑/↓ and Tab while the `@`/`/` completion menu
                    // is open so normal multi-line textarea cursor navigation keeps working.
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveUp, _, cx| {
                            if this.ai_picker_has_items() {
                                this.move_ai_picker_cursor(-1, cx);
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::MoveDown, _, cx| {
                            if this.ai_picker_has_items() {
                                this.move_ai_picker_cursor(1, cx);
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::IndentInline, window, cx| {
                            if this.ai_picker_has_items() {
                                let cursor = this.ai_assistant.picker_cursor;
                                this.accept_ai_path_suggestion(cursor, window, cx);
                                cx.stop_propagation();
                            }
                        },
                    ))
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::Escape, _, cx| {
                            if this.ai_assistant.renaming_session_id.is_some() {
                                this.cancel_rename_ai_session(cx);
                                cx.stop_propagation();
                            } else if this.ai_assistant.renaming_group_id.is_some() {
                                this.cancel_rename_ai_group(cx);
                                cx.stop_propagation();
                            } else if this.ai_assistant.moving_session_id.is_some() {
                                this.close_ai_move_session_menu(cx);
                                cx.stop_propagation();
                            } else if this.ai_assistant.editing_user_msg_id.is_some() {
                                this.cancel_edit_ai_user_message(cx);
                                cx.stop_propagation();
                            } else if this.ai_assistant.picker_open {
                                this.close_ai_path_picker(cx);
                                cx.stop_propagation();
                            } else if this.ai_assistant.agent_menu_open {
                                this.close_ai_agent_menu(cx);
                                cx.stop_propagation();
                            }
                        },
                    ))
            })
            // Native copy for mouse-selected text inside any open sheet (Settings, Diagnostics,
            // Hardware, MCP, Help, AI Studio, etc.) even while an Input has keyboard focus.
            .capture_action(
                cx.listener(|_, _: &gpui_kit::component::input::Copy, window, cx| {
                    let text = TextSelection::selected_text(window, cx);
                    let text = text.trim();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                        cx.stop_propagation();
                    }
                }),
            )
            .children(header_row)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(!is_ai_studio, |el| el.px(px(18.)).pb(px(18.)))
                    .child(content),
            )
            .children(ai_drop_veil);
        // Keep the topmost sheet in `TextSelectionScopeId::default()` so it matches
        // `gpui-component`'s `WindowState::prepare()` active scope on every frame without
        // scope ping-pong; the background workspace moves to `sheet.selection_scope` instead.
        let popup = popup
            .text_selection_scope(TextSelectionScopeId::default())
            .into_any_element();
        let blocks_enter_close = matches!(
            sheet.content,
            Content::AiAssistant
                | Content::Settings(_)
                | Content::Presets
                | Content::Preview
                | Content::Hardware
                | Content::Mcp
                | Content::Diagnostics
        );
        let owner = cx.weak_entity();
        let mut dialog = gpui_kit::base::Dialog::new(cx)
            .focus_handle(sheet.focus.clone())
            .backdrop(
                div()
                    .absolute()
                    .inset_0()
                    .bg(cx.theme().overlay.opacity(alpha))
                    .when(is_ai_studio, |el| {
                        el.on_drag_move(cx.listener(Self::note_external_file_drag))
                            .on_drop(cx.listener(Self::accept_drop))
                    }),
            )
            .popup(popup);
        if blocks_enter_close {
            // Pressing Enter inside interactive workspaces/forms must not dismiss the modal sheet.
            dialog = dialog.on_ok(|_, _, _| false);
        }
        Some(
            dialog
                .request_close(move |confirmed, window, cx| {
                    if blocks_enter_close && confirmed {
                        return;
                    }
                    let _ = owner.update(cx, |this, cx| {
                        if confirmed
                            && let Some(WorkspaceSheet {
                                content: Content::Review { batch, .. },
                                closing_from: None,
                                ..
                            }) = &mut this.sheet
                            && let Some(batch) = batch.take()
                        {
                            this.dismiss_sheet(cx);
                            this.submit_batch(batch, window, cx);
                            return;
                        }
                        if this.ai_assistant.renaming_session_id.is_some() {
                            this.cancel_rename_ai_session(cx);
                        } else if this.ai_assistant.renaming_group_id.is_some() {
                            this.cancel_rename_ai_group(cx);
                        } else if this.ai_assistant.moving_session_id.is_some() {
                            this.close_ai_move_session_menu(cx);
                        } else if this.ai_assistant.editing_user_msg_id.is_some() {
                            this.cancel_edit_ai_user_message(cx);
                        } else if this.ai_assistant.picker_open {
                            this.close_ai_path_picker(cx);
                        } else if this.ai_assistant.agent_menu_open {
                            this.close_ai_agent_menu(cx);
                        } else {
                            this.dismiss_sheet(cx);
                        }
                    });
                })
                .into_any_element(),
        )
    }
}
