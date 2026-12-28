use super::*;
use std::io::{Read, Seek, SeekFrom};

impl SettingsPanel {
    pub(super) fn label(&self, zh: &'static str, en: &'static str) -> &'static str {
        if self.english { en } else { zh }
    }

    pub(super) fn save_options(
        &mut self,
        change: impl FnOnce(&mut crate::task_options::DesktopOptions),
        cx: &mut Context<Self>,
    ) {
        match self
            .owner
            .update(cx, |owner, cx| owner.update_options(change, cx))
        {
            Ok(Ok(())) => self.feedback = UiMessage::default(),
            Ok(Err(e)) => self.feedback = e.to_string().into(),
            Err(e) => self.feedback = e.to_string().into(),
        }
        cx.notify();
    }

    pub(super) fn task_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let options = owner.read(cx).options.clone();
        type Flag = fn(&mut crate::task_options::DesktopOptions) -> &mut bool;
        let flags: [(_, _, _, Flag); 4] = [
            (
                "settings-confirm",
                "开始前确认批次参数",
                "Review batch before starting",
                |o| &mut o.confirm,
            ),
            (
                "notify-completed",
                "完成时发送系统通知",
                "Notify on completion",
                |o| &mut o.notify_done,
            ),
            (
                "notify-failed",
                "失败时发送系统通知",
                "Notify on failure",
                |o| &mut o.notify_failed,
            ),
            (
                "notify-cancelled",
                "中断时发送系统通知",
                "Notify on cancellation",
                |o| &mut o.notify_cancelled,
            ),
        ];
        let mut options = options;
        let mut content = div().flex().flex_col().gap(Space::CONTROL);
        for (id, zh, en, flag) in flags {
            content = content.child(checkbox(
                id,
                self.label(zh, en),
                *flag(&mut options),
                false,
                cx.listener(move |this, value: &bool, _, cx| {
                    this.save_options(|opt| *flag(opt) = *value, cx)
                }),
                window,
                cx,
            ));
        }
        content
    }

    pub(super) fn typography_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scale = self
            .owner
            .upgrade()
            .map_or(100, |owner| owner.read(cx).options.scale);
        let choices = [80, 90, 100, 110, 125].map(|v| {
            (
                v,
                ui_button::button(("scale", usize::from(v))).label(format!("{v}%")),
            )
        });
        let label = self.label(
            "界面字体（输入已安装字体名，留空恢复默认）",
            "Interface font (installed family name, blank for default)",
        );
        div()
            .flex()
            .flex_col()
            .gap(Space::CONTROL)
            .child(
                div()
                    .body_text()
                    .child(self.label("界面缩放", "Interface scale")),
            )
            .child(self.draggable_segments(
                ("desktop-scale", 5),
                choices.into(),
                scale,
                window,
                cx,
                |this, scale, _, cx| this.save_options(|o| o.scale = scale, cx),
            ))
            .child(
                div()
                    .body_text()
                    .child(selectable_text("settings-font-label-hint", label)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::CONTROL)
                    .child(
                        div().flex_1().min_w_0().child(input_field(
                            &self.font_input,
                            "desktop-font",
                            Input::new(&self.font_input)
                                .aria_label(label)
                                .cleanable(true),
                            true,
                            window,
                            cx,
                        )),
                    )
                    .child(
                        ui_button::action("apply-font", Treatment::Secondary, cx)
                            .flex_shrink_0()
                            .label(self.label("应用", "Apply"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let font = this.font_input.read(cx).value().trim().to_owned();
                                let family = if font.is_empty() {
                                    Some(String::new())
                                } else {
                                    cx.text_system()
                                        .all_font_names()
                                        .into_iter()
                                        .find(|name| name.eq_ignore_ascii_case(&font))
                                };
                                if let Some(family) = family {
                                    this.save_options(|o| o.font = family, cx);
                                } else {
                                    this.feedback = UiMessage::translated(
                                        "找不到这个已安装字体",
                                        "Installed font family not found",
                                    );
                                    cx.notify();
                                }
                            })),
                    ),
            )
    }

    pub(super) fn cli_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap(Space::CONTROL);
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::white().opacity(0.05)
        } else {
            gpui_kit::white().opacity(0.65)
        };
        let card_border = if dark {
            gpui_kit::white().opacity(0.10)
        } else {
            cx.theme().border.opacity(0.75)
        };

        let (hw_summary, mcp_overview, ai_retention, ai_session_count, ai_msg_count, ai_running) =
            self.owner
                .upgrade()
                .map(|owner| {
                    let ws = owner.read(cx);
                    (
                        ws.hardware_summary.clone(),
                        ws.mcp_overview.clone(),
                        ws.ai_assistant.chat_retention,
                        ws.ai_assistant.store.sessions.len(),
                        ws.ai_assistant.store.total_messages(),
                        ws.ai_assistant.running,
                    )
                })
                .unwrap_or_else(|| {
                    (
                        "Software".into(),
                        core::McpOverview::default(),
                        crate::activity::LogRetention::default(),
                        0,
                        0,
                        false,
                    )
                });

        // 0. FFCraft AI Conversation History Retention Card
        let ai_retention_buttons = crate::activity::LogRetention::ALL
            .into_iter()
            .enumerate()
            .map(|(idx, r)| {
                (
                    r,
                    ui_button::button(("ai-chat-retention", idx)).label(r.label(self.english)),
                )
            })
            .collect();
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(Space::TIGHT)
                .p(Space::CARD)
                .rounded(Radius::CONTROL)
                .bg(card_bg)
                .border_1()
                .border_color(card_border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .child(
                            div()
                                .body_text()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.label(
                                    "FFCraft AI 对话记录保留周期",
                                    "FFCraft AI Chat History Retention",
                                )),
                        )
                        .child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(selectable_text(
                                    "settings-ai-ret-count",
                                    if self.english {
                                        format!("{ai_session_count} chats · {ai_msg_count} messages")
                                    } else {
                                        format!("{ai_session_count} 个对话 · {ai_msg_count} 条消息")
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                            "settings-ai-ret-desc",
                            self.label(
                                "超出保留周期的历史对话会自动清理（已置顶的对话不受影响）。",
                                "Unpinned FFCraft AI conversations older than this period are automatically pruned.",
                            ),
                        )),
                )
                .child(self.draggable_segments(
                    (
                        "ai-chat-retention-seg",
                        crate::activity::LogRetention::ALL.len(),
                    ),
                    ai_retention_buttons,
                    ai_retention,
                    window,
                    cx,
                    |this, selected, _, cx| {
                        let result = this.owner.update(cx, |workspace, cx| {
                            workspace.set_ai_chat_retention(selected, cx)
                        });
                        this.feedback = match result {
                            Ok(Ok(())) => UiMessage::translated(
                                format!("FFCraft AI 对话保留周期已更新：{}", selected.label(false)),
                                format!("FFCraft AI chat retention updated: {}", selected.label(true)),
                            ),
                            Ok(Err(e)) => e.to_string().into(),
                            Err(e) => e.to_string().into(),
                        };
                        cx.notify();
                    },
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(Space::TIGHT)
                        .pt(px(2.))
                        .child(
                            ui_button::compact_action(
                                "settings-ai-history-reveal",
                                Treatment::Secondary,
                                cx,
                            )
                            .label(self.label("定位对话记录文件", "Show history file"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.owner.update(cx, |ws, _| {
                                    let _ = crate::ai_history::save_store(&ws.ai_assistant.store);
                                });
                                match crate::ai_history::history_path() {
                                    Ok(path) => cx.reveal_path(&path),
                                    Err(e) => {
                                        this.feedback = e.to_string().into();
                                        cx.notify();
                                    }
                                }
                            })),
                        )
                        .child(
                            ui_button::compact_action(
                                "settings-ai-history-clear",
                                Treatment::SoftDanger,
                                cx,
                            )
                            .disabled(ai_running)
                            .label(self.label("清空全部对话记录", "Clear all chats"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let cleared = this
                                    .owner
                                    .update(cx, |ws, cx| ws.clear_all_ai_sessions(cx))
                                    .unwrap_or(false);
                                this.feedback = if cleared {
                                    UiMessage::translated(
                                        "已清空全部 FFCraft AI 历史对话",
                                        "Cleared all FFCraft AI conversations",
                                    )
                                } else {
                                    UiMessage::translated(
                                        "AI 任务执行中，请先停止后再清空历史对话",
                                        "Stop active AI task before clearing chat history",
                                    )
                                };
                                cx.notify();
                            })),
                        ),
                ),
        );

        let (status_dot, status_text_color, status_bg, status_badge) = match mcp_overview.summary {
            core::McpConnectionSummary::Busy => (
                cx.theme().primary,
                cx.theme().primary,
                cx.theme().primary.opacity(0.16),
                if let Some(tool) = mcp_overview.active_tool() {
                    if self.english {
                        format!("Running · {tool}")
                    } else {
                        format!("处理中 · {tool}")
                    }
                } else {
                    self.label("MCP 处理中", "MCP Busy").to_owned()
                },
            ),
            core::McpConnectionSummary::Connected => {
                let count = mcp_overview.sessions.len();
                let label = if self.english {
                    format!("Connected ({count})")
                } else {
                    format!("已连接 ({count} 会话)")
                };
                (
                    cx.theme().success,
                    cx.theme().success,
                    cx.theme().success.opacity(0.18),
                    label,
                )
            }
            core::McpConnectionSummary::Standby => (
                cx.theme().warning,
                cx.theme().warning,
                cx.theme().warning.opacity(0.16),
                self.label("待机就绪", "Standby Ready").to_owned(),
            ),
            core::McpConnectionSummary::Disconnected => (
                cx.theme().muted_foreground,
                cx.theme().muted_foreground,
                cx.theme().muted.opacity(0.6),
                self.label("未连接", "Offline").to_owned(),
            ),
            core::McpConnectionSummary::Unavailable => (
                cx.theme().danger,
                cx.theme().danger,
                cx.theme().danger.opacity(0.14),
                self.label("缺少 ffc.exe", "ffc.exe Missing").to_owned(),
            ),
        };

        // 1. Built-in AI / MCP Engine Overview Card
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(Space::CARD)
                .rounded(Radius::CONTROL)
                .bg(cx.theme().primary.opacity(if dark { 0.10 } else { 0.06 }))
                .border_1()
                .border_color(cx.theme().primary.opacity(if dark { 0.24 } else { 0.18 }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .child(
                            div()
                                .body_text()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.label(
                                    "内置 AI / MCP 媒体服务",
                                    "Built-in AI / MCP Media Service",
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(status_bg)
                                .text_color(status_text_color)
                                .child(div().size(px(6.)).rounded_full().bg(status_dot))
                                .child(status_badge),
                        ),
                )
                .child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                            "settings-mcp-overview-desc",
                            self.label(
                                "无需开放终端 Shell 权限，即可让 Claude Desktop、Cursor、Windsurf、Codex、Cherry Studio 等 AI 客户端通过自然语言调用本机媒体引擎：支持智能压缩、横竖屏比例转换与模糊背景、字幕烧录/封装/提取、文字与图片水印、局部打码、多段剪辑/拼接/分段/倒放/分屏对比、多图幻灯片、缩略图拼图、人声优化与静音检测，并可一键推送至桌面窗口实时对比预览。",
                                "Let Claude Desktop, Cursor, Windsurf, Codex, and Cherry Studio run local media workflows in plain language without shell access: smart compression, aspect-ratio adaptation with blurred backgrounds, subtitles, text & image watermarks, mosaic masking, multi-segment cuts/concat/split/reverse/side-by-side comparison, photo slideshows, contact sheets, voice mastering, silence detection, and live desktop preview handoff.",
                            ),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(card_bg)
                                .border_1()
                                .border_color(card_border)
                                .child(self.label(
                                    "10 个 MCP 工具 · 3 个资源 · 8 个场景提示词",
                                    "10 MCP Tools · 3 Resources · 8 Prompts",
                                )),
                        )
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(card_bg)
                                .border_1()
                                .border_color(card_border)
                                .child(format!("GPU: {hw_summary}")),
                        )
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(card_bg)
                                .border_1()
                                .border_color(card_border)
                                .child(self.label(
                                    "本机处理 · 永不覆盖原文件",
                                    "Local In-Process · Non-Destructive Output",
                                )),
                        ),
                ),
        );

        let (cached_cli, desktop_exe) = self
            .owner
            .upgrade()
            .map(|o| {
                let ws = o.read(cx);
                (ws.cached_cli_path.clone(), ws.cached_desktop_exe.clone())
            })
            .unwrap_or((None, None));
        let Some(desktop) = desktop_exe else {
            return panel
                .child(self.label("无法定位程序目录", "Application directory unavailable"));
        };
        let cli_exists = cached_cli.is_some();
        let cli = cached_cli.unwrap_or_else(|| {
            desktop.with_file_name(format!("ffc{}", std::env::consts::EXE_SUFFIX))
        });
        let mcp_exe = core::find_mcp_server_executable(Some(&desktop));
        let mcp_exists = mcp_exe.is_some();
        let mcp_bin = mcp_exe.unwrap_or_else(|| {
            desktop.with_file_name(format!("ffcraft-mcp{}", std::env::consts::EXE_SUFFIX))
        });
        let mcp_bin_str = core::display_path(&mcp_bin);
        let mcp_json = serde_json::to_string_pretty(&serde_json::json!({
            "mcpServers": {
                "ffcraft": {
                    "command": mcp_bin_str,
                    "args": []
                }
            }
        }))
        .unwrap_or_default();
        let claude_code_cmd = format!("claude mcp add ffcraft -- \"{mcp_bin_str}\"");
        let codex_cmd = format!("codex mcp add ffcraft -- \"{mcp_bin_str}\"");

        // 2. MCP One-Click Integration Card
        let mut mcp_card = div()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .p(Space::CARD)
            .rounded(Radius::CONTROL)
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .body_text()
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.label(
                                "一键接入 AI 客户端 (MCP)",
                                "One-Click AI Client Setup (MCP)",
                            )),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.)).children(
                        mcp_overview.clients.iter().map(|client| {
                            let name = if self.english {
                                client.name_en
                            } else {
                                client.name_zh
                            };
                            div()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .caption()
                                .bg(if client.configured {
                                    cx.theme().success.opacity(0.16)
                                } else {
                                    cx.theme().muted.opacity(0.55)
                                })
                                .text_color(if client.configured {
                                    cx.theme().success
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(if client.configured {
                                    format!("✓ {name}")
                                } else {
                                    name.to_owned()
                                })
                        }),
                    )),
            );

        if !mcp_exists {
            mcp_card = mcp_card.child(
                div()
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .child(selectable_text(
                        "settings-mcp-missing-hint",
                        self.label(
                            "未检测到独立的 ffcraft-mcp.exe（FFCraft Pro 商业组件）。安装后放入同目录或 PATH 即可一键接入。",
                            "Standalone ffcraft-mcp.exe (FFCraft Pro) not found. Place it beside FFCraft.exe or on PATH to enable one-click MCP setup.",
                        ),
                    )),
            );
        } else {
            let mcp_json_copy = mcp_json.clone();
            let claude_code_copy = claude_code_cmd.clone();
            let codex_copy = codex_cmd.clone();
            let cli_for_claude = mcp_bin.clone();
            let cli_for_cursor = mcp_bin.clone();
            let cli_for_windsurf = mcp_bin.clone();
            mcp_card = mcp_card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(Space::TIGHT)
                    .child(
                        ui_button::action("settings-mcp-copy-json", Treatment::Primary, cx)
                            .label(self.label("复制 MCP JSON", "Copy MCP JSON"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    mcp_json_copy.clone(),
                                ));
                                this.feedback = UiMessage::translated(
                                    "已复制标准 MCP 配置 JSON，可直接粘贴至 Claude / Cursor / Windsurf / Cherry Studio / VS Code。",
                                    "Copied MCP JSON config for Claude / Cursor / Windsurf / Cherry Studio / VS Code.",
                                );
                                cx.notify();
                            })),
                    )
                    .child(
                        ui_button::action("settings-mcp-install-claude", Treatment::Secondary, cx)
                            .label(self.label("写入 Claude Desktop", "Install to Claude"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let cli_path = cli_for_claude.clone();
                                let work = cx.background_executor().spawn(async move {
                                    #[cfg(windows)]
                                    let target = std::env::var_os("APPDATA")
                                        .map(PathBuf::from)
                                        .map(|p| {
                                            p.join("Claude").join("claude_desktop_config.json")
                                        })
                                        .ok_or_else(|| "无法定位 %APPDATA% 目录".to_owned())?;
                                    #[cfg(not(windows))]
                                    let target = std::env::var_os("HOME")
                                        .map(PathBuf::from)
                                        .map(|p| {
                                            p.join(".config")
                                                .join("Claude")
                                                .join("claude_desktop_config.json")
                                        })
                                        .ok_or_else(|| "无法定位用户主目录".to_owned())?;
                                    install_mcp_client_config(&target, &cli_path)
                                });
                                cx.spawn(async move |panel, cx| {
                                    let res = work.await;
                                    let _ = panel.update(cx, |this, cx| {
                                        this.feedback = match res {
                                            Ok(written) => {
                                                let _ = this
                                                    .owner
                                                    .update(cx, |ws, cx| ws.refresh_mcp_overview(cx));
                                                UiMessage::translated(
                                                    format!(
                                                        "已安全合并写入 Claude Desktop 配置：{}（首次备份保留为 .json.bak）",
                                                        core::display_path(&written)
                                                    ),
                                                    format!(
                                                        "Merged into Claude Desktop config: {} (initial backup kept as .json.bak)",
                                                        core::display_path(&written)
                                                    ),
                                                )
                                            }
                                            Err(e) => UiMessage::translated(
                                                format!("写入 Claude 配置失败：{e}"),
                                                format!("Failed to write Claude config: {e}"),
                                            ),
                                        };
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .child(
                        ui_button::action("settings-mcp-install-cursor", Treatment::Secondary, cx)
                            .label(self.label("写入 Cursor", "Install to Cursor"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let cli_path = cli_for_cursor.clone();
                                let work = cx.background_executor().spawn(async move {
                                    let target = std::env::var_os("USERPROFILE")
                                        .or_else(|| std::env::var_os("HOME"))
                                        .map(PathBuf::from)
                                        .map(|p| p.join(".cursor").join("mcp.json"))
                                        .ok_or_else(|| "无法定位用户主目录".to_owned())?;
                                    install_mcp_client_config(&target, &cli_path)
                                });
                                cx.spawn(async move |panel, cx| {
                                    let res = work.await;
                                    let _ = panel.update(cx, |this, cx| {
                                        this.feedback = match res {
                                            Ok(written) => {
                                                let _ = this
                                                    .owner
                                                    .update(cx, |ws, cx| ws.refresh_mcp_overview(cx));
                                                UiMessage::translated(
                                                    format!(
                                                        "已安全合并写入 Cursor MCP 配置：{}（首次备份保留为 .json.bak）",
                                                        core::display_path(&written)
                                                    ),
                                                    format!(
                                                        "Merged into Cursor MCP config: {} (initial backup kept as .json.bak)",
                                                        core::display_path(&written)
                                                    ),
                                                )
                                            }
                                            Err(e) => UiMessage::translated(
                                                format!("写入 Cursor 配置失败：{e}"),
                                                format!("Failed to write Cursor config: {e}"),
                                            ),
                                        };
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .child(
                        ui_button::action("settings-mcp-install-windsurf", Treatment::Secondary, cx)
                            .label(self.label("写入 Windsurf", "Install to Windsurf"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let cli_path = cli_for_windsurf.clone();
                                let work = cx.background_executor().spawn(async move {
                                    let target = std::env::var_os("USERPROFILE")
                                        .or_else(|| std::env::var_os("HOME"))
                                        .map(PathBuf::from)
                                        .map(|p| {
                                            p.join(".codeium")
                                                .join("windsurf")
                                                .join("mcp_config.json")
                                        })
                                        .ok_or_else(|| "无法定位用户主目录".to_owned())?;
                                    install_mcp_client_config(&target, &cli_path)
                                });
                                cx.spawn(async move |panel, cx| {
                                    let res = work.await;
                                    let _ = panel.update(cx, |this, cx| {
                                        this.feedback = match res {
                                            Ok(written) => {
                                                let _ = this
                                                    .owner
                                                    .update(cx, |ws, cx| ws.refresh_mcp_overview(cx));
                                                UiMessage::translated(
                                                    format!(
                                                        "已安全合并写入 Windsurf MCP 配置：{}（首次备份保留为 .json.bak）",
                                                        core::display_path(&written)
                                                    ),
                                                    format!(
                                                        "Merged into Windsurf MCP config: {} (initial backup kept as .json.bak)",
                                                        core::display_path(&written)
                                                    ),
                                                )
                                            }
                                            Err(e) => UiMessage::translated(
                                                format!("写入 Windsurf 配置失败：{e}"),
                                                format!("Failed to write Windsurf config: {e}"),
                                            ),
                                        };
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .child(
                        ui_button::action("settings-mcp-copy-claude-code", Treatment::Secondary, cx)
                            .label(self.label("复制 Claude Code 命令", "Copy Claude Code cmd"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    claude_code_copy.clone(),
                                ));
                                this.feedback = UiMessage::translated(
                                    "已复制 Claude Code 注册命令，在终端运行即可接入。",
                                    "Copied Claude Code CLI registration command.",
                                );
                                cx.notify();
                            })),
                    )
                    .child(
                        ui_button::action("settings-mcp-copy-codex", Treatment::Secondary, cx)
                            .label(self.label("复制 Codex 命令", "Copy Codex cmd"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    codex_copy.clone(),
                                ));
                                this.feedback = UiMessage::translated(
                                    "已复制 Codex CLI 注册命令，在终端运行即可接入。",
                                    "Copied Codex CLI registration command.",
                                );
                                cx.notify();
                            })),
                    ),
            );
        }
        mcp_card = mcp_card.child(
            div()
                .min_w_0()
                .p(Space::CONTROL)
                .rounded(Radius::CONTROL)
                .bg(if dark {
                    gpui_kit::black().opacity(0.28)
                } else {
                    gpui_kit::black().opacity(0.04)
                })
                .font_family(cx.theme().mono_font_family.clone())
                .caption()
                .whitespace_normal()
                .child(selectable_text("settings-mcp-json-block", mcp_json.clone())),
        );
        panel = panel.child(mcp_card);

        // 3. Spoken-Language Media Capabilities Overview Card
        panel = panel.child(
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
                        .body_text()
                        .font_weight(FontWeight::MEDIUM)
                        .child(self.label(
                            "支持的高频自然语言与自动化场景",
                            "Supported Everyday AI & Automation Workflows",
                        )),
                )
                .child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                            "settings-mcp-workflows-desc",
                            self.label(
                                "• 智能转码与体积控制：按目标 MB 压缩发微信、批量扫描文件夹转格式、自动去黑边、GPU 硬件极速导出。\n• 画面与剪辑编排：横屏转 9:16 竖屏加模糊背景、文字/图片水印、局部打码、删减中间片段、拼接/分段/倒放/左右分屏对比。\n• 音频字幕与图文：硬字幕压制、MKV 软字幕封装与提取、播客人声压缩与响度均衡、静音检测跳剪、消除人声留伴奏、照片配乐幻灯片与 3×3 缩略图拼图。",
                                "• Smart Transcode & Size Budget: Target-MiB compression for chat apps, folder batch scanning, auto black-bar crop, GPU hardware acceleration.\n• Framing & Editing: Landscape-to-9:16 vertical with blurred background, text/image watermarks, localized mosaic/blur, middle-segment cuts, concat/split/reverse/side-by-side comparison.\n• Audio, Subtitles & Stills: Hard/soft subtitles & extraction, podcast compression & loudnorm, silence jump-cut detection, vocal attenuation, photo slideshows, and 3×3 contact sheets.",
                            ),
                        )),
                ),
        );

        // 4. Classic CLI Tools Card
        let mut cli_card = div()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .p(Space::CARD)
            .rounded(Radius::CONTROL)
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .child(
                div()
                    .body_text()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.label("命令行工具 (ffc)", "Command Line Tool (ffc)")),
            )
            .child(
                div()
                    .min_w_0()
                    .caption()
                    .whitespace_normal()
                    .text_color(cx.theme().muted_foreground)
                    .child(selectable_text(
                        "settings-cli-exe-path",
                        core::display_path(&cli),
                    )),
            );

        if cli_exists {
            let mut row = div().flex().flex_wrap().gap(Space::TIGHT);
            #[cfg(windows)]
            {
                let path = cli.clone();
                row = row.child(
                    ui_button::action("settings-cli-user-path", Treatment::Secondary, cx)
                        .label(self.label("将 CLI 加入用户 PATH", "Add CLI to user PATH"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let path = path.clone();
                            let work = cx.background_executor().spawn(async move {
                                ffcraft_windows_process::add_cli_to_user_path(&path)
                            });
                            cx.spawn(async move |panel, cx| {
                                let feedback = match work.await {
                                    Ok(true) => UiMessage::translated(
                                        "已加入用户 PATH。重新打开终端或 Agent 后可运行 ffc。",
                                        "Added to user PATH. Reopen your terminal or agent to use ffc.",
                                    ),
                                    Ok(false) => UiMessage::translated(
                                        "此目录已在用户 PATH 中。",
                                        "This directory is already in your user PATH.",
                                    ),
                                    Err(e) => UiMessage::translated(
                                        format!("更新用户 PATH 失败：{e}"),
                                        format!("Could not update user PATH: {e}"),
                                    ),
                                };
                                let _ = panel.update(cx, |this, cx| {
                                    this.feedback = feedback;
                                    cx.notify();
                                });
                            })
                            .detach();
                        })),
                );
            }
            let path = cli.clone();
            let cli_copy = cli.clone();
            row = row
                .child(
                    ui_button::action("settings-cli-reveal", Treatment::Secondary, cx)
                        .label(self.label("定位 CLI", "Show CLI executable"))
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
                .child(
                    ui_button::action("settings-cli-copy", Treatment::Secondary, cx)
                        .label(self.label("复制 CLI 路径", "Copy CLI path"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(core::display_path(
                                &cli_copy,
                            )))
                        }),
                );
            cli_card = cli_card.child(row).child(
                div()
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .child(selectable_text(
                        "settings-cli-subcmds",
                        "ffc convert · concat · split · cut · reverse · stack · frames · contact-sheet · slideshow · analyze · handoff · mcp",
                    )),
            );
        }
        panel.child(cli_card)
    }

    pub(super) fn output_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut form = div().flex().flex_col().gap(Space::CONTROL);
        for (field, id, label) in [
            (
                &self.output[0],
                "settings-output-dir",
                self.label(
                    "输出目录（留空使用源目录下的 FFCraft-output）",
                    "Output folder (leave empty for FFCraft-output beside the source)",
                ),
            ),
            (
                &self.output[1],
                "settings-output-name",
                self.label(
                    "文件名模板（必含 {name}，可选 {label}）",
                    "Filename template (requires {name}, optionally {label})",
                ),
            ),
        ] {
            form = form.child(div().caption().child(label)).child(input_field(
                field,
                id,
                Input::new(field).id(id).aria_label(label),
                true,
                window,
                cx,
            ));
        }
        form.child(
            div()
                .flex()
                .flex_wrap()
                .gap(Space::CONTROL)
                .child(
                    ui_button::action("settings-choose-directory", Treatment::Secondary, cx)
                        .label(self.label("选择目录", "Choose folder"))
                        .on_click(cx.listener(|_, _, window, cx| {
                            let selection = cx.prompt_for_paths(PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: None,
                            });
                            cx.spawn_in(window, async move |panel, cx| {
                                let result = selection.await;
                                let _ = panel.update_in(cx, |this, window, cx| {
                                    match result {
                                        Ok(Ok(Some(paths))) => {
                                            if let Some(path) = paths.first() {
                                                this.output[0].update(cx, |input, cx| {
                                                    input.set_value(
                                                        core::display_path(path),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }
                                        }
                                        Ok(Ok(None)) => {}
                                        err => {
                                            this.feedback = UiMessage::translated(
                                                format!("目录选择失败：{err:?}"),
                                                format!("Folder selection failed: {err:?}"),
                                            )
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                        })),
                )
                .child(
                    ui_button::action("settings-save-output", Treatment::Primary, cx)
                        .label(self.label("保存并应用", "Save and apply"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let values = this
                                .output
                                .each_ref()
                                .map(|field| field.read(cx).value().to_string());
                            let result =
                                this.owner
                                    .update(cx, |workspace, cx| -> Result<(), String> {
                                        if !values[0].is_empty()
                                            && !std::path::Path::new(&values[0]).is_absolute()
                                        {
                                            return Err(
                                            "输出目录须为绝对路径 / Use an absolute output folder"
                                                .into(),
                                        );
                                        }
                                        core::output_name(
                                            std::path::Path::new("sample"),
                                            &values[1],
                                            workspace.current(),
                                        )?;
                                        let bytes = serde_json::to_vec(&values)
                                            .map_err(|e| e.to_string())?;
                                        crate::activity::save_preference("output.json", &bytes)
                                            .map_err(|e| e.to_string())?;
                                        let [directory, pattern] = values;
                                        workspace.set_field(OUTPUT, directory, window, cx);
                                        workspace.set_field(PATTERN, pattern, window, cx);
                                        workspace.apply_editor(cx);
                                        cx.notify();
                                        Ok(())
                                    });
                            this.feedback = match result {
                                Ok(Ok(())) => UiMessage::translated(
                                    "已保存，下次导出使用此规则",
                                    "Saved for subsequent exports",
                                ),
                                Ok(Err(e)) => e.into(),
                                Err(e) => e.to_string().into(),
                            };
                            cx.notify();
                        })),
                ),
        )
    }

    pub(super) fn refresh_logs(&mut self) {
        match crate::activity::log_files() {
            Ok(paths) => self.logs = paths,
            Err(e) => self.feedback = e.to_string().into(),
        }
    }

    fn view_log(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async move {
            let text = (|| -> std::io::Result<String> {
                let mut file = fs::File::open(&path)?;
                let len = file.metadata()?.len();
                let start = len.saturating_sub(64 * 1024);
                file.seek(SeekFrom::Start(start))?;
                let mut bytes = Vec::new();
                file.take(64 * 1024).read_to_end(&mut bytes)?;
                Ok(String::from_utf8_lossy(&bytes).into_owned())
            })();
            (path, text)
        });
        self.read_log = Some(cx.spawn(async move |panel, cx| {
            let (path, text) = work.await;
            let _ = panel.update(cx, |this, cx| {
                match text {
                    Ok(text) => this.log_preview = Some((path, text)),
                    Err(e) => this.feedback = e.to_string().into(),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn activity_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let activity = &owner.read(cx).activity;
        let detailed = activity.detailed;
        let retention = activity.retention;
        let error = activity.error.get().cloned();
        let recent = activity.recent.clone();
        let mut panel = div().flex().flex_col().gap(Space::CONTROL).child(
            div()
                .caption()
                .text_color(cx.theme().muted_foreground)
                .child(selectable_text(
                    "settings-activity-desc",
                    format!(
                        "{} {}",
                        retention.description(self.english),
                        self.label(
                            "详细模式另记录导入属性和每项任务的编码参数。",
                            "Detailed mode also records media properties and each job’s encoding settings."
                        )
                    ),
                )),
        );

        // Auto-delete / retention period selector
        let retention_buttons = crate::activity::LogRetention::ALL
            .into_iter()
            .enumerate()
            .map(|(idx, r)| {
                (
                    r,
                    ui_button::button(("log-retention", idx)).label(r.label(self.english)),
                )
            })
            .collect();
        panel = panel
            .child(
                div()
                    .caption()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(self.label("日志自动删除周期", "Auto-delete logs after")),
            )
            .child(self.draggable_segments(
                (
                    "log-retention-seg",
                    crate::activity::LogRetention::ALL.len(),
                ),
                retention_buttons,
                retention,
                window,
                cx,
                |this, selected, _, cx| {
                    let result = this.owner.update(cx, |workspace, cx| {
                        let res = workspace.activity.set_retention(selected);
                        workspace.prune_ai_chat_history(cx);
                        cx.notify();
                        res
                    });
                    this.feedback = match result {
                        Ok(Ok(())) => UiMessage::translated(
                            format!("已更新保留周期：{}", selected.label(false)),
                            format!("Retention updated: {}", selected.label(true)),
                        ),
                        Ok(Err(e)) => e.to_string().into(),
                        Err(e) => e.to_string().into(),
                    };
                    // Refresh file list asynchronously after background writer completes pruning.
                    let weak = cx.weak_entity();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(120))
                            .await;
                        let files = cx
                            .background_executor()
                            .spawn(async move { crate::activity::log_files() })
                            .await;
                        let _ = weak.update(cx, |panel, cx| {
                            if let Ok(paths) = files {
                                panel.logs = paths;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                },
            ));

        let buttons = [
            (false, "log-standard", "标准", "Standard"),
            (true, "log-detailed", "详细", "Detailed"),
        ]
        .into_iter()
        .map(|(detail, id, zh, en)| (detail, ui_button::button(id).label(self.label(zh, en))))
        .collect();
        panel = panel
            .child(
                div()
                    .caption()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(self.label("日志详细度", "Log detail level")),
            )
            .child(self.draggable_segments(
                ("log-mode", 2),
                buttons,
                detailed,
                window,
                cx,
                |this, detail, _, cx| {
                    let value: &[u8] = if detail { b"detailed" } else { b"standard" };
                    match crate::activity::save_preference("log-mode", value) {
                        Ok(()) => {
                            let _ = this.owner.update(cx, |workspace, cx| {
                                workspace.activity.detailed = detail;
                                cx.notify();
                            });
                        }
                        Err(e) => this.feedback = e.to_string().into(),
                    }
                    cx.notify();
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(Space::TIGHT)
                    .child(
                        ui_button::compact_action("log-open-dir", Treatment::Secondary, cx)
                            .label(self.label("打开日志目录", "Open logs folder"))
                            .on_click(cx.listener(
                                |this, _, _, cx| match crate::activity::logs_dir() {
                                    Ok(dir) => {
                                        let _ = fs::create_dir_all(&dir);
                                        cx.reveal_path(&dir);
                                    }
                                    Err(e) => {
                                        this.feedback = e.to_string().into();
                                        cx.notify();
                                    }
                                },
                            )),
                    )
                    .child(
                        ui_button::compact_action("log-clear-all", Treatment::SoftDanger, cx)
                            .label(self.label("清空全部日志", "Clear all logs"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.read_log = None;
                                this.log_preview = None;
                                let rotated = this.owner.update(cx, |workspace, cx| {
                                    let res = workspace.activity.rotate_for_clear_all();
                                    cx.notify();
                                    res
                                });
                                match rotated {
                                    Ok(Ok((old_writer, keep))) => {
                                        let weak = cx.weak_entity();
                                        cx.spawn(async move |_, cx| {
                                            let res = cx
                                                .background_executor()
                                                .spawn(async move {
                                                    let removed =
                                                        crate::activity::clear_logs_except(
                                                            old_writer, keep,
                                                        )?;
                                                    let logs = crate::activity::log_files()?;
                                                    Ok::<_, std::io::Error>((removed, logs))
                                                })
                                                .await;
                                            let _ = weak.update(cx, |panel, cx| {
                                                match res {
                                                    Ok((n, logs)) => {
                                                        panel.logs = logs;
                                                        panel.feedback = UiMessage::translated(
                                                            format!("已清理 {n} 份历史日志"),
                                                            format!("Cleared {n} log file(s)"),
                                                        );
                                                    }
                                                    Err(e) => panel.feedback = e.to_string().into(),
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    }
                                    Ok(Err(e)) => this.feedback = e.to_string().into(),
                                    Err(e) => this.feedback = e.to_string().into(),
                                }
                                cx.notify();
                            })),
                    ),
            );
        if let Some(error) = error {
            panel = panel.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(selectable_text("settings-activity-error", error)),
            );
        }
        for (i, path) in self.logs.iter().enumerate() {
            let view = path.clone();
            let delete = path.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::TIGHT)
                    .child(
                        div().min_w_0().flex_1().child(selectable_text(
                            ("settings-log-file", i),
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        )),
                    )
                    .child(
                        ui_button::compact_action(("log-view", i), Treatment::Secondary, cx)
                            .caption()
                            .label(self.label("查看", "View"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.view_log(view.clone(), cx)),
                            ),
                    )
                    .child(
                        ui_button::compact_action(("log-delete", i), Treatment::SoftDanger, cx)
                            .caption()
                            .label(self.label("删除", "Delete"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.read_log = None;
                                if this.log_preview.as_ref().is_some_and(|(p, _)| p == &delete) {
                                    this.log_preview = None;
                                }
                                let rotated = this.owner.update(cx, |workspace, _| {
                                    workspace.activity.rotate_if_active(&delete)
                                });
                                match rotated {
                                    Ok(Ok(old_writer)) => {
                                        let target = delete.clone();
                                        let weak_panel = cx.weak_entity();
                                        cx.spawn(async move |_, cx| {
                                            let res = cx
                                                .background_executor()
                                                .spawn(async move {
                                                    crate::activity::delete_log_off_thread(
                                                        old_writer, &target,
                                                    )
                                                })
                                                .await;
                                            let _ = weak_panel.update(cx, |panel, cx| {
                                                match res {
                                                    Ok(files) => {
                                                        panel.logs = files;
                                                        panel.feedback = UiMessage::translated(
                                                            "日志已删除",
                                                            "Log deleted",
                                                        );
                                                    }
                                                    Err(e) => panel.feedback = e.to_string().into(),
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    }
                                    Ok(Err(e)) => {
                                        this.feedback = e.to_string().into();
                                        cx.notify();
                                    }
                                    Err(e) => {
                                        this.feedback = e.to_string().into();
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
            );
        }
        if let Some((path, text)) = &self.log_preview {
            let path = path.clone();
            let preview_scroll = scroll_handle("settings-log-preview-scroll", window, cx);
            panel = panel
                .child(
                    div()
                        .caption()
                        .child(self.label("文件预览（末尾 64 KiB）", "File preview (last 64 KiB)")),
                )
                .child(
                    div().flex().items_center().child(
                        ui_button::action("show-log-file", Treatment::Secondary, cx)
                            .label(self.label("定位完整日志", "Show full log file"))
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    ),
                )
                .child(
                    div()
                        .relative()
                        .max_h(px(260.))
                        .rounded(Radius::CONTROL)
                        .border_1()
                        .border_color(cx.theme().border.opacity(0.6))
                        .overflow_hidden()
                        .child(
                            div()
                                .id("settings-log-preview-box")
                                .max_h(px(260.))
                                .p(Space::CONTROL)
                                .overflow_y_scroll()
                                .track_scroll(&preview_scroll)
                                .min_w_0()
                                .whitespace_normal()
                                .font_family(cx.theme().mono_font_family.clone())
                                .caption()
                                .child(selectable_text("settings-log-preview-text", text.clone())),
                        )
                        .vertical_scrollbar(&preview_scroll),
                );
        } else {
            panel = panel.children(recent.into_iter().enumerate().map(|(idx, entry)| {
                div()
                    .caption()
                    .child(selectable_text(("settings-activity-recent", idx), entry))
            }));
        }
        panel
    }
}

/// Safely merge `mcpServers.ffcraft` into a Claude Desktop / Cursor JSON config file.
/// Preserves all existing MCP servers and writes a `.bak` backup before atomic replacement.
fn install_mcp_client_config(
    target: &std::path::Path,
    fft_path: &std::path::Path,
) -> Result<PathBuf, String> {
    let parent = target
        .parent()
        .ok_or_else(|| "Invalid config parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut root = if target.is_file() {
        let raw = fs::read_to_string(target).map_err(|e| e.to_string())?;
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() {
            serde_json::json!({})
        } else {
            let parsed: serde_json::Value =
                serde_json::from_str(trimmed).map_err(|e| format!("Existing JSON invalid: {e}"))?;
            let backup = target.with_extension("json.bak");
            if !backup.exists() {
                fs::copy(target, &backup)
                    .map_err(|e| format!("Failed to create backup {}: {e}", backup.display()))?;
            }
            parsed
        }
    } else {
        serde_json::json!({})
    };
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| "Root config must be a JSON object".to_owned())?;
    let servers = root_obj
        .entry("mcpServers".to_owned())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| "`mcpServers` field must be a JSON object".to_owned())?;
    servers.insert(
        "ffcraft".to_owned(),
        serde_json::json!({
            "command": core::display_path(fft_path),
            "args": []
        }),
    );
    let bytes = serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut tmp, &bytes).map_err(|e| e.to_string())?;
    tmp.persist(target).map_err(|e| e.error.to_string())?;
    Ok(target.to_path_buf())
}

#[cfg(test)]
mod mcp_config_tests {
    use super::*;

    #[test]
    fn install_mcp_config_preserves_existing_servers_and_writes_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("claude_desktop_config.json");
        fs::write(
            &target,
            r#"{"mcpServers":{"other":{"command":"node","args":["server.js"]}}}"#,
        )
        .unwrap();
        let mcp_bin = dir.path().join("ffcraft-mcp.exe");
        install_mcp_client_config(&target, &mcp_bin).expect("merge should succeed");
        assert!(target.with_extension("json.bak").is_file());
        let merged: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(merged["mcpServers"]["other"]["command"], "node");
        assert_eq!(
            merged["mcpServers"]["ffcraft"]["command"],
            mcp_bin.display().to_string()
        );
        assert_eq!(
            merged["mcpServers"]["ffcraft"]["args"],
            serde_json::json!([])
        );
    }
}
