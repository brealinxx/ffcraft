use super::*;
use gpui_kit::base::{Positioner, Select};

impl TrialWorkspace {
    pub(super) fn sort_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::select::SelectItem;
        let choices = [
            QueueSort::Imported,
            QueueSort::Name,
            QueueSort::Size,
            QueueSort::Type,
        ];
        self.dropdown(
            "trial-queue-sort",
            self.text("文件排序", "Sort files"),
            choices.map(|v| v.title().to_string()).to_vec(),
            choices
                .iter()
                .position(|v| *v == self.queue_sort)
                .unwrap_or(0),
            false,
            window,
            cx,
            move |this, index, _, _| this.queue_sort = choices[index],
        )
        .w(px(164.))
    }

    pub(super) fn preset_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let presets = self.available_presets();
        let current = self.current();
        let matched = presets.iter().position(|p| p.settings == *current);
        let mut titles: Vec<String> = vec![
            self.text("选择预设（当前自定义）", "Preset (Custom)")
                .to_owned(),
        ];
        titles.extend(presets.iter().map(|p| p.label(self.english).to_owned()));
        let selected = matched.map_or(0, |i| i + 1);
        self.dropdown(
            "trial-preset-select",
            self.text("快速预设", "Quick preset"),
            titles,
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if index > 0
                    && let Some(preset) = presets.get(index - 1).cloned()
                {
                    this.apply_preset(preset, window, cx);
                }
            },
        )
    }

    pub(super) fn media_format_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let formats = [
            (
                Format::Mp4,
                self.text(
                    "MP4 · 通用视频（推荐）",
                    "MP4 · Universal video (recommended)",
                ),
                self.text("MP4 · 通用视频", "MP4 · Video"),
            ),
            (
                Format::Mkv,
                self.text("MKV · 多轨封装容器", "MKV · Multi-track container"),
                self.text("MKV · 多轨容器", "MKV · Container"),
            ),
            (
                Format::Webm,
                self.text("WEBM · 网页轻量化视频", "WEBM · Web optimized video"),
                self.text("WEBM · 网页视频", "WEBM · Web"),
            ),
            (
                Format::Mov,
                self.text("MOV · 剪辑兼容视频", "MOV · Editing compatible"),
                self.text("MOV · 剪辑视频", "MOV · Editing"),
            ),
            (
                Format::Avi,
                self.text("AVI · 传统视频容器", "AVI · Legacy video"),
                self.text("AVI · 传统视频", "AVI · Legacy"),
            ),
            (
                Format::Gif,
                self.text("GIF · 动态图片", "GIF · Animated image"),
                self.text("GIF · 动态图片", "GIF · Animated"),
            ),
            (
                Format::M4a,
                self.text("M4A · 提取 AAC 音频", "M4A · Extract AAC audio"),
                self.text("M4A · 提取音频", "M4A · Audio"),
            ),
            (
                Format::Mp3,
                self.text("MP3 · 提取 MP3 音频", "MP3 · Extract MP3 audio"),
                self.text("MP3 · 提取音频", "MP3 · Audio"),
            ),
            (
                Format::Aac,
                self.text("AAC · 独立音频流", "AAC · Raw AAC audio"),
                self.text("AAC · 音频流", "AAC · Audio"),
            ),
            (
                Format::Wav,
                self.text("WAV · 无损 PCM 音频", "WAV · Lossless PCM audio"),
                self.text("WAV · 无损音频", "WAV · Lossless"),
            ),
            (
                Format::Flac,
                self.text("FLAC · 无损压缩音频", "FLAC · Lossless FLAC audio"),
                self.text("FLAC · 无损音频", "FLAC · Lossless"),
            ),
            (
                Format::Ogg,
                self.text("OGG · Vorbis 音频", "OGG · Vorbis audio"),
                self.text("OGG · 音频", "OGG · Audio"),
            ),
        ];
        let current = self.current().format;
        let selected = formats
            .iter()
            .position(|(f, _, _)| *f == current)
            .unwrap_or(0);
        let titles = formats.iter().map(|(_, l, _)| (*l).to_owned()).collect();
        let trigger_text = formats[selected].2.to_owned();
        self.dropdown_inner(
            "trial-media-format",
            self.text("输出格式", "Output format"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if let Some((format, _, _)) = formats.get(index) {
                    this.change_format(*format, window, cx);
                }
            },
        )
    }

    pub(super) fn image_format_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let formats = [
            (
                Format::Jpeg,
                self.text("JPG · 通用照片（高兼容）", "JPG · Standard photo"),
                self.text("JPG · 通用照片", "JPG · Photo"),
            ),
            (
                Format::Png,
                self.text("PNG · 无损透明图像", "PNG · Lossless with alpha"),
                self.text("PNG · 无损透明", "PNG · Lossless"),
            ),
            (
                Format::Webp,
                self.text("WEBP · 现代轻量化网页图", "WEBP · Modern web image"),
                self.text("WEBP · 现代轻量", "WEBP · Web"),
            ),
            (
                Format::Avif,
                self.text("AVIF · 次世代高压缩率", "AVIF · Next-gen high compression"),
                self.text("AVIF · 高压缩", "AVIF · Next-gen"),
            ),
            (
                Format::Jxr,
                self.text("JXR · Windows HDR / JPEG XR", "JXR · JPEG XR / Windows HDR"),
                self.text("JXR · JPEG XR", "JXR · JPEG XR"),
            ),
            (
                Format::Ico,
                self.text("ICO · Windows 多尺寸图标", "ICO · Windows icon pack"),
                self.text("ICO · Windows 图标", "ICO · Icon"),
            ),
            (
                Format::Icns,
                self.text("ICNS · Apple 应用图标集", "ICNS · Apple iconset"),
                self.text("ICNS · Apple 图标", "ICNS · Iconset"),
            ),
            (
                Format::Bmp,
                self.text("BMP · 未压缩位图", "BMP · Uncompressed bitmap"),
                self.text("BMP · 位图", "BMP · Bitmap"),
            ),
            (
                Format::Tiff,
                self.text("TIFF · 印刷与无损归档", "TIFF · Print & archive"),
                self.text("TIFF · 印刷归档", "TIFF · Archive"),
            ),
            (
                Format::Tga,
                self.text("TGA · 游戏与影视贴图", "TGA · Texture bitmap"),
                self.text("TGA · 贴图", "TGA · Texture"),
            ),
            (
                Format::Qoi,
                self.text("QOI · 极速无损格式", "QOI · Fast lossless"),
                self.text("QOI · 极速无损", "QOI · Lossless"),
            ),
            (
                Format::Dds,
                self.text("DDS · DirectX GPU 压缩纹理", "DDS · DirectX GPU texture"),
                self.text("DDS · GPU 纹理", "DDS · GPU"),
            ),
            (
                Format::Ktx2,
                self.text("KTX2 · Khronos GPU 纹理容器", "KTX2 · Khronos GPU texture"),
                self.text("KTX2 · GPU 纹理", "KTX2 · GPU"),
            ),
        ];
        let current = self.current().format;
        let selected = formats
            .iter()
            .position(|(f, _, _)| *f == current)
            .unwrap_or(0);
        let titles = formats.iter().map(|(_, l, _)| (*l).to_owned()).collect();
        let trigger_text = formats[selected].2.to_owned();
        self.dropdown_inner(
            "trial-image-format",
            self.text("输出格式", "Output format"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if let Some((format, _, _)) = formats.get(index) {
                    this.change_format(*format, window, cx);
                }
            },
        )
    }

    pub(super) fn audio_format_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let formats = [
            (
                Format::M4a,
                self.text(
                    "M4A · AAC 高效音质（推荐）",
                    "M4A · AAC audio (recommended)",
                ),
                self.text("M4A · AAC 音频", "M4A · AAC"),
            ),
            (
                Format::Mp3,
                self.text("MP3 · 全平台通用兼容", "MP3 · Universal compatibility"),
                self.text("MP3 · 通用音频", "MP3 · Universal"),
            ),
            (
                Format::Wav,
                self.text("WAV · 无损 PCM 音频", "WAV · Lossless PCM"),
                self.text("WAV · 无损 PCM", "WAV · Lossless"),
            ),
            (
                Format::Flac,
                self.text("FLAC · 无损压缩归档", "FLAC · Lossless compressed"),
                self.text("FLAC · 无损压缩", "FLAC · Lossless"),
            ),
            (
                Format::Opus,
                self.text("OPUS · 语音与游戏高效率", "OPUS · High-efficiency Opus"),
                self.text("OPUS · 高效音频", "OPUS"),
            ),
            (
                Format::Aac,
                self.text("AAC · 独立音频流", "AAC · Raw AAC stream"),
                self.text("AAC · 音频流", "AAC"),
            ),
            (
                Format::Ogg,
                self.text("OGG · Vorbis 开源音频", "OGG · Vorbis audio"),
                self.text("OGG · Vorbis", "OGG"),
            ),
        ];
        let current = self.current().format;
        let selected = formats
            .iter()
            .position(|(f, _, _)| *f == current)
            .unwrap_or(0);
        let titles = formats.iter().map(|(_, l, _)| (*l).to_owned()).collect();
        let trigger_text = formats[selected].2.to_owned();
        self.dropdown_inner(
            "trial-audio-format",
            self.text("输出格式", "Output format"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if let Some((format, _, _)) = formats.get(index) {
                    this.change_format(*format, window, cx);
                }
            },
        )
    }

    pub(super) fn encoder_preset_control(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let presets = [
            (
                core::EncoderPreset::Ultrafast,
                self.text("极速 · Ultrafast", "Ultrafast"),
                self.text("极速", "Ultrafast"),
            ),
            (
                core::EncoderPreset::Veryfast,
                self.text("很快 · Veryfast", "Veryfast"),
                self.text("很快", "Veryfast"),
            ),
            (
                core::EncoderPreset::Fast,
                self.text("较快 · Fast", "Fast"),
                self.text("较快", "Fast"),
            ),
            (
                core::EncoderPreset::Medium,
                self.text("均衡 · Medium", "Medium (balanced)"),
                self.text("均衡", "Medium"),
            ),
            (
                core::EncoderPreset::Slow,
                self.text("高质量 · Slow", "Slow (higher quality)"),
                self.text("高质量", "Slow"),
            ),
            (
                core::EncoderPreset::Slower,
                self.text("极致 · Slower", "Slower (best)"),
                self.text("极致", "Slower"),
            ),
        ];
        let current = self.current().encoder_preset;
        let selected = presets
            .iter()
            .position(|(p, _, _)| *p == current)
            .unwrap_or(3);
        let titles = presets.iter().map(|(_, l, _)| (*l).to_owned()).collect();
        let trigger_text = presets[selected].2.to_owned();
        self.dropdown_inner(
            "trial-enc-preset",
            self.text("编码速度档位", "Encoder speed preset"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, _, cx| {
                if let Some((preset, _, _)) = presets.get(index) {
                    this.current_mut().encoder_preset = *preset;
                    cx.notify();
                }
            },
        )
    }

    pub(super) fn encoder_tune_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tunes = [
            (
                core::EncoderTune::None,
                self.text("无 · 默认", "None"),
                self.text("无 · 默认", "None"),
            ),
            (
                core::EncoderTune::Film,
                self.text("电影 · Film", "Film"),
                self.text("电影", "Film"),
            ),
            (
                core::EncoderTune::Animation,
                self.text("动漫 · Animation", "Animation"),
                self.text("动漫", "Animation"),
            ),
            (
                core::EncoderTune::Grain,
                self.text("胶片 · Grain", "Grain"),
                self.text("胶片", "Grain"),
            ),
            (
                core::EncoderTune::FastDecode,
                self.text("快速解码 · FastDecode", "Fast decode"),
                self.text("快速解码", "Fast decode"),
            ),
            (
                core::EncoderTune::ZeroLatency,
                self.text("低延迟 · ZeroLatency", "Zero latency"),
                self.text("低延迟", "Zero latency"),
            ),
        ];
        let current = self.current().encoder_tune;
        let selected = tunes
            .iter()
            .position(|(t, _, _)| *t == current)
            .unwrap_or(0);
        let titles = tunes.iter().map(|(_, l, _)| (*l).to_owned()).collect();
        let trigger_text = tunes[selected].2.to_owned();
        self.dropdown_inner(
            "trial-enc-tune",
            self.text("画质调优 (Tune)", "Encoder tune"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, _, cx| {
                if let Some((tune, _, _)) = tunes.get(index) {
                    this.current_mut().encoder_tune = *tune;
                    cx.notify();
                }
            },
        )
    }

    pub(super) fn audio_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let choices = [Audio::Transcode, Audio::Copy, Audio::Remove];
        self.dropdown(
            "trial-audio-mode",
            self.text("音频处理", "Audio handling"),
            vec![
                self.text("重新编码", "Encode").to_owned(),
                self.text("复制原音轨", "Copy source track").to_owned(),
                self.text("移除音轨", "Remove audio").to_owned(),
            ],
            choices
                .iter()
                .position(|v| *v == self.current().audio)
                .unwrap_or(0),
            self.busy(),
            window,
            cx,
            move |this, index, _, cx| {
                if this.busy() {
                    return;
                }
                this.apply_editor(cx);
                if this.editor_error.is_none() {
                    this.current_mut().audio = choices[index];
                }
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dropdown(
        &self,
        id: &'static str,
        label: &'static str,
        titles: Vec<String>,
        selected: usize,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        self.dropdown_inner(
            id, label, titles, None, selected, disabled, window, cx, choose,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dropdown_inner(
        &self,
        id: &'static str,
        label: &'static str,
        titles: Vec<String>,
        trigger_override: Option<String>,
        selected: usize,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let count = titles.len().max(1);
        let selected = selected.min(count - 1);
        let state = window.use_keyed_state((id, 7usize), cx, |_, cx| {
            (
                Rc::new(Cell::new(false)),
                Rc::new(Cell::new(0usize)),
                Measured::default(),
                cx.focus_handle(),
            )
        });
        let (expanded, cursor, bounds, focus) = state.read(cx).clone();
        if disabled || !focus.is_focused(window) {
            expanded.set(false);
        }
        let open = expanded.get();
        let reveal = motion::value_asymmetric(
            (id, "menu-reveal"),
            open,
            motion::PANEL,
            motion::COLLAPSE,
            window,
            cx,
        );
        let emphasis = focus_emphasis((id, "menu-outline"), open, window, cx);
        let chevron_angle = if cx.reduce_motion() {
            if open { std::f32::consts::PI } else { 0. }
        } else {
            reveal * std::f32::consts::PI
        };
        let choose = Rc::new(choose);
        let commit = {
            let expanded = expanded.clone();
            let owner = cx.weak_entity();
            move |index, window: &mut Window, cx: &mut App| {
                if expanded.replace(false) {
                    let _ = owner.update(cx, |this, cx| {
                        choose(this, index, window, cx);
                        cx.notify();
                    });
                }
            }
        };
        let toggle = {
            let expanded = expanded.clone();
            let cursor = cursor.clone();
            let focus = focus.clone();
            move |next: bool, window: &mut Window, cx: &mut App| {
                if next {
                    focus.focus(window, cx);
                    cursor.set(selected);
                }
                expanded.set(next);
                window.refresh();
            }
        };
        let trigger_label =
            trigger_override.unwrap_or_else(|| titles.get(selected).cloned().unwrap_or_default());
        let trigger = div()
            .id((id, 0usize))
            .flex()
            .size_full()
            .items_center()
            .justify_between()
            .gap(Space::TIGHT)
            .px(Space::CONTROL)
            .text_size(crate::design_tokens::scaled_px(13.))
            .child(div().min_w_0().truncate().child(trigger_label.clone()))
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(14.))
                    .text_color(cx.theme().muted_foreground)
                    .rotate(gpui_kit::radians(chevron_angle)),
            )
            .when(!disabled, |el| {
                let toggle = toggle.clone();
                el.cursor_pointer()
                    .on_click(move |_, window, cx| toggle(!open, window, cx))
            });
        let select = Select::new(id)
            .open(open)
            .disabled(disabled)
            .focus_handle(&focus)
            .accessibility_label(label)
            .accessibility_value(trigger_label)
            .on_open_change(toggle)
            .on_confirm({
                let commit = commit.clone();
                let cursor = cursor.clone();
                move |window, cx| commit(cursor.get(), window, cx)
            })
            .size_full()
            .child(trigger);
        let mut control = field_surface(
            if id == "trial-queue-sort" {
                "trial-sort-surface"
            } else {
                id
            },
            select,
            !disabled,
            emphasis,
            cx,
        )
        .h(px(30.))
        .child(measure(&bounds));
        if open || reveal > 0. {
            let trigger = bounds.get();
            let gap = px(4.);
            let above = (trigger.top() - gap * 2.).max(px(0.));
            let below = (window.viewport_size().height - trigger.bottom() - gap * 2.).max(px(0.));
            let natural_height = px(32. * count.min(8) as f32 + 8.) + gpui_kit::px(2.);
            let upwards = below < natural_height && above > below;
            let height = natural_height.min(if upwards { above } else { below });
            let slide_offset = if cx.reduce_motion() {
                px(0.)
            } else {
                px(6. * (1. - reveal))
            };
            let viewport_w = window.viewport_size().width;
            let menu_width = trigger
                .size
                .width
                .max(px(204.))
                .min((viewport_w - px(24.)).max(px(120.)));
            let menu_left = trigger
                .left()
                .min((viewport_w - menu_width - px(10.)).max(px(10.)))
                .max(px(10.));
            let (anchor, origin) = if upwards {
                (
                    gpui_kit::Anchor::BottomLeft,
                    point(menu_left, trigger.top() - gap + slide_offset),
                )
            } else {
                (
                    gpui_kit::Anchor::TopLeft,
                    point(menu_left, trigger.bottom() + gap - slide_offset),
                )
            };
            let menu_alpha = (reveal * 1.45).clamp(0., 1.);
            let mut menu = div()
                .id((id, 1usize))
                .role(Role::ListBox)
                .relative()
                .overflow_hidden()
                .w(menu_width)
                .h(height * reveal)
                .opacity(menu_alpha)
                .rounded(Radius::CONTROL)
                .border_1()
                .border_color(cx.theme().border)
                .bg(Surface::Sheet.background(cx))
                .shadow_md();
            let mut options = div()
                .id((id, 8usize))
                .absolute()
                .left_0()
                .right_0()
                .when(upwards, |el| el.bottom_0())
                .when(!upwards, |el| el.top_0())
                .h((height - gpui_kit::px(2.)).max(px(0.)))
                .overflow_y_scroll()
                .p(Space::TIGHT);
            if open {
                let bounds = bounds.clone();
                let expanded = expanded.clone();
                menu = menu.on_mouse_down_out(move |event, window, _| {
                    if !bounds.get().contains(&event.position) {
                        expanded.set(false);
                        window.refresh();
                    }
                });
            }
            for (index, title) in titles.into_iter().enumerate() {
                let is_selected = selected == index;
                let item = div()
                    .id((id, index + 2))
                    .role(Role::ListBoxOption)
                    .aria_selected(is_selected)
                    .rounded(Radius::CONTROL)
                    .px(Space::CONTROL)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .h(px(32.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .when(index == cursor.get(), |row| row.bg(cx.theme().muted))
                    .child(div().min_w_0().truncate().child(title))
                    .when(is_selected, |row| {
                        row.child(
                            Icon::default()
                                .data(include_bytes!("../assets/glisse/check.svg"))
                                .size(px(15.))
                                .flex_shrink_0()
                                .text_color(cx.theme().success),
                        )
                    });
                options = options.child(if open {
                    let commit = commit.clone();
                    item.cursor_pointer()
                        .hover(|s| s.bg(cx.theme().muted))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, window, cx| commit(index, window, cx))
                } else {
                    item
                });
            }
            menu = menu.child(options);
            let position = Positioner::corner(anchor, origin).margin(gap);
            control = control.child(
                gpui_kit::deferred(if open { position.occlude() } else { position }.child(menu))
                    .with_priority(2),
            );
        }
        div()
            .relative()
            .w_full()
            .min_w_0()
            .on_action({
                let cursor = cursor.clone();
                move |_: &gpui_kit::base::actions::SelectUp, window, cx| {
                    if open {
                        cursor.set(cursor.get().saturating_sub(1));
                        window.refresh();
                    } else {
                        cx.propagate();
                    }
                }
            })
            .on_action(move |_: &gpui_kit::base::actions::SelectDown, window, cx| {
                if open {
                    cursor.set((cursor.get() + 1).min(count - 1));
                    window.refresh();
                } else {
                    cx.propagate();
                }
            })
            .child(control)
    }
}
