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

    pub(super) fn extra_format_control(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let extras = [
            (
                Format::Avi,
                self.text("AVI · 传统视频容器", "AVI · Legacy video"),
                self.text("AVI · 视频", "AVI"),
            ),
            (
                Format::Gif,
                self.text("GIF · 动态图片", "GIF · Animated image"),
                self.text("GIF · 动图", "GIF"),
            ),
            (
                Format::M4a,
                self.text("M4A · 提取 AAC 音频", "M4A · Extract AAC audio"),
                self.text("M4A · 音频", "M4A"),
            ),
            (
                Format::Mp3,
                self.text("MP3 · 提取 MP3 音频", "MP3 · Extract MP3 audio"),
                self.text("MP3 · 音频", "MP3"),
            ),
            (
                Format::Aac,
                self.text("AAC · 独立音频流", "AAC · Raw AAC audio"),
                self.text("AAC · 音频", "AAC"),
            ),
            (
                Format::Wav,
                self.text("WAV · 无损 PCM 音频", "WAV · Lossless PCM"),
                self.text("WAV · 无损", "WAV"),
            ),
            (
                Format::Flac,
                self.text("FLAC · 无损压缩音频", "FLAC · Lossless FLAC"),
                self.text("FLAC · 无损", "FLAC"),
            ),
            (
                Format::Ogg,
                self.text("OGG · Vorbis 音频", "OGG · Vorbis audio"),
                self.text("OGG · 音频", "OGG"),
            ),
        ];
        let current = self.current().format;
        let matched = extras.iter().position(|(f, _, _)| *f == current);
        let mut titles = vec![
            self.text(
                "更多格式（AVI / GIF / 提取音频）",
                "More (AVI / GIF / Audio)",
            )
            .to_owned(),
        ];
        titles.extend(extras.iter().map(|(_, label, _)| (*label).to_owned()));
        let selected = matched.map_or(0, |i| i + 1);
        let trigger_text = matched.map_or_else(
            || {
                self.text("AVI / GIF / 提取音频", "AVI / GIF / Audio")
                    .to_owned()
            },
            |i| extras[i].2.to_owned(),
        );
        self.dropdown_inner(
            "trial-extra-format",
            self.text("更多输出格式", "More output formats"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if index > 0
                    && let Some((format, _, _)) = extras.get(index - 1)
                {
                    this.change_format(*format, window, cx);
                }
            },
        )
    }

    pub(super) fn extra_audio_format_control(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let extras = [
            (
                Format::Opus,
                self.text("OPUS · 高效游戏/语音音频", "OPUS · High-efficiency Opus"),
                self.text("OPUS · 音频", "OPUS"),
            ),
            (
                Format::Aac,
                self.text("AAC · 独立音频流", "AAC · Raw AAC audio"),
                self.text("AAC · 音频", "AAC"),
            ),
            (
                Format::Ogg,
                self.text("OGG · Vorbis 音频", "OGG · Vorbis audio"),
                self.text("OGG · 音频", "OGG"),
            ),
        ];
        let current = self.current().format;
        let matched = extras.iter().position(|(f, _, _)| *f == current);
        let mut titles = vec![
            self.text(
                "更多音频格式（OPUS / AAC / OGG）",
                "More audio (OPUS / AAC / OGG)",
            )
            .to_owned(),
        ];
        titles.extend(extras.iter().map(|(_, label, _)| (*label).to_owned()));
        let selected = matched.map_or(0, |i| i + 1);
        let trigger_text = matched.map_or_else(
            || self.text("OPUS / AAC / OGG", "OPUS / AAC / OGG").to_owned(),
            |i| extras[i].2.to_owned(),
        );
        self.dropdown_inner(
            "trial-extra-audio-format",
            self.text("更多音频格式", "More audio formats"),
            titles,
            Some(trigger_text),
            selected,
            self.busy(),
            window,
            cx,
            move |this, index, window, cx| {
                if index > 0
                    && let Some((format, _, _)) = extras.get(index - 1)
                {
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
        div()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .child(
                div()
                    .caption()
                    .child(self.text("音频处理", "Audio handling")),
            )
            .child(
                self.dropdown(
                    "trial-audio-mode",
                    self.text("音频处理", "Audio handling"),
                    vec![
                        self.text("转码", "Encode").to_owned(),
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
                ),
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
    fn dropdown_inner(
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
            let (anchor, origin) = if upwards {
                (
                    gpui_kit::Anchor::BottomLeft,
                    point(trigger.left(), trigger.top() - gap + slide_offset),
                )
            } else {
                (
                    gpui_kit::Anchor::TopLeft,
                    point(trigger.left(), trigger.bottom() + gap - slide_offset),
                )
            };
            let menu_alpha = (reveal * 1.45).clamp(0., 1.);
            let menu_width = trigger
                .size
                .width
                .max(px(196.))
                .min((window.viewport_size().width - px(24.)).max(px(120.)));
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
