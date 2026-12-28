//! Three-pane FFCraft AI Studio workspace:
//! - Left sidebar: multi-conversation session history (new chat, time groups, search, pin, rename, delete)
//! - Center canvas: clean document-style conversation stream with collapsible analysis trace,
//!   clickable output file pills, message action bars, and multi-line glowing composer
//! - Right inspector: collapsible Summary (workspace context, outputs, MCP sources) & live MCP Logs panel

use super::*;
use gpui_kit::component::input::Textarea;

fn ai_group_color(tag: &str, dark: bool) -> gpui_kit::Hsla {
    let hex = match (tag, dark) {
        ("emerald", true) => 0x34d399,
        ("emerald", false) => 0x10b981,
        ("amber", true) => 0xfbbf24,
        ("amber", false) => 0xd97706,
        ("violet", true) => 0xa78bfa,
        ("violet", false) => 0x7c3aed,
        ("rose", true) => 0xfb7185,
        ("rose", false) => 0xe11d48,
        ("cyan", true) => 0x22d3ee,
        ("cyan", false) => 0x0891b2,
        (_, true) => 0x60a5fa,
        (_, false) => 0x2563eb,
    };
    gpui_kit::Hsla::from(gpui_kit::rgb(hex))
}

impl TrialWorkspace {
    #[inline(never)]
    fn ai_agent_dropdown(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let running = self.ai_assistant.running;
        let open = self.ai_assistant.agent_menu_open && !running;

        let bounds_state =
            window.use_keyed_state("ai-agent-dropdown-bounds", cx, |_, _| Measured::default());
        let trigger_bounds = bounds_state.read(cx).clone();

        let reveal = motion::value_asymmetric(
            "ai-agent-menu-reveal",
            open,
            motion::PANEL,
            motion::COLLAPSE,
            window,
            cx,
        );
        let chevron_angle = if cx.reduce_motion() {
            if open { std::f32::consts::PI } else { 0. }
        } else {
            reveal * std::f32::consts::PI
        };

        let selected_info = self
            .ai_assistant
            .agents
            .iter()
            .find(|a| a.kind == self.ai_assistant.selected_agent);
        let selected_dot = match selected_info.map(|a| a.status) {
            Some(core::AiAgentStatus::Configured) => cx.theme().success,
            Some(core::AiAgentStatus::Installed | core::AiAgentStatus::BuiltinReady) => {
                cx.theme().primary
            }
            _ => muted.opacity(0.6),
        };
        let selected_has_mcp = selected_info.is_some_and(|a| a.is_available() && a.mcp_auto_attach);
        let selected_name = if self.ai_assistant.probing && self.ai_assistant.agents.is_empty() {
            self.text("识别引擎中…", "Scanning…")
        } else {
            self.ai_assistant.selected_agent.name(english)
        };

        let trigger_bg = if open {
            cx.theme().primary.opacity(if dark { 0.16 } else { 0.09 })
        } else if dark {
            gpui_kit::white().opacity(0.05)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf4f6fa))
        };
        let trigger_hover = if open {
            cx.theme().primary.opacity(if dark { 0.20 } else { 0.13 })
        } else if dark {
            gpui_kit::white().opacity(0.09)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xe9eef6))
        };
        let trigger_border = if open {
            cx.theme().primary.opacity(0.55)
        } else {
            border.opacity(0.75)
        };

        let mut wrapper = div()
            .relative()
            .flex_shrink_0()
            .child(
                ui_button::button("ai-agent-dropdown")
                    .h(px(28.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(trigger_border)
                    .disabled(running)
                    .tooltip(self.text(
                        "切换本地已登录 AI Agent 或内置规则引擎",
                        "Switch local signed-in AI Agent or built-in engine",
                    ))
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(trigger_bg)
                            .foreground(cx.theme().foreground)
                            .hover(trigger_hover)
                            .active(trigger_hover)
                            .shadow(false),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_ai_agent_menu(cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.5))
                            .child(div().size(px(6.)).rounded_full().bg(selected_dot))
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::MEDIUM)
                                    .max_w(px(126.))
                                    .truncate()
                                    .child(selected_name),
                            )
                            .when(selected_has_mcp, |el| {
                                el.child(
                                    div()
                                        .px(px(4.))
                                        .py(px(0.5))
                                        .rounded(px(4.))
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.20
                                        } else {
                                            0.11
                                        }))
                                        .text_size(scaled_px(9.))
                                        .line_height(scaled_px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if dark {
                                            cx.theme().sidebar_primary_foreground
                                        } else {
                                            cx.theme().primary
                                        })
                                        .child("MCP"),
                                )
                            })
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .size(px(12.))
                                    .text_color(muted)
                                    .rotate(gpui_kit::radians(chevron_angle)),
                            ),
                    ),
            )
            .child(measure(&trigger_bounds));

        if open || reveal > 0.005 {
            wrapper = wrapper.child(self.ai_agent_dropdown_menu(
                &trigger_bounds,
                open,
                reveal,
                window,
                cx,
            ));
        }

        wrapper.into_any_element()
    }

    #[inline(never)]
    fn ai_agent_dropdown_menu(
        &self,
        trigger_bounds: &Measured,
        open: bool,
        reveal: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let running = self.ai_assistant.running;

        let rect = trigger_bounds.get();
        let gap = px(6.);
        let slide = if cx.reduce_motion() {
            px(0.)
        } else {
            px(6. * (1. - reveal))
        };
        let menu_w = px(308.).min((window.viewport_size().width - px(32.)).max(px(220.)));
        let origin = point(rect.right(), rect.top() - gap + slide);
        let menu_alpha = (reveal * 1.4).clamp(0., 1.);

        let ready_count = self
            .ai_assistant
            .agents
            .iter()
            .filter(|a| a.is_available())
            .count();

        let mut ordered: Vec<(usize, &core::DetectedAiAgent)> =
            self.ai_assistant.agents.iter().enumerate().collect();
        ordered.sort_by_key(|(_, a)| !a.is_available());

        let mut list = div().flex().flex_col().gap(px(2.)).w_full();
        if ordered.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(12.))
                    .caption()
                    .text_color(muted)
                    .child(self.text(
                        "正在扫描本机已安装的 AI Agent…",
                        "Scanning installed local AI Agents…",
                    )),
            );
        } else {
            for (idx, agent) in ordered {
                let kind = agent.kind;
                let available = agent.is_available();
                let is_selected = self.ai_assistant.selected_agent == kind && available;
                let dot_color = match agent.status {
                    core::AiAgentStatus::Configured => cx.theme().success,
                    core::AiAgentStatus::Installed => cx.theme().primary,
                    core::AiAgentStatus::BuiltinReady => cx.theme().primary.opacity(0.75),
                    core::AiAgentStatus::NotFound => muted.opacity(0.38),
                };
                let detail = if english {
                    agent.detail_en.as_str()
                } else {
                    agent.detail_zh.as_str()
                };
                let row_bg = if is_selected {
                    cx.theme().primary.opacity(if dark { 0.16 } else { 0.09 })
                } else {
                    cx.theme().transparent
                };
                let row_hover = if dark {
                    gpui_kit::white().opacity(0.07)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xf0f4fa))
                };
                list = list.child(
                    div()
                        .id(("ai-agent-option", idx))
                        .w_full()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(7.))
                        .bg(row_bg)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .when(available, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(row_hover))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_ai_agent(kind, cx);
                                }))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .size(px(6.5))
                                                .flex_none()
                                                .rounded_full()
                                                .bg(dot_color),
                                        )
                                        .child(
                                            div()
                                                .caption()
                                                .font_weight(if is_selected {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(if available {
                                                    cx.theme().foreground
                                                } else {
                                                    muted.opacity(0.65)
                                                })
                                                .truncate()
                                                .child(kind.name(english)),
                                        )
                                        .child(
                                            div()
                                                .text_size(scaled_px(10.))
                                                .line_height(scaled_px(13.))
                                                .text_color(muted.opacity(if available {
                                                    0.82
                                                } else {
                                                    0.5
                                                }))
                                                .child(kind.provider()),
                                        )
                                        .when(available && agent.mcp_auto_attach, |el| {
                                            el.child(
                                                div()
                                                    .px(px(4.))
                                                    .py(px(0.5))
                                                    .rounded(px(4.))
                                                    .bg(cx.theme().primary.opacity(if dark {
                                                        0.18
                                                    } else {
                                                        0.10
                                                    }))
                                                    .text_size(scaled_px(9.5))
                                                    .line_height(scaled_px(12.))
                                                    .text_color(if dark {
                                                        cx.theme().sidebar_primary_foreground
                                                    } else {
                                                        cx.theme().primary
                                                    })
                                                    .child("MCP"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .pl(px(12.5))
                                        .text_size(scaled_px(10.5))
                                        .line_height(scaled_px(14.))
                                        .text_color(muted.opacity(if available {
                                            0.88
                                        } else {
                                            0.55
                                        }))
                                        .truncate()
                                        .child(detail.to_owned()),
                                ),
                        )
                        .when(is_selected, |el| {
                            el.child(
                                Icon::default()
                                    .data(include_bytes!("../assets/glisse/check.svg"))
                                    .size(px(14.))
                                    .flex_none()
                                    .text_color(cx.theme().success),
                            )
                        }),
                );
            }
        }

        let menu_scroll = scroll_handle("ai-agent-dropdown-scroll", window, cx);
        let row_count = self.ai_assistant.agents.len().max(1);
        let list_h = px((row_count as f32 * 48. + 10.).min(260.));
        let mut menu = div()
            .id("ai-agent-dropdown-menu")
            .when(open, |el| el.occlude())
            .w(menu_w)
            .opacity(menu_alpha)
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(Surface::Sheet.background(cx))
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(border.opacity(0.6))
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(self.text("本地 AI 引擎 / MCP", "Local AI Engine / MCP")),
                    )
                    .child(
                        div()
                            .text_size(scaled_px(10.5))
                            .line_height(scaled_px(14.))
                            .text_color(muted)
                            .child(if english {
                                format!("{ready_count} ready")
                            } else {
                                format!("{ready_count} 项可用")
                            }),
                    ),
            )
            .child(
                div()
                    .id("ai-agent-dropdown-list")
                    .track_scroll(&menu_scroll)
                    .h(list_h)
                    .overflow_y_scroll()
                    .p(px(5.))
                    .child(list),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(8.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(border.opacity(0.6))
                    .child(
                        ui_button::compact_action("ai-rescan-agents", Treatment::Secondary, cx)
                            .h(px(24.))
                            .px(px(8.))
                            .caption()
                            .label(if self.ai_assistant.probing {
                                self.text("扫描中…", "Scanning…")
                            } else {
                                self.text("重新识别", "Rescan")
                            })
                            .disabled(self.ai_assistant.probing || running)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_ai_agents_async(cx);
                            })),
                    )
                    .child(
                        div()
                            .text_size(scaled_px(10.))
                            .line_height(scaled_px(14.))
                            .text_color(muted)
                            .child(self.text("自动挂载本地 MCP", "Auto-attaches MCP")),
                    ),
            );

        if open {
            let bounds_for_out = trigger_bounds.clone();
            let weak = cx.weak_entity();
            menu = menu.on_mouse_down_out(move |event, _, cx| {
                if !bounds_for_out.get().contains(&event.position) {
                    let _ = weak.update(cx, |this, cx| this.close_ai_agent_menu(cx));
                }
            });
        }

        let pos =
            gpui_kit::base::Positioner::corner(gpui_kit::Anchor::BottomRight, origin).margin(gap);
        gpui_kit::deferred(if open { pos.occlude() } else { pos }.child(menu))
            .with_priority(20)
            .into_any_element()
    }

    #[inline(never)]
    fn ai_trigger_button(
        &self,
        id: &'static str,
        glyph: char,
        tooltip: &'static str,
        running: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let muted = cx.theme().muted_foreground;
        ui_button::button(id)
            .ghost()
            .size(px(24.))
            .px(px(0.))
            .rounded(px(6.))
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(muted)
            .label(glyph.to_string())
            .tooltip(tooltip)
            .disabled(running)
            .on_click(cx.listener(move |this, _, window, cx| {
                let cur = this.ai_assistant.prompt_input.read(cx).value().to_string();
                let next = if cur.is_empty() || cur.ends_with(' ') || cur.ends_with('\n') {
                    format!("{cur}{glyph}")
                } else {
                    format!("{cur} {glyph}")
                };
                this.ai_assistant
                    .prompt_input
                    .update(cx, |i, cx| i.set_value(next, window, cx));
                this.ai_assistant
                    .prompt_input
                    .read(cx)
                    .focus_handle(cx)
                    .focus(window, cx);
                this.update_ai_path_picker(cx);
                cx.notify();
            }))
    }

    #[inline(never)]
    fn ai_sidebar_session_row(
        &self,
        session: &AiChatSession,
        active_id: u64,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let muted = cx.theme().muted_foreground;
        let active_bg = if dark {
            gpui_kit::white().opacity(0.095)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xe8ecf4))
        };
        let hover_bg = if dark {
            gpui_kit::white().opacity(0.055)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xedf0f6))
        };
        let sid = session.id;
        let is_active = sid == active_id;
        let is_running_here =
            self.ai_assistant.running && self.ai_assistant.active_run_session_id == Some(sid);
        let is_renaming = self.ai_assistant.renaming_session_id == Some(sid);
        let is_moving = self.ai_assistant.moving_session_id == Some(sid);
        let current_group_id = session.group_id;
        let title = session.display_title(self.english);
        let pinned = session.pinned;

        if is_renaming {
            let rename_editor = Input::new(&self.ai_assistant.rename_session_input)
                .id("ai-session-rename-input")
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .text_size(scaled_px(12.))
                .w_full()
                .min_w_0();
            return div()
                .id(("ai-session-row-rename", sid))
                .w_full()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(active_bg)
                .border_1()
                .border_color(cx.theme().primary.opacity(0.6))
                .child(rename_editor)
                .into_any_element();
        }

        let row_group: gpui_kit::SharedString = format!("ai-sess-grp-{sid}").into();
        let row_line = div()
            .id(("ai-session-wrap", sid))
            .group(row_group.clone())
            .w_full()
            .h(px(34.))
            .px(px(4.))
            .rounded(px(8.))
            .bg(if is_active {
                active_bg
            } else {
                cx.theme().transparent
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(2.))
            .when(!is_active, |el| el.hover(move |s| s.bg(hover_bg)))
            .child(
                ui_button::button(("ai-session-row", sid))
                    .ghost()
                    .flex_1()
                    .min_w_0()
                    .h(px(30.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_ai_session(sid, window, cx);
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .when(is_running_here, |el| {
                                el.child(
                                    div()
                                        .size(px(6.))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(cx.theme().primary),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(scaled_px(12.5))
                                    .line_height(scaled_px(17.))
                                    .font_weight(if is_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_active {
                                        cx.theme().foreground
                                    } else {
                                        cx.theme().foreground.opacity(0.86)
                                    })
                                    .truncate()
                                    .child(title),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .flex_shrink_0()
                    .opacity(if is_active || is_moving { 1.0 } else { 0.0 })
                    .group_hover(row_group, |s| s.opacity(1.0))
                    .child(
                        ui_button::button(("ai-sess-pin", sid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .text_size(scaled_px(10.5))
                            .text_color(if pinned { cx.theme().primary } else { muted })
                            .label(if pinned { "★" } else { "☆" })
                            .tooltip(if pinned {
                                self.text("取消置顶", "Unpin")
                            } else {
                                self.text("置顶对话", "Pin conversation")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_pin_ai_session(sid, cx);
                            })),
                    )
                    .child(
                        ui_button::button(("ai-sess-move", sid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .icon(Icon::new(IconName::FolderOpen).size(px(11.)))
                            .text_color(if is_moving { cx.theme().primary } else { muted })
                            .tooltip(self.text("移动到组 ▸", "Move to group ▸"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_ai_move_session_menu(sid, cx);
                            })),
                    )
                    .child(
                        ui_button::button(("ai-sess-rename", sid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .text_size(scaled_px(10.5))
                            .text_color(muted)
                            .label("✎")
                            .tooltip(self.text("重命名", "Rename"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.begin_rename_ai_session(sid, window, cx);
                            })),
                    )
                    .when(!is_running_here, |el| {
                        el.child(
                            ui_button::button(("ai-sess-del", sid))
                                .ghost()
                                .size(px(20.))
                                .px(px(0.))
                                .rounded(px(5.))
                                .icon(ui_button::trash().size(px(11.5)))
                                .text_color(muted)
                                .tooltip(self.text("删除对话", "Delete conversation"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.delete_ai_session(sid, cx);
                                })),
                        )
                    }),
            );

        if !is_moving {
            return row_line.into_any_element();
        }

        let border = cx.theme().border;
        let menu_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1b202b))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };
        let mut move_menu = div()
            .w_full()
            .mt(px(2.))
            .mb(px(4.))
            .p(px(4.))
            .rounded(px(8.))
            .bg(menu_bg)
            .border_1()
            .border_color(border.opacity(0.9))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(scaled_px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(self.text("移动到组", "Move to group")),
            )
            .child(
                ui_button::button(("ai-sess-move-none", sid))
                    .ghost()
                    .w_full()
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.move_ai_session_to_group(sid, None, cx);
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(scaled_px(11.5))
                                    .text_color(cx.theme().foreground)
                                    .child(self.text("未分组", "Ungrouped")),
                            )
                            .when(current_group_id.is_none(), |el| {
                                el.child(
                                    Icon::new(IconName::Check)
                                        .size(px(11.))
                                        .text_color(cx.theme().primary),
                                )
                            }),
                    ),
            );

        for group in &self.ai_assistant.store.groups {
            let gid = group.id;
            let gname = group.display_name(self.english);
            let gcolor = ai_group_color(&group.color_tag, dark);
            let selected = current_group_id == Some(gid);
            move_menu = move_menu.child(
                ui_button::button(("ai-sess-move-to", (sid << 16) ^ gid))
                    .ghost()
                    .w_full()
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.move_ai_session_to_group(sid, Some(gid), cx);
                    }))
                    .child(
                        div()
                            .w_full()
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
                                    .child(div().size(px(7.)).rounded_full().bg(gcolor).flex_none())
                                    .child(
                                        div()
                                            .text_size(scaled_px(11.5))
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .child(gname),
                                    ),
                            )
                            .when(selected, |el| {
                                el.child(
                                    Icon::new(IconName::Check)
                                        .size(px(11.))
                                        .text_color(cx.theme().primary),
                                )
                            }),
                    ),
            );
        }

        move_menu = move_menu.child(
            ui_button::button(("ai-sess-move-new", sid))
                .ghost()
                .w_full()
                .h(px(24.))
                .px(px(6.))
                .rounded(px(5.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.create_ai_group_and_move_session(sid, window, cx);
                }))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            ui_button::plus()
                                .size(px(11.))
                                .text_color(cx.theme().primary),
                        )
                        .child(
                            div()
                                .text_size(scaled_px(11.))
                                .text_color(cx.theme().primary)
                                .child(self.text("新建组并移入", "New group & move")),
                        ),
                ),
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(row_line)
            .child(move_menu)
            .into_any_element()
    }

    #[inline(never)]
    fn ai_sidebar_group_header(
        &self,
        group: &crate::ai_history::AiChatGroup,
        member_count: usize,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let muted = cx.theme().muted_foreground;
        let active_bg = if dark {
            gpui_kit::white().opacity(0.095)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xe8ecf4))
        };
        let hover_bg = if dark {
            gpui_kit::white().opacity(0.05)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xedf0f6))
        };
        let gid = group.id;
        let is_renaming = self.ai_assistant.renaming_group_id == Some(gid);
        let gcolor = ai_group_color(&group.color_tag, dark);

        if is_renaming {
            let rename_editor = Input::new(&self.ai_assistant.rename_group_input)
                .id("ai-group-rename-input")
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .text_size(scaled_px(11.5))
                .w_full()
                .min_w_0();
            return div()
                .id(("ai-group-row-rename", gid))
                .w_full()
                .mt(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(7.))
                .bg(active_bg)
                .border_1()
                .border_color(cx.theme().primary.opacity(0.6))
                .child(rename_editor)
                .into_any_element();
        }

        let grp_hover: gpui_kit::SharedString = format!("ai-grp-hdr-{gid}").into();
        let gname = group.display_name(self.english);
        let collapsed = group.collapsed;

        div()
            .id(("ai-group-hdr", gid))
            .group(grp_hover.clone())
            .w_full()
            .mt(px(6.))
            .h(px(28.))
            .px(px(4.))
            .rounded(px(7.))
            .hover(move |s| s.bg(hover_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(2.))
            .child(
                div()
                    .id(("ai-group-toggle", gid))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_ai_group_collapsed(gid, cx);
                    }))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(11.))
                        .flex_none()
                        .text_color(muted),
                    )
                    .child(
                        div()
                            .id(("ai-group-dot", gid))
                            .size(px(8.))
                            .rounded_full()
                            .bg(gcolor)
                            .flex_none()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.cycle_ai_group_color(gid, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(scaled_px(11.5))
                            .line_height(scaled_px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground.opacity(0.92))
                            .truncate()
                            .child(gname),
                    )
                    .child(
                        div()
                            .text_size(scaled_px(10.))
                            .text_color(muted.opacity(0.85))
                            .flex_none()
                            .child(member_count.to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .flex_shrink_0()
                    .opacity(0.0)
                    .group_hover(grp_hover, |s| s.opacity(1.0))
                    .child(
                        ui_button::button(("ai-grp-new-chat", gid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .icon(ui_button::plus().size(px(11.)))
                            .text_color(muted)
                            .tooltip(self.text("在组内新建对话", "New chat in group"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.new_ai_session_in_group(Some(gid), window, cx);
                            })),
                    )
                    .child(
                        ui_button::button(("ai-grp-rename", gid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .text_size(scaled_px(10.5))
                            .text_color(muted)
                            .label("✎")
                            .tooltip(self.text("重命名组", "Rename group"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.begin_rename_ai_group(gid, window, cx);
                            })),
                    )
                    .child(
                        ui_button::button(("ai-grp-del", gid))
                            .ghost()
                            .size(px(20.))
                            .px(px(0.))
                            .rounded(px(5.))
                            .icon(ui_button::trash().size(px(11.)))
                            .text_color(muted)
                            .tooltip(self.text(
                                "删除组（对话保留并回落到未分组）",
                                "Delete group (keeps conversations as Ungrouped)",
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_ai_group(gid, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_sidebar_pane(
        &self,
        in_clip: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let sidebar_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x14171f))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf6f7fa))
        };
        let active_bg = if dark {
            gpui_kit::white().opacity(0.095)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xe8ecf4))
        };
        let hover_bg = if dark {
            gpui_kit::white().opacity(0.055)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xedf0f6))
        };

        let search_query = self
            .ai_assistant
            .sidebar_search_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let now_ms = crate::ai_history::now_unix_ms();
        let active_id = self.ai_assistant.store.active_session_id;
        let group_filter = self.ai_assistant.group_filter;
        let groups = &self.ai_assistant.store.groups;

        let mut sessions: Vec<&AiChatSession> = self
            .ai_assistant
            .store
            .sessions
            .iter()
            .filter(|s| {
                if let Some(target_gid) = group_filter
                    && s.group_id != target_gid
                {
                    return false;
                }
                if search_query.is_empty() {
                    return true;
                }
                s.display_title(english)
                    .to_lowercase()
                    .contains(&search_query)
                    || s.messages
                        .iter()
                        .any(|m| m.text.to_lowercase().contains(&search_query))
            })
            .collect();
        sessions.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at_unix_ms.cmp(&a.updated_at_unix_ms))
        });

        let sidebar_scroll = scroll_handle("ai-sessions-sidebar-scroll", window, cx);
        let mut list = div().flex().flex_col().gap(px(2.)).w_full();

        if !groups.is_empty() && search_query.is_empty() && group_filter.is_none() {
            // 1. Custom project groups (collapsible, with member count & quick actions)
            for group in groups {
                let members: Vec<&AiChatSession> = sessions
                    .iter()
                    .copied()
                    .filter(|s| s.group_id == Some(group.id))
                    .collect();
                list = list.child(self.ai_sidebar_group_header(group, members.len(), cx));
                if !group.collapsed {
                    if members.is_empty() {
                        list = list.child(
                            div()
                                .pl(px(22.))
                                .py(px(3.))
                                .text_size(scaled_px(11.))
                                .text_color(muted.opacity(0.75))
                                .child(self.text("暂无对话 · 点击 + 新建", "Empty · click +")),
                        );
                    } else {
                        for session in members {
                            list = list.child(
                                div()
                                    .pl(px(10.))
                                    .w_full()
                                    .child(self.ai_sidebar_session_row(session, active_id, cx)),
                            );
                        }
                    }
                }
            }

            // 2. Ungrouped conversations grouped by Pinned + Time bucket
            let ungrouped: Vec<&AiChatSession> = sessions
                .iter()
                .copied()
                .filter(|s| s.group_id.is_none())
                .collect();
            if !ungrouped.is_empty() {
                let mut last_group: Option<crate::ai_history::SessionTimeGroup> = None;
                for session in ungrouped {
                    let tgroup = crate::ai_history::session_time_group(session, now_ms);
                    if last_group != Some(tgroup) {
                        last_group = Some(tgroup);
                        list = list.child(
                            div()
                                .px(px(10.))
                                .pt(px(10.))
                                .pb(px(3.))
                                .text_size(scaled_px(10.5))
                                .line_height(scaled_px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted.opacity(0.85))
                                .child(tgroup.label(english)),
                        );
                    }
                    list = list.child(self.ai_sidebar_session_row(session, active_id, cx));
                }
            }
        } else if sessions.is_empty() {
            list = list.child(
                div()
                    .px(px(10.))
                    .py(px(14.))
                    .caption()
                    .text_color(muted)
                    .child(self.text("没有匹配的对话记录", "No matching conversations")),
            );
        } else {
            let mut last_group: Option<crate::ai_history::SessionTimeGroup> = None;
            for session in sessions {
                let tgroup = crate::ai_history::session_time_group(session, now_ms);
                if last_group != Some(tgroup) {
                    last_group = Some(tgroup);
                    list = list.child(
                        div()
                            .px(px(10.))
                            .pt(px(10.))
                            .pb(px(3.))
                            .text_size(scaled_px(10.5))
                            .line_height(scaled_px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted.opacity(0.85))
                            .child(tgroup.label(english)),
                    );
                }
                list = list.child(self.ai_sidebar_session_row(session, active_id, cx));
            }
        }

        let group_filter_strip = (!groups.is_empty()).then(|| {
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .pt(px(2.));
            let chip = |id: (&'static str, u64),
                        label: String,
                        dot: Option<gpui_kit::Hsla>,
                        active: bool| {
                let bg = if active {
                    cx.theme().primary.opacity(if dark { 0.22 } else { 0.13 })
                } else if dark {
                    gpui_kit::white().opacity(0.05)
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xeaeef5))
                };
                div()
                    .id(id)
                    .px(px(7.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(bg)
                    .border_1()
                    .border_color(if active {
                        cx.theme().primary.opacity(0.45)
                    } else {
                        cx.theme().transparent
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .children(dot.map(|c| div().size(px(6.)).rounded_full().bg(c).flex_none()))
                    .child(
                        div()
                            .text_size(scaled_px(10.5))
                            .line_height(scaled_px(14.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { cx.theme().primary } else { muted })
                            .max_w(px(90.))
                            .truncate()
                            .child(label),
                    )
            };
            row = row.child(
                chip(
                    ("ai-grp-filter-all", 0),
                    self.text("全部", "All").to_owned(),
                    None,
                    group_filter.is_none(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_ai_group_filter(None, cx);
                })),
            );
            for g in groups {
                let gid = g.id;
                let gcolor = ai_group_color(&g.color_tag, dark);
                row = row.child(
                    chip(
                        ("ai-grp-filter", gid),
                        g.display_name(english),
                        Some(gcolor),
                        group_filter == Some(Some(gid)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_ai_group_filter(Some(Some(gid)), cx);
                    })),
                );
            }
            row = row.child(
                chip(
                    ("ai-grp-filter-none", 1),
                    self.text("未分组", "Ungrouped").to_owned(),
                    None,
                    group_filter == Some(None),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_ai_group_filter(Some(None), cx);
                })),
            );
            row
        });

        let ready_engines = self
            .ai_assistant
            .agents
            .iter()
            .filter(|a| a.is_available())
            .count();

        div()
            .w(px(236.))
            .flex_none()
            .h_full()
            .min_h_0()
            .when(!in_clip, |el| {
                el.rounded_tl(px(13.))
                    .rounded_bl(px(13.))
                    .bg(sidebar_bg)
                    .border_r_1()
                    .border_color(border.opacity(0.75))
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(46.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .min_w_0()
                            .child(
                                div()
                                    .size(px(22.))
                                    .rounded(px(6.))
                                    .bg(cx.theme().primary.opacity(if dark { 0.20 } else { 0.12 }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_none()
                                    .child(ui_button::ai_mcp().size(px(13.)).text_color(if dark {
                                        cx.theme().sidebar_primary_foreground
                                    } else {
                                        cx.theme().primary
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(scaled_px(13.5))
                                    .line_height(scaled_px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child("FFCraft AI"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .flex_shrink_0()
                            .child(
                                ui_button::button("ai-sidebar-search-btn")
                                    .ghost()
                                    .size(px(26.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(Icon::new(IconName::Search).size(px(13.5)))
                                    .text_color(if self.ai_assistant.sidebar_search_open {
                                        cx.theme().primary
                                    } else {
                                        muted
                                    })
                                    .tooltip(self.text("搜索历史对话", "Search conversations"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_ai_sidebar_search(window, cx);
                                    })),
                            )
                            .child(
                                ui_button::button("ai-sidebar-toggle")
                                    .ghost()
                                    .size(px(26.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(ui_button::sidebar().size(px(14.)))
                                    .text_color(muted)
                                    .tooltip(self.text("收起历史栏", "Collapse sidebar"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_ai_sidebar(cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(8.))
                    .pb(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                ui_button::button("ai-new-session-btn")
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(32.))
                                    .px(px(9.))
                                    .rounded(px(8.))
                                    .custom(
                                        ButtonCustomVariant::new(cx)
                                            .color(cx.theme().transparent)
                                            .foreground(cx.theme().foreground)
                                            .hover(hover_bg)
                                            .active(active_bg)
                                            .shadow(false),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.new_ai_session(window, cx);
                                    }))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(7.))
                                            .child(
                                                ui_button::plus().size(px(13.5)).text_color(
                                                    cx.theme().foreground.opacity(0.85),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(scaled_px(12.5))
                                                    .line_height(scaled_px(17.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate()
                                                    .child(self.text("新对话", "New chat")),
                                            ),
                                    ),
                            )
                            .child(
                                ui_button::button("ai-new-group-btn")
                                    .flex_none()
                                    .h(px(32.))
                                    .px(px(8.))
                                    .rounded(px(8.))
                                    .custom(
                                        ButtonCustomVariant::new(cx)
                                            .color(cx.theme().transparent)
                                            .foreground(muted)
                                            .hover(hover_bg)
                                            .active(active_bg)
                                            .shadow(false),
                                    )
                                    .tooltip(self.text(
                                        "新建项目分组（按项目归档对话）",
                                        "New project group",
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_ai_group(window, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .child(
                                                Icon::new(IconName::FolderOpen)
                                                    .size(px(13.))
                                                    .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .text_size(scaled_px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(self.text("新建组", "Group")),
                                            ),
                                    ),
                            ),
                    )
                    .children(group_filter_strip)
                    .children(
                        motion::collapse_progress(
                            "ai-sidebar-search-collapse",
                            self.ai_assistant.sidebar_search_open,
                            window,
                            cx,
                        )
                        .map(|(prog, alpha, measure)| {
                            motion::wrap_collapse(
                                self.ai_assistant.sidebar_search_open,
                                prog,
                                alpha,
                                &measure,
                                px(6.),
                                div()
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(7.))
                                    .border_1()
                                    .border_color(border.opacity(0.8))
                                    .bg(cx.theme().background)
                                    .child(
                                        Input::new(&self.ai_assistant.sidebar_search_input)
                                            .id("ai-sidebar-search-input")
                                            .appearance(false)
                                            .bordered(false)
                                            .focus_bordered(false)
                                            .text_size(scaled_px(12.))
                                            .w_full(),
                                    ),
                            )
                        }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("ai-sessions-sidebar-list")
                            .track_scroll(&sidebar_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .px(px(8.))
                            .pb(px(10.))
                            .child(list),
                    )
                    .vertical_scrollbar(&sidebar_scroll),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(10.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(border.opacity(0.65))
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
                            .child(div().size(px(6.5)).flex_none().rounded_full().bg(
                                if ready_engines > 0 {
                                    cx.theme().success
                                } else {
                                    muted
                                },
                            ))
                            .child(
                                div()
                                    .text_size(scaled_px(11.))
                                    .line_height(scaled_px(15.))
                                    .text_color(muted)
                                    .truncate()
                                    .child(if english {
                                        format!("{ready_engines} engine(s) ready")
                                    } else {
                                        format!("{ready_engines} 个本地引擎就绪")
                                    }),
                            ),
                    )
                    .child(
                        ui_button::button("ai-open-settings")
                            .ghost()
                            .h(px(24.))
                            .px(px(6.))
                            .rounded(px(6.))
                            .icon(Icon::new(IconName::Settings).size(px(13.)))
                            .text_size(scaled_px(11.))
                            .text_color(muted)
                            .label(self.text("设置", "Settings"))
                            .tooltip(self.text(
                                "在设置中配置对话保留周期与 MCP 客户端",
                                "Configure chat retention period & MCP clients in Settings",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ai_assistant.agent_menu_open = false;
                                this.close_ai_path_picker(cx);
                                this.open_mcp_settings(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_inspector_summary(
        &self,
        mcp_dot: gpui_kit::Hsla,
        mcp_state_label: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let card_bg = if dark {
            gpui_kit::white().opacity(0.04)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf2f4f8))
        };
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let mcp_count = self.mcp_events.len();

        let active_session = self.ai_assistant.store.active_session();
        let outputs = active_session.all_output_files();
        let used_tools = active_session.all_mcp_tools();
        let mode_rows: Vec<&Row> = self.rows.iter().filter(|r| r.mode == self.mode).collect();
        let mode_label = match self.mode {
            Mode::Media => self.text("影音模式", "Media"),
            Mode::Audio => self.text("音频模式", "Audio"),
            Mode::Image => self.text("图片模式", "Image"),
            Mode::Pdf => self.text("PDF 模式", "PDF"),
        };

        let mut ctx_section = div().flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(scaled_px(11.5))
                        .line_height(scaled_px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(self.text("上下文", "Context")),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(card_bg)
                        .text_size(scaled_px(10.5))
                        .line_height(scaled_px(14.))
                        .text_color(muted)
                        .child(mode_label),
                ),
        );

        if self.ai_assistant.attached_files.is_empty() && mode_rows.is_empty() {
            ctx_section = ctx_section.child(
                div()
                    .text_size(scaled_px(11.5))
                    .line_height(scaled_px(16.))
                    .text_color(muted.opacity(0.8))
                    .child(self.text(
                        "尚未导入文件，拖入媒体或使用 @ 引用",
                        "No files yet. Drop media or type @",
                    )),
            );
        } else {
            let mut files_col = div().flex().flex_col().gap(px(4.));
            let mut seen = HashSet::new();
            for path in self
                .ai_assistant
                .attached_files
                .iter()
                .chain(mode_rows.iter().map(|r| &r.input))
                .take(10)
            {
                if !seen.insert(path.clone()) {
                    continue;
                }
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                let click_path = path.clone();
                let idx = seen.len();
                let hover_tint = cx.theme().primary.opacity(if dark { 0.14 } else { 0.08 });
                files_col = files_col.child(
                    div()
                        .id(("ai-ctx-file", idx))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .bg(card_bg)
                        .hover(move |s| s.bg(hover_tint))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.insert_ai_file_mention(&click_path, window, cx);
                        }))
                        .child(
                            Icon::new(IconName::File)
                                .size(px(12.5))
                                .flex_none()
                                .text_color(muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(scaled_px(11.5))
                                .line_height(scaled_px(15.))
                                .truncate()
                                .text_color(cx.theme().foreground)
                                .child(name),
                        ),
                );
            }
            ctx_section = ctx_section.child(files_col);
        }

        let mut out_section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(10.))
            .border_t_1()
            .border_color(border.opacity(0.55))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(scaled_px(11.5))
                            .line_height(scaled_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(self.text("输出内容", "Outputs")),
                    )
                    .when(!outputs.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(scaled_px(10.5))
                                .text_color(muted)
                                .child(format!("{}", outputs.len())),
                        )
                    }),
            );
        if outputs.is_empty() {
            out_section = out_section.child(
                div()
                    .text_size(scaled_px(11.5))
                    .line_height(scaled_px(16.))
                    .text_color(muted.opacity(0.8))
                    .child(self.text("本对话尚未生成输出文件", "No output files yet")),
            );
        } else {
            for (idx, (path, bytes)) in outputs.iter().enumerate() {
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                let size_str = bytes.map(file_size).unwrap_or_default();
                let reveal = path.clone();
                let import = path.clone();
                out_section = out_section.child(
                    div()
                        .p(px(8.))
                        .rounded(px(8.))
                        .bg(card_bg)
                        .border_1()
                        .border_color(border.opacity(0.6))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(scaled_px(12.))
                                        .line_height(scaled_px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .text_color(cx.theme().foreground)
                                        .child(name),
                                )
                                .when(!size_str.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .flex_none()
                                            .text_size(scaled_px(10.5))
                                            .text_color(muted)
                                            .child(size_str),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    ui_button::compact_action(
                                        ("ai-sum-reveal", idx),
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .h(px(22.))
                                    .px(px(7.))
                                    .text_size(scaled_px(10.5))
                                    .label(self.text("定位", "Locate"))
                                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                                )
                                .child(
                                    ui_button::compact_action(
                                        ("ai-sum-import", idx),
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .h(px(22.))
                                    .px(px(7.))
                                    .text_size(scaled_px(10.5))
                                    .label(self.text("打开", "Open"))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.import_ai_output_to_workspace(
                                                import.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        ),
                );
            }
        }

        let mcp_section =
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .pt(px(10.))
                .border_t_1()
                .border_color(border.opacity(0.55))
                .child(
                    div()
                        .text_size(scaled_px(11.5))
                        .line_height(scaled_px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(self.text("来源与 MCP", "Sources & MCP")),
                )
                .child(
                    div()
                        .px(px(8.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(card_bg)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(div().size(px(6.5)).rounded_full().bg(mcp_dot))
                                .child(
                                    div()
                                        .text_size(scaled_px(11.5))
                                        .line_height(scaled_px(15.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(mcp_state_label),
                                ),
                        )
                        .child(div().text_size(scaled_px(10.5)).text_color(muted).child(
                            if english {
                                format!("{mcp_count} logs")
                            } else {
                                format!("{mcp_count} 条日志")
                            },
                        )),
                )
                .when(!used_tools.is_empty(), |col| {
                    col.child(div().flex().flex_wrap().gap(px(4.)).children(
                        used_tools.into_iter().take(8).map(|tool| {
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .bg(cx.theme().primary.opacity(if dark { 0.16 } else { 0.09 }))
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(scaled_px(10.))
                                .text_color(accent)
                                .child(tool)
                        }),
                    ))
                })
                .child(
                    ui_button::compact_action("ai-summary-jump-mcp", Treatment::Secondary, cx)
                        .w_full()
                        .h(px(28.))
                        .caption()
                        .label(self.text("查看 MCP 实时日志 →", "View MCP Logs →"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_ai_mcp_logs(cx);
                        })),
                );

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(ctx_section)
            .child(out_section)
            .child(mcp_section)
            .into_any_element()
    }

    #[inline(never)]
    fn ai_inspector_mcp_logs(
        &self,
        mcp_dot: gpui_kit::Hsla,
        mcp_state_label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let card_bg = if dark {
            gpui_kit::white().opacity(0.04)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf2f4f8))
        };
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };

        let mut col = div().flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .min_w_0()
                        .child(div().size(px(6.5)).rounded_full().bg(mcp_dot))
                        .child(
                            div()
                                .text_size(scaled_px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(mcp_state_label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .flex_shrink_0()
                        .child(
                            ui_button::compact_action(
                                "ai-mcp-log-refresh",
                                Treatment::Secondary,
                                cx,
                            )
                            .h(px(22.))
                            .px(px(6.))
                            .text_size(scaled_px(10.5))
                            .label(self.text("刷新", "Refresh"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_mcp_overview(cx);
                                this.refresh_mcp_events_async(cx);
                            })),
                        )
                        .when(!self.mcp_events.is_empty(), |row| {
                            row.child(
                                ui_button::button("ai-mcp-log-clear")
                                    .ghost()
                                    .h(px(22.))
                                    .px(px(6.))
                                    .text_size(scaled_px(10.5))
                                    .text_color(muted)
                                    .label(self.text("清空", "Clear"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_mcp_events_async(cx);
                                    })),
                            )
                        }),
                ),
        );

        if self.mcp_events.is_empty() {
            col = col.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border.opacity(0.55))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().caption().text_color(muted).child(self.text(
                        "暂无 MCP 调用日志。在 FFCraft AI 中发送处理任务，或使用已接入的外部 AI 客户端调用 ffc mcp 工具后，此处会实时记录每次调用详情。",
                        "No MCP logs yet. Run a task in FFCraft AI or call `ffc mcp` from an external client to see live tool traces here.",
                    )))
                    .child(
                        ui_button::compact_action("ai-mcp-log-setup", Treatment::Secondary, cx)
                            .h(px(26.))
                            .caption()
                            .label(self.text("外部 MCP 客户端配置", "External MCP Setup"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_mcp_overview(cx);
                                this.show_mcp_sheet(window, cx);
                            })),
                    ),
            );
            return col.into_any_element();
        }

        for (idx, ev) in self.mcp_events.iter().rev().take(60).enumerate() {
            let ev_ts = ev.timestamp_unix_ms;
            let ev_anim_key = format!("{ev_ts}-{idx}");
            let expanded = self.ai_assistant.expanded_mcp_event == Some((ev_ts, idx));
            let ev_chev = motion::value_asymmetric(
                ("ai-mcp-ev-chev", ev_anim_key.clone()),
                expanded,
                motion::EXPAND,
                motion::COLLAPSE,
                window,
                cx,
            );
            let ev_chev_rad = if cx.reduce_motion() {
                if expanded {
                    0.0
                } else {
                    -std::f32::consts::FRAC_PI_2
                }
            } else {
                -std::f32::consts::FRAC_PI_2 * (1.0 - ev_chev)
            };
            let badge_color = if ev.ok {
                cx.theme().success
            } else {
                cx.theme().danger
            };
            let ts_str = crate::ai_history::format_timestamp(ev_ts);
            let client_name = if ev.client.is_empty() {
                "MCP".to_owned()
            } else {
                ev.client.clone()
            };
            let copy_blob = format!(
                "[{}] {} ({} · {}ms)\n{}\n{}",
                if ev.ok { "OK" } else { "ERR" },
                ev.tool,
                client_name,
                ev.duration_ms,
                ev.summary,
                ev.output_preview
            );
            col = col.child(
                div()
                    .id(("ai-mcp-ev-wrap", idx))
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(card_bg)
                    .border_1()
                    .border_color(if expanded {
                        cx.theme().primary.opacity(0.45)
                    } else {
                        border.opacity(0.55)
                    })
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        ui_button::button(("ai-mcp-ev-card", idx))
                            .ghost()
                            .w_full()
                            .h(px(22.))
                            .px(px(0.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_ai_mcp_event_detail(ev_ts, idx, cx);
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_size(scaled_px(10.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(badge_color)
                                                    .child(if ev.ok { "OK" } else { "ERR" }),
                                            )
                                            .child(
                                                div()
                                                    .font_family(
                                                        cx.theme().mono_font_family.clone(),
                                                    )
                                                    .text_size(scaled_px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(accent)
                                                    .truncate()
                                                    .child(ev.tool.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.))
                                            .text_size(scaled_px(10.))
                                            .text_color(muted)
                                            .child(format!("{}ms", ev.duration_ms))
                                            .child(
                                                Icon::new(IconName::ChevronDown)
                                                    .size(px(11.))
                                                    .text_color(muted)
                                                    .rotate(gpui_kit::radians(ev_chev_rad)),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.))
                            .text_size(scaled_px(10.5))
                            .text_color(muted)
                            .child(div().truncate().child(client_name))
                            .child(div().flex_none().child(ts_str)),
                    )
                    .when(!ev.summary.is_empty(), |card| {
                        card.child(
                            div()
                                .text_size(scaled_px(11.))
                                .line_height(scaled_px(15.))
                                .text_color(cx.theme().foreground.opacity(0.86))
                                .whitespace_normal()
                                .child(ev.summary.clone()),
                        )
                    })
                    .children(
                        motion::collapse_progress(
                            ("ai-mcp-ev-body", ev_anim_key),
                            expanded,
                            window,
                            cx,
                        )
                        .map(|(prog, alpha, measure)| {
                            motion::wrap_collapse(
                                expanded,
                                prog,
                                alpha,
                                &measure,
                                px(4.),
                                div()
                                    .mt(px(3.))
                                    .pt(px(5.))
                                    .border_t_1()
                                    .border_color(border.opacity(0.5))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .when(!ev.output_preview.is_empty(), |box_el| {
                                        box_el.child(
                                            div()
                                                .p(px(6.))
                                                .rounded(px(6.))
                                                .bg(cx.theme().background.opacity(0.75))
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_size(scaled_px(10.5))
                                                .line_height(scaled_px(14.5))
                                                .text_color(muted)
                                                .whitespace_normal()
                                                .child(ev.output_preview.clone()),
                                        )
                                    })
                                    .child(
                                        div().flex().justify_end().child(
                                            ui_button::button(("ai-mcp-ev-copy", idx))
                                                .ghost()
                                                .h(px(20.))
                                                .px(px(6.))
                                                .text_size(scaled_px(10.))
                                                .icon(ui_button::copy().size(px(11.)))
                                                .label(self.text("复制日志", "Copy"))
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            copy_blob.clone(),
                                                        ),
                                                    );
                                                }),
                                        ),
                                    ),
                            )
                        }),
                    ),
            );
        }

        col.into_any_element()
    }

    #[inline(never)]
    fn ai_inspector_pane(
        &self,
        in_clip: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let panel_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x151921))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xfafbfd))
        };
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };

        let active_tab = self.ai_assistant.inspector_tab;
        let mcp_count = self.mcp_events.len();
        let body_scroll = scroll_handle("ai-inspector-body-scroll", window, cx);

        let (mcp_dot, mcp_state_label) = match self.mcp_overview.summary {
            core::McpConnectionSummary::Busy => {
                (cx.theme().primary, self.text("MCP 运行中", "MCP Busy"))
            }
            core::McpConnectionSummary::Connected => {
                (cx.theme().success, self.text("MCP 已连接", "MCP Connected"))
            }
            core::McpConnectionSummary::Standby => {
                (cx.theme().warning, self.text("MCP 待机就绪", "MCP Standby"))
            }
            core::McpConnectionSummary::Disconnected => {
                (muted, self.text("本地引擎待命", "Local Ready"))
            }
            core::McpConnectionSummary::Unavailable => (
                cx.theme().danger,
                self.text("缺少 ffc.exe", "ffc.exe Missing"),
            ),
        };

        let body = match active_tab {
            AiInspectorTab::Summary => self.ai_inspector_summary(mcp_dot, mcp_state_label, cx),
            AiInspectorTab::McpLog => {
                self.ai_inspector_mcp_logs(mcp_dot, mcp_state_label, window, cx)
            }
        };
        let tab_t = if cx.reduce_motion() {
            1.0
        } else {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(self.ai_assistant.inspector_tab_started)
                .as_secs_f32();
            let t = motion::ease_enter(elapsed / 0.16);
            if t < 1.0 {
                window.request_animation_frame();
            }
            t
        };
        let tab_dx = if cx.reduce_motion() {
            px(0.)
        } else {
            px((self.ai_assistant.inspector_tab_dir as f32) * 5.0 * (1.0 - tab_t))
        };
        let body = div()
            .relative()
            .left(tab_dx)
            .opacity(0.32 + 0.68 * tab_t)
            .child(body);

        let track_bounds = window
            .use_keyed_state("ai-insp-tab-track", cx, |_, _| Measured::default())
            .read(cx)
            .clone();
        let tab0_bounds = window
            .use_keyed_state("ai-insp-tab-0", cx, |_, _| Measured::default())
            .read(cx)
            .clone();
        let tab1_bounds = window
            .use_keyed_state("ai-insp-tab-1", cx, |_, _| Measured::default())
            .read(cx)
            .clone();
        let tr_rect = track_bounds.get();
        let active_rect = if active_tab == AiInspectorTab::Summary {
            tab0_bounds.get()
        } else {
            tab1_bounds.get()
        };
        let has_measured_pill = f32::from(active_rect.size.width) > 4.0;
        let target_pill_x = if has_measured_pill {
            active_rect.origin.x - tr_rect.origin.x
        } else if active_tab == AiInspectorTab::Summary {
            px(0.)
        } else {
            px(56.)
        };
        let target_pill_w = if has_measured_pill {
            active_rect.size.width
        } else {
            px(56.)
        };
        let pill_x = motion::spring_value(
            "ai-insp-tab-pill-x",
            target_pill_x,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        let pill_w = motion::spring_value(
            "ai-insp-tab-pill-w",
            target_pill_w,
            motion::fast_spatial_spring(),
            window,
            cx,
        );

        let tab_btn = |id: &'static str,
                       tab: AiInspectorTab,
                       label: &'static str,
                       badge: Option<String>,
                       bounds: Measured,
                       cx: &mut Context<Self>| {
            let selected = active_tab == tab;
            div().relative().child(measure(&bounds)).child(
                ui_button::button(id)
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(if !has_measured_pill && selected {
                                cx.theme().primary.opacity(if dark { 0.18 } else { 0.11 })
                            } else {
                                cx.theme().transparent
                            })
                            .foreground(if selected { accent } else { muted })
                            .hover(if selected {
                                cx.theme().transparent
                            } else if dark {
                                gpui_kit::white().opacity(0.06)
                            } else {
                                gpui_kit::Hsla::from(gpui_kit::rgb(0xedf0f6))
                            })
                            .active(cx.theme().primary.opacity(0.10))
                            .shadow(false),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_ai_inspector_tab(tab, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                div()
                                    .text_size(scaled_px(12.))
                                    .line_height(scaled_px(16.))
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .child(label),
                            )
                            .when_some(badge, |el, count| {
                                el.child(
                                    div()
                                        .px(px(4.5))
                                        .py(px(0.5))
                                        .rounded_full()
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.24
                                        } else {
                                            0.14
                                        }))
                                        .text_size(scaled_px(9.5))
                                        .line_height(scaled_px(12.))
                                        .text_color(accent)
                                        .child(count),
                                )
                            }),
                    ),
            )
        };

        let summary_btn = tab_btn(
            "ai-inspector-tab-summary",
            AiInspectorTab::Summary,
            self.text("摘要", "Summary"),
            None,
            tab0_bounds,
            cx,
        );
        let mcp_btn = tab_btn(
            "ai-inspector-tab-mcp",
            AiInspectorTab::McpLog,
            self.text("MCP 日志", "MCP Logs"),
            (mcp_count > 0).then(|| mcp_count.to_string()),
            tab1_bounds,
            cx,
        );

        div()
            .w(px(276.))
            .flex_none()
            .h_full()
            .min_h_0()
            .when(!in_clip, |el| {
                el.rounded_tr(px(13.))
                    .rounded_br(px(13.))
                    .bg(panel_bg)
                    .border_l_1()
                    .border_color(border.opacity(0.75))
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(46.))
                    .px(px(10.))
                    .border_b_1()
                    .border_color(border.opacity(0.65))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(measure(&track_bounds))
                            .when(has_measured_pill, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left(pill_x)
                                        .w(pill_w)
                                        .rounded(px(6.))
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.18
                                        } else {
                                            0.11
                                        })),
                                )
                            })
                            .child(summary_btn)
                            .child(mcp_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .flex_shrink_0()
                            .child(
                                ui_button::button("ai-inspector-close")
                                    .ghost()
                                    .size(px(26.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(ui_button::sidebar().size(px(14.)))
                                    .text_color(muted)
                                    .tooltip(self.text("收起右侧栏", "Hide panel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_ai_inspector(cx);
                                    })),
                            )
                            .child(
                                ui_button::button("workspace-sheet-close")
                                    .accessibility_id("trial.sheet.close")
                                    .ghost()
                                    .size(px(26.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(IconName::Close)
                                    .accessibility_label(self.text("关闭", "Close"))
                                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_sheet(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("ai-inspector-body")
                            .track_scroll(&body_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .p(px(12.))
                            .child(body),
                    )
                    .vertical_scrollbar(&body_scroll),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_empty_state(&self, elapsed_secs: f32, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let reduce_motion = cx.reduce_motion();
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };

        let suggestions: &[(&str, &str)] = match self.mode {
            Mode::Audio => &[
                (
                    "人声响度均衡并转 M4A",
                    "Master voice audio with loudnorm and export M4A",
                ),
                (
                    "制作无缝循环游戏音频 WAV (1.5秒淡化)",
                    "Make a seamless looping WAV with 1.5s crossfade",
                ),
                (
                    "转成高效 96kbps Opus",
                    "Convert selected audio to 96kbps Opus",
                ),
                (
                    "按播客规范执行媒体 QC 体检",
                    "Run podcast Media QC audit on selected audio",
                ),
            ],
            Mode::Image => &[
                (
                    "按 Unity 手游规范体检并对齐 POT 导出 DDS (BC3)",
                    "Audit for Unity Mobile QC, align POT & export DDS BC3",
                ),
                (
                    "法线贴图翻转绿通道 (DX↔GL) 并归一化",
                    "Flip normal green channel (DX<->GL) and renormalize",
                ),
                (
                    "一键生成全平台 App 图标包 (Win/macOS/iOS/Android)",
                    "Generate full cross-platform App Icon Pack",
                ),
                (
                    "压到 200KB 内转 WebP 并清除隐私元数据",
                    "Compress under 200KB WebP & strip EXIF privacy",
                ),
            ],
            Mode::Pdf => &[
                ("查看 PDF 页数与信息", "Inspect PDF pages and metadata"),
                ("压缩 PDF 体积", "Compress PDF file size"),
                (
                    "把 PDF 每页导出为 PNG 图片",
                    "Export PDF pages as PNG images",
                ),
                (
                    "合并当前队列里的 PDF",
                    "Merge queued PDF files into one document",
                ),
            ],
            Mode::Media => &[
                (
                    "压到 20MB 内发微信",
                    "Compress under 20MB for WeChat/Discord",
                ),
                (
                    "转左彩右灰 MP4（手游/直播透明特效）",
                    "Convert alpha video to Left-Color/Right-Alpha MP4",
                ),
                (
                    "录屏 VFR 转 60fps CFR + ACES 电影色调",
                    "Convert VFR capture to 60fps CFR with ACES Filmic look",
                ),
                (
                    "按影视规范做资产 QC 体检并报告问题",
                    "Run broadcast Media QC audit and report issues",
                ),
            ],
        };

        let mut chips_grid = div().grid().grid_cols(2).gap(Space::CONTROL).w_full();
        for (idx, &(zh, en)) in suggestions.iter().enumerate() {
            let text = if english { en } else { zh };
            let fill_prompt = text.to_owned();
            let card_bg = if dark {
                gpui_kit::white().opacity(0.035)
            } else {
                gpui_kit::Hsla::from(gpui_kit::rgb(0xf7f9fc))
            };
            let card_hover = cx.theme().primary.opacity(if dark { 0.13 } else { 0.07 });
            chips_grid = chips_grid.child(
                ui_button::button(("ai-suggest", idx))
                    .h(px(46.))
                    .px(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border.opacity(0.65))
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(card_bg)
                            .foreground(cx.theme().foreground)
                            .hover(card_hover)
                            .active(cx.theme().primary.opacity(if dark { 0.19 } else { 0.11 }))
                            .shadow(false),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_ai_suggestion(fill_prompt.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(Space::CONTROL)
                            .child(
                                div()
                                    .text_size(scaled_px(12.5))
                                    .line_height(scaled_px(18.))
                                    .truncate()
                                    .child(text),
                            )
                            .child(
                                div()
                                    .caption()
                                    .text_color(cx.theme().primary.opacity(0.85))
                                    .child("↗"),
                            ),
                    ),
            );
        }

        let sweep_subtitle = if self.ai_assistant.probing {
            self.text(
                "正在识别本机已登录的 AI Agent 与 MCP 环境…",
                "Detecting signed-in local AI Agents & MCP runtime…",
            )
        } else {
            self.text(
                "@ 引用已导入媒体 · / 快捷指令 · Shift+Enter 换行 · 输出永不覆盖原文件",
                "@ mention files · / commands · Shift+Enter newline · originals preserved",
            )
        };
        let subtitle_phase = if self.ai_assistant.probing {
            elapsed_secs / 1.8
        } else {
            elapsed_secs / 4.2
        };

        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(22.))
            .pt(px(36.))
            .pb(px(16.))
            .px(px(8.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(46.))
                            .rounded(px(13.))
                            .bg(cx.theme().primary.opacity(if dark { 0.16 } else { 0.10 }))
                            .border_1()
                            .border_color(cx.theme().primary.opacity(0.32))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui_button::ai_mcp().size(px(22.)).text_color(accent)),
                    )
                    .child(
                        div()
                            .text_size(scaled_px(21.))
                            .line_height(scaled_px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(self.text(
                                "说出你想如何处理媒体",
                                "Tell FFCraft AI how to process your media",
                            )),
                    )
                    .child(
                        div()
                            .text_size(scaled_px(12.5))
                            .line_height(scaled_px(18.))
                            .child(crate::ai_effects::masked_sweep_text(
                                sweep_subtitle,
                                subtitle_phase,
                                muted,
                                cx.theme().primary,
                                dark,
                                reduce_motion,
                                self.ai_assistant.probing,
                            )),
                    ),
            )
            .child(chips_grid)
            .into_any_element()
    }

    #[inline(never)]
    fn ai_user_message(&self, msg: &AiChatMessage, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let muted = cx.theme().muted_foreground;
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let msg_id = msg.id;
        let copied_here = self.ai_assistant.copied_msg_id == Some(msg_id);
        let bubble_bg = if dark {
            cx.theme().primary.opacity(0.22)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xe8f1ff))
        };
        let copy_text = msg.text.clone();
        let edit_text = msg.text.clone();
        let edit_attachments = msg.attachments.clone();
        let msg_grp: gpui_kit::SharedString = format!("ai-user-msg-{msg_id}").into();

        div()
            .id(("ai-msg-row", msg_id))
            .group(msg_grp.clone())
            .w_full()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.))
            .child(
                div()
                    .max_w(relative(0.76))
                    .px(px(15.))
                    .py(px(10.))
                    .rounded(px(16.))
                    .bg(bubble_bg)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(!msg.attachments.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap(px(4.)).children(
                            msg.attachments.iter().map(|p| {
                                let name = p
                                    .file_name()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_else(|| p.display().to_string());
                                div()
                                    .px(px(6.))
                                    .py(px(1.5))
                                    .rounded(px(5.))
                                    .bg(cx.theme().background.opacity(if dark {
                                        0.45
                                    } else {
                                        0.72
                                    }))
                                    .text_size(scaled_px(10.5))
                                    .text_color(accent)
                                    .child(format!("@{name}"))
                            }),
                        ))
                    })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .body_text()
                            .text_color(cx.theme().foreground)
                            .whitespace_normal()
                            .child(selectable_text(
                                ("ai-user-msg-text", msg_id),
                                msg.text.clone(),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .opacity(if copied_here { 1.0 } else { 0.0 })
                    .group_hover(msg_grp, |s| s.opacity(1.0))
                    .child(
                        ui_button::button(("ai-user-copy", msg_id))
                            .ghost()
                            .h(px(22.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .text_size(scaled_px(10.5))
                            .text_color(if copied_here {
                                cx.theme().success
                            } else {
                                muted
                            })
                            .icon(if copied_here {
                                Icon::new(IconName::Check).size(px(11.5))
                            } else {
                                ui_button::copy().size(px(11.5))
                            })
                            .label(if copied_here {
                                self.text("已复制", "Copied")
                            } else {
                                self.text("复制", "Copy")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_ai_message(msg_id, copy_text.clone(), cx);
                            })),
                    )
                    .child(
                        ui_button::button(("ai-user-edit", msg_id))
                            .ghost()
                            .h(px(22.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .text_size(scaled_px(10.5))
                            .text_color(muted)
                            .label(self.text("编辑重发", "Edit & resend"))
                            .disabled(self.ai_assistant.running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.begin_edit_ai_user_message(
                                    msg_id,
                                    edit_text.clone(),
                                    edit_attachments.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_agent_trace_panel(
        &self,
        msg_id: u64,
        trace: &AiTaskTrace,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let detail_bg = if dark {
            gpui_kit::white().opacity(0.035)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf7f8fb))
        };

        let mut detail_card = div()
            .id(("ai-trace-panel", msg_id))
            .p(px(10.))
            .rounded(px(10.))
            .bg(detail_bg)
            .border_1()
            .border_color(border.opacity(0.65))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(scaled_px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(if trace.summary.is_empty() {
                                self.text(
                                    "详细分析与执行过程",
                                    "Detailed analysis & execution trace",
                                )
                                .to_owned()
                            } else {
                                trace.summary.clone()
                            }),
                    )
                    .child(
                        ui_button::button(("ai-trace-mcp", msg_id))
                            .ghost()
                            .h(px(22.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .text_size(scaled_px(11.))
                            .text_color(accent)
                            .label(self.text("查看 MCP 日志 →", "View MCP Logs →"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_ai_mcp_logs(cx);
                            })),
                    ),
            );

        if !trace.input_files.is_empty() {
            let names: Vec<String> = trace
                .input_files
                .iter()
                .take(6)
                .map(|p| {
                    p.file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string())
                })
                .collect();
            detail_card =
                detail_card.child(div().text_size(scaled_px(11.)).text_color(muted).child(
                    selectable_text(
                        ("ai-trace-inputs", msg_id),
                        if english {
                            format!("Inputs: {}", names.join(", "))
                        } else {
                            format!("输入文件：{}", names.join("、"))
                        },
                    ),
                ));
        }

        if !trace.mcp_events.is_empty() {
            let mut ev_list = div().flex().flex_col().gap(px(4.));
            for (ev_i, ev) in trace.mcp_events.iter().enumerate() {
                let ev_key = (msg_id << 8) | (ev_i as u64);
                ev_list = ev_list.child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .bg(cx.theme().background.opacity(0.7))
                        .border_1()
                        .border_color(border.opacity(0.45))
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
                                        .gap(px(5.))
                                        .child(
                                            div()
                                                .text_size(scaled_px(10.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if ev.ok {
                                                    cx.theme().success
                                                } else {
                                                    cx.theme().danger
                                                })
                                                .child(if ev.ok { "[OK]" } else { "[ERR]" }),
                                        )
                                        .child(
                                            div()
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_size(scaled_px(11.))
                                                .text_color(accent)
                                                .child(selectable_text(
                                                    ("ai-trace-ev-tool", ev_key),
                                                    ev.tool.clone(),
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(scaled_px(10.))
                                        .text_color(muted)
                                        .child(format!("{}ms", ev.duration_ms)),
                                ),
                        )
                        .when(!ev.summary.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(scaled_px(10.5))
                                    .text_color(muted)
                                    .whitespace_normal()
                                    .child(selectable_text(
                                        ("ai-trace-ev-sum", ev_key),
                                        ev.summary.clone(),
                                    )),
                            )
                        }),
                );
            }
            detail_card = detail_card.child(ev_list);
        }

        if !trace.process_lines.is_empty() {
            detail_card = detail_card.child(
                div()
                    .id(("ai-trace-proc", msg_id))
                    .p(px(8.))
                    .rounded(px(7.))
                    .bg(cx
                        .theme()
                        .background
                        .opacity(if dark { 0.65 } else { 0.85 }))
                    .border_1()
                    .border_color(border.opacity(0.45))
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(scaled_px(11.))
                    .line_height(scaled_px(16.))
                    .text_color(muted)
                    .whitespace_normal()
                    .child(selectable_text(
                        ("ai-trace-proc-text", msg_id),
                        trace.process_lines.join("\n"),
                    )),
            );
        }

        detail_card.into_any_element()
    }

    #[inline(never)]
    fn ai_agent_message(
        &self,
        msg: &AiChatMessage,
        preceding_user_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let msg_id = msg.id;
        let copied_here = self.ai_assistant.copied_msg_id == Some(msg_id);
        let trace_expanded = self.ai_assistant.expanded_traces.contains(&msg_id);

        let mut agent_col = div()
            .id(("ai-msg-row", msg_id))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.));

        // 1. Collapsible "Detailed analysis process" header (default collapsed)
        if let Some(trace) = &msg.trace {
            let dur_text = crate::ai_history::format_duration(trace.duration_ms, english);
            let mcp_steps = trace.mcp_events.len().max(trace.mcp_tools.len());
            let headline = if english {
                if mcp_steps > 0 {
                    format!(
                        "Thought for {dur_text} · {} · {mcp_steps} MCP call(s)",
                        trace.agent_name
                    )
                } else {
                    format!("Thought for {dur_text} · {}", trace.agent_name)
                }
            } else if mcp_steps > 0 {
                format!(
                    "用时 {dur_text} · {} · {mcp_steps} 次 MCP 调用",
                    trace.agent_name
                )
            } else {
                format!("用时 {dur_text} · {}", trace.agent_name)
            };
            let msg_key = msg_id.to_string();
            let trace_chev = motion::value_asymmetric(
                ("ai-trace-chev", msg_key.clone()),
                trace_expanded,
                motion::EXPAND,
                motion::COLLAPSE,
                window,
                cx,
            );
            let chevron_rad = if cx.reduce_motion() {
                if trace_expanded {
                    0.0_f32
                } else {
                    -std::f32::consts::FRAC_PI_2
                }
            } else {
                -std::f32::consts::FRAC_PI_2 * (1.0 - trace_chev)
            };

            let mut trace_block = div().flex().flex_col().gap(px(6.)).child(
                div().flex().items_center().child(
                    ui_button::button(("ai-trace-toggle", msg_id))
                        .ghost()
                        .h(px(24.))
                        .px(px(6.))
                        .rounded(px(6.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_ai_trace(msg_id, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(scaled_px(12.))
                                .line_height(scaled_px(16.))
                                .text_color(if !msg.ok {
                                    cx.theme().danger.opacity(0.9)
                                } else {
                                    muted
                                })
                                .child(headline)
                                .child(
                                    Icon::new(IconName::ChevronDown)
                                        .size(px(12.))
                                        .rotate(gpui_kit::radians(chevron_rad)),
                                ),
                        ),
                ),
            );
            if let Some((prog, alpha, measure)) =
                motion::collapse_progress(("ai-trace-body", msg_key), trace_expanded, window, cx)
            {
                trace_block = trace_block.child(motion::wrap_collapse(
                    trace_expanded,
                    prog,
                    alpha,
                    &measure,
                    px(6.),
                    self.ai_agent_trace_panel(msg_id, trace, cx),
                ));
            }
            agent_col = agent_col.child(trace_block);
        }

        // 2. Clean prose reply directly on canvas
        let active_sid = self.ai_assistant.store.active_session_id;
        let tv_state = {
            let mut map = self.ai_assistant.markdown_views.borrow_mut();
            if let Some((cached_raw, existing)) = map.get_mut(&(active_sid, msg_id)) {
                if cached_raw != &msg.text {
                    *cached_raw = msg.text.clone();
                    existing.update(cx, |s, cx| s.set_text(&msg.text, cx));
                }
                existing.clone()
            } else {
                let raw = msg.text.clone();
                let created = cx.new(|cx| {
                    gpui_kit::component::text::TextViewState::markdown(&raw, cx).selectable(false)
                });
                map.insert((active_sid, msg_id), (raw, created.clone()));
                created
            }
        };
        agent_col = agent_col.child(
            div()
                .w_full()
                .min_w_0()
                .when(!msg.ok, |el| {
                    el.p(px(12.))
                        .rounded(px(10.))
                        .bg(cx.theme().danger.opacity(if dark { 0.12 } else { 0.06 }))
                        .border_1()
                        .border_color(cx.theme().danger.opacity(0.35))
                })
                .body_text()
                .text_color(cx.theme().foreground)
                // Keep `selectable(false)` inside `Dialog` (`deferred` draw): `gpui-base` 0.7.1's
                // root `TextSelectionLayer` `finish_frame` sweeps deferred participants and triggers
                // a `clear_with` -> `cx.notify()` infinite redraw loop; each message provides a
                // dedicated one-click Copy action right below.
                .child(gpui_kit::component::text::TextView::new(&tv_state).selectable(false)),
        );

        // 3. Clickable output file pills
        if let Some(trace) = &msg.trace
            && !trace.output_files.is_empty()
        {
            let mut pills = div().flex().flex_wrap().items_center().gap(px(6.));
            for (out_idx, out_path) in trace.output_files.iter().enumerate() {
                let out_name = out_path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| out_path.display().to_string());
                let out_size = trace
                    .output_file_sizes
                    .get(out_idx)
                    .copied()
                    .filter(|&b| b > 0)
                    .map(file_size)
                    .unwrap_or_default();
                let reveal_target = out_path.clone();
                let import_target = out_path.clone();
                pills = pills.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pl(px(9.))
                        .pr(px(5.))
                        .py(px(4.))
                        .rounded(px(8.))
                        .bg(cx.theme().primary.opacity(if dark { 0.12 } else { 0.07 }))
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.28))
                        .child(
                            Icon::new(IconName::FileText)
                                .size(px(13.))
                                .flex_none()
                                .text_color(accent),
                        )
                        .child(
                            div()
                                .caption()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(accent)
                                .max_w(px(220.))
                                .truncate()
                                .child(out_name),
                        )
                        .when(!out_size.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(scaled_px(10.5))
                                    .text_color(muted)
                                    .child(out_size),
                            )
                        })
                        .child(
                            ui_button::button(("ai-out-reveal", (msg_id << 8) | out_idx as u64))
                                .ghost()
                                .h(px(22.))
                                .px(px(6.))
                                .rounded(px(5.))
                                .text_size(scaled_px(10.5))
                                .text_color(muted)
                                .icon(IconName::FolderOpen)
                                .label(self.text("定位", "Locate"))
                                .on_click(move |_, _, cx| {
                                    cx.reveal_path(&reveal_target);
                                }),
                        )
                        .child(
                            ui_button::button(("ai-out-import", (msg_id << 8) | out_idx as u64))
                                .ghost()
                                .h(px(22.))
                                .px(px(6.))
                                .rounded(px(5.))
                                .text_size(scaled_px(10.5))
                                .text_color(accent)
                                .label(self.text("工作区打开", "Open"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.import_ai_output_to_workspace(
                                        import_target.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
            }
            agent_col = agent_col.child(pills);
        }

        // 4. Subtle message action bar
        let copy_text = msg.text.clone();
        let has_trace = msg.trace.as_ref().is_some_and(AiTaskTrace::has_details);
        let mut actions_row = div().flex().items_center().gap(px(2.)).child(
            ui_button::button(("ai-msg-copy", msg_id))
                .ghost()
                .h(px(24.))
                .px(px(7.))
                .rounded(px(6.))
                .text_size(scaled_px(11.))
                .text_color(if copied_here {
                    cx.theme().success
                } else {
                    muted
                })
                .icon(if copied_here {
                    Icon::new(IconName::Check).size(px(12.))
                } else {
                    ui_button::copy().size(px(12.))
                })
                .label(if copied_here {
                    self.text("已复制", "Copied")
                } else {
                    self.text("复制", "Copy")
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_ai_message(msg_id, copy_text.clone(), cx);
                })),
        );
        if let Some(retry_prompt) = preceding_user_prompt {
            actions_row = actions_row.child(
                ui_button::button(("ai-msg-retry", msg_id))
                    .ghost()
                    .h(px(24.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .text_size(scaled_px(11.))
                    .text_color(muted)
                    .label(self.text("重新生成", "Retry"))
                    .disabled(self.ai_assistant.running)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.retry_ai_prompt(retry_prompt.clone(), window, cx);
                    })),
            );
        }
        if has_trace {
            actions_row = actions_row.child(
                ui_button::button(("ai-msg-trace-btn", msg_id))
                    .ghost()
                    .h(px(24.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .text_size(scaled_px(11.))
                    .text_color(muted)
                    .label(if trace_expanded {
                        self.text("收起过程", "Hide trace")
                    } else {
                        self.text("分析过程", "Trace")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_ai_trace(msg_id, cx);
                    })),
            );
        }
        let synced_here = self.ai_assistant.synced_msg_id == Some(msg_id);
        if let Some(recommended) = crate::ai_history::extract_recommended_settings(
            &msg.text,
            msg.trace.as_ref(),
            self.mode,
            self.current(),
        ) {
            let tip_tags = recommended.summary_tags.join(" · ");
            let tip = if self.english {
                format!("Fill recommended parameters into Inspector without running: {tip_tags}")
            } else {
                format!("仅将推荐参数填入右侧参数检验器供微调：{tip_tags}")
            };
            actions_row = actions_row.child(
                ui_button::button(("ai-msg-sync-params", msg_id))
                    .ghost()
                    .h(px(24.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .text_size(scaled_px(11.))
                    .text_color(if synced_here {
                        cx.theme().success
                    } else {
                        accent
                    })
                    .tooltip(tip)
                    .label(if synced_here {
                        self.text("已填入检验器", "Synced")
                    } else {
                        self.text("填入检验器微调", "Sync to Inspector")
                    })
                    .disabled(self.busy())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.sync_ai_recommended_settings(msg_id, recommended.clone(), window, cx);
                    })),
            );
        } else if synced_here {
            actions_row = actions_row.child(
                ui_button::button(("ai-msg-sync-done", msg_id))
                    .ghost()
                    .h(px(24.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .text_size(scaled_px(11.))
                    .text_color(cx.theme().success)
                    .icon(Icon::new(IconName::Check).size(px(12.)))
                    .label(self.text("已填入检验器", "Synced")),
            );
        }

        agent_col.child(actions_row).into_any_element()
    }

    #[inline(never)]
    fn ai_live_running_card(
        &self,
        elapsed_secs: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let reduce_motion = cx.reduce_motion();

        let live_snapshot: Vec<String> = self
            .ai_assistant
            .live_lines
            .lock()
            .map(|lines| lines.iter().rev().take(28).rev().cloned().collect())
            .unwrap_or_default();
        let active_name = self.ai_assistant.selected_agent.name(english);
        let live_ms = self
            .ai_assistant
            .run_started_at
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let live_dur = crate::ai_history::format_duration(live_ms, english);
        let thinking_headline = if english {
            format!("{active_name} is analyzing · {live_dur}")
        } else {
            format!("{active_name} 正在分析与处理 · {live_dur}")
        };
        let sweep_phase = elapsed_secs / 1.75;
        let live_expanded = self.ai_assistant.live_trace_expanded;
        let live_chev = motion::value_asymmetric(
            "ai-live-trace-chev",
            live_expanded,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let chevron_rad = if reduce_motion {
            if live_expanded {
                0.0_f32
            } else {
                -std::f32::consts::FRAC_PI_2
            }
        } else {
            -std::f32::consts::FRAC_PI_2 * (1.0 - live_chev)
        };
        let card_enter = if reduce_motion {
            1.0
        } else {
            motion::ease_enter((live_ms as f32 / 180.0).clamp(0.0, 1.0))
        };

        div()
            .relative()
            .top(if reduce_motion {
                px(0.)
            } else {
                px(6.0 * (1.0 - card_enter))
            })
            .opacity(0.35 + 0.65 * card_enter)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().items_center().gap(px(8.)).child(
                    ui_button::button("ai-live-trace-toggle")
                        .ghost()
                        .h(px(28.))
                        .px(px(6.))
                        .rounded(px(7.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_ai_live_trace(cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(broken_ring(
                                    self.run_turns(cx),
                                    self.run_breath(cx),
                                    cx.theme().primary,
                                ))
                                .child(
                                    div()
                                        .text_size(scaled_px(12.5))
                                        .line_height(scaled_px(17.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(crate::ai_effects::masked_sweep_text(
                                            thinking_headline,
                                            sweep_phase,
                                            muted,
                                            cx.theme().primary,
                                            dark,
                                            reduce_motion,
                                            true,
                                        )),
                                )
                                .child(div().text_size(scaled_px(11.)).text_color(muted).child(
                                    if live_expanded {
                                        self.text("收起过程", "Hide")
                                    } else {
                                        self.text("展开过程", "Details")
                                    },
                                ))
                                .child(
                                    Icon::new(IconName::ChevronDown)
                                        .size(px(12.))
                                        .text_color(muted)
                                        .rotate(gpui_kit::radians(chevron_rad)),
                                ),
                        ),
                ),
            )
            .children(
                motion::collapse_progress("ai-live-trace-collapse", live_expanded, window, cx).map(
                    |(prog, alpha, measure)| {
                        let live_text = if live_snapshot.is_empty() {
                            self.text("正在等待输出…", "Waiting for output…").to_owned()
                        } else {
                            live_snapshot.join("\n")
                        };
                        motion::wrap_collapse(
                            live_expanded,
                            prog,
                            alpha,
                            &measure,
                            px(8.),
                            div()
                                .id("ai-live-trace-box")
                                .p(px(10.))
                                .rounded(px(9.))
                                .bg(cx.theme().muted.opacity(if dark { 0.35 } else { 0.45 }))
                                .border_1()
                                .border_color(border.opacity(0.6))
                                .max_h(px(200.))
                                .overflow_y_scroll()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(scaled_px(11.))
                                .line_height(scaled_px(16.))
                                .text_color(muted)
                                .whitespace_normal()
                                .child(live_text),
                        )
                    },
                ),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_picker_popover(
        &self,
        composer_bounds: &Measured,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let running = self.ai_assistant.running;
        let picker_visible =
            self.ai_assistant.picker_open && !self.ai_assistant.picker_items.is_empty() && !running;
        let picker_reveal = motion::value_asymmetric(
            "ai-picker-reveal",
            picker_visible,
            Duration::from_millis(140),
            Duration::from_millis(90),
            window,
            cx,
        );
        if !picker_visible && picker_reveal <= 0.005 {
            return None;
        }
        let items = if picker_visible {
            &self.ai_assistant.picker_items
        } else {
            &self.ai_assistant.picker_exit_items
        };
        if items.is_empty() {
            return None;
        }
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let c_rect = composer_bounds.get();
        let picker_w = (c_rect.size.width - px(20.)).max(px(320.));
        let origin = point(c_rect.left() + px(10.), c_rect.top() + px(4.));
        let picker_scroll = scroll_handle("ai-path-picker-scroll", window, cx);
        let count = items.len();
        let cursor = self.ai_assistant.picker_cursor.min(count - 1);
        if self.ai_assistant.picker_scroll_pending.replace(false) {
            picker_scroll.scroll_to_item(cursor);
        }
        let active_bg = cx.theme().primary.opacity(if dark { 0.17 } else { 0.08 });
        let hover_bg = if dark {
            gpui_kit::white().opacity(0.05)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.045)
        };
        let commands_only = items.iter().all(|item| item.is_command);
        let row_h = 30.;
        let list_h = (count.min(8) as f32) * row_h + 8.;
        let mut list = div()
            .id("ai-path-picker-list")
            .track_scroll(&picker_scroll)
            .h(px(list_h))
            .overflow_y_scroll()
            .p(px(4.))
            .flex()
            .flex_col();
        for (idx, item) in items.iter().enumerate() {
            let active = idx == cursor;
            let icon = if item.is_command {
                None
            } else if item.is_dir {
                Some(IconName::Folder)
            } else {
                Some(IconName::File)
            };
            let label = div()
                .text_size(scaled_px(12.5))
                .line_height(scaled_px(16.))
                .text_color(if active {
                    accent
                } else {
                    cx.theme().foreground
                })
                .when(active, |el| el.font_weight(FontWeight::MEDIUM))
                .truncate()
                .when(item.is_command, |el| {
                    el.font_family(cx.theme().mono_font_family.clone())
                })
                .map(|el| {
                    if commands_only {
                        el.w(px(112.)).flex_none()
                    } else {
                        el.flex_shrink_0().max_w(relative(0.62))
                    }
                })
                .child(item.label.clone());
            list = list.child(
                div()
                    .id(("ai-picker-opt", idx))
                    .flex_none()
                    .h(px(row_h))
                    .w_full()
                    .px(px(8.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .when(active, |el| el.bg(active_bg))
                    .when(!active, |el| el.hover(move |s| s.bg(hover_bg)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.accept_ai_path_suggestion(idx, window, cx);
                    }))
                    .when_some(icon, |el, icon| {
                        el.child(
                            Icon::new(icon)
                                .size(px(13.))
                                .flex_none()
                                .text_color(if active { accent } else { muted.opacity(0.85) }),
                        )
                    })
                    .child(label)
                    .when(!item.detail.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(scaled_px(11.5))
                                .line_height(scaled_px(15.))
                                .text_color(muted.opacity(if active { 1.0 } else { 0.82 }))
                                .truncate()
                                .child(item.detail.clone()),
                        )
                    }),
            );
        }
        let picker_card = div()
            .id("ai-path-picker-menu")
            .when(picker_visible, |el| el.occlude())
            .relative()
            .top(if cx.reduce_motion() {
                px(0.)
            } else {
                px(6. * (1. - picker_reveal))
            })
            .opacity(picker_reveal)
            .w(picker_w)
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(Surface::Sheet.background(cx))
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down_out(cx.listener(|this, ev: &gpui_kit::MouseDownEvent, _, cx| {
                if ev.button == MouseButton::Left && this.ai_assistant.picker_open {
                    this.close_ai_path_picker(cx);
                }
            }))
            .child(list)
            .when(count > 8, |el| el.vertical_scrollbar(&picker_scroll));
        let pos =
            gpui_kit::base::Positioner::corner(gpui_kit::Anchor::BottomLeft, origin).margin(px(6.));
        Some(
            gpui_kit::deferred(if picker_visible { pos.occlude() } else { pos }.child(picker_card))
                .with_priority(22)
                .into_any_element(),
        )
    }

    #[inline(never)]
    fn ai_composer_card(
        &self,
        composer_bounds: &Measured,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let english = self.english;
        let running = self.ai_assistant.running;
        let reduce_motion = cx.reduce_motion();
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };

        let mode_rows: Vec<&Row> = self.rows.iter().filter(|r| r.mode == self.mode).collect();
        let included_rows: Vec<&Row> = mode_rows.iter().copied().filter(|r| r.included).collect();
        let context_files_text = if !included_rows.is_empty() {
            let first = included_rows[0]
                .input
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file");
            if included_rows.len() == 1 {
                first.to_owned()
            } else if english {
                format!(
                    "{} files · {first} +{}",
                    included_rows.len(),
                    included_rows.len() - 1
                )
            } else {
                format!("{} 个文件 · {first} 等", included_rows.len())
            }
        } else if !mode_rows.is_empty() {
            if english {
                format!("{} queued", mode_rows.len())
            } else {
                format!("队列中 {} 个文件", mode_rows.len())
            }
        } else {
            self.text("拖入文件或 @ 引用", "Drop files or @ mention")
                .to_owned()
        };

        let prompt_focused = !running
            && self
                .ai_assistant
                .prompt_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        let target_energy = if running {
            1.0
        } else if prompt_focused {
            0.68
        } else {
            0.30
        };
        let energy = motion::value(
            "ai-composer-shimmer-energy",
            target_energy,
            Duration::from_millis(260),
            window,
            cx,
        );
        // Incremental phase integration eliminates focus/blur jumps and reverse-spin.
        let now = cx.background_executor().now();
        let dt = self
            .ai_assistant
            .shimmer_last_tick
            .replace(Some(now))
            .map_or(0.0, |prev| {
                now.saturating_duration_since(prev)
                    .as_secs_f32()
                    .clamp(0.0, 0.05)
            });
        let shimmer_speed = 0.17 + 0.34 * energy;
        let shimmer_phase = if reduce_motion {
            0.08
        } else {
            let next = (self.ai_assistant.shimmer_phase.get() + dt * shimmer_speed).rem_euclid(1.0);
            self.ai_assistant.shimmer_phase.set(next);
            next
        };

        let composer_surface = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2430))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };

        let weak_for_paste = cx.weak_entity();
        let prompt_editor = Textarea::new(&self.ai_assistant.prompt_input)
            .accessibility_id("trial.ai-prompt")
            .aria_label(self.text("输入自然语言媒体处理需求", "Enter media processing request"))
            .appearance(false)
            .bordered(false)
            .disabled(running)
            .text_size(scaled_px(13.))
            .line_height(scaled_px(19.))
            .w_full()
            .min_w_0()
            .on_paste(move |clipboard, _window, cx| {
                weak_for_paste
                    .update(cx, |this, cx| this.handle_ai_composer_paste(clipboard, cx))
                    .unwrap_or(false)
            });

        let editing_banner = self.ai_assistant.editing_user_msg_id.map(|_| {
            div()
                .w_full()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(7.))
                .bg(cx.theme().primary.opacity(if dark { 0.14 } else { 0.08 }))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(scaled_px(11.))
                        .text_color(accent)
                        .child(self.text(
                            "正在编辑历史消息并重发（将替换该轮及后续回复）",
                            "Editing previous message to resend (replaces turn & replies)",
                        )),
                )
                .child(
                    ui_button::button("ai-cancel-edit-msg")
                        .ghost()
                        .h(px(20.))
                        .px(px(6.))
                        .rounded(px(5.))
                        .text_size(scaled_px(10.5))
                        .text_color(muted)
                        .label(self.text("取消", "Cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_edit_ai_user_message(cx);
                        })),
                )
        });

        let has_attachments = !self.ai_assistant.attached_files.is_empty();
        let attached_strip =
            motion::collapse_progress("ai-attached-strip-collapse", has_attachments, window, cx)
                .and_then(|(prog, alpha, measure)| {
                    let files = if has_attachments {
                        &self.ai_assistant.attached_files
                    } else {
                        &self.ai_assistant.attached_exit_snapshot
                    };
                    if files.is_empty() {
                        return None;
                    }
                    let mut row = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(5.))
                        .pb(px(4.));
                    for (idx, path) in files.iter().enumerate() {
                        let name = path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        let remove_path = path.clone();
                        row = row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .pl(px(8.))
                                .pr(px(4.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(cx.theme().primary.opacity(if dark { 0.16 } else { 0.09 }))
                                .border_1()
                                .border_color(cx.theme().primary.opacity(0.32))
                                .child(
                                    Icon::new(IconName::FolderOpen)
                                        .size(px(11.5))
                                        .flex_none()
                                        .text_color(accent),
                                )
                                .child(
                                    div()
                                        .text_size(scaled_px(11.))
                                        .line_height(scaled_px(15.))
                                        .max_w(px(180.))
                                        .truncate()
                                        .text_color(cx.theme().foreground)
                                        .child(name),
                                )
                                .child(
                                    ui_button::button(("ai-attached-rm", idx))
                                        .ghost()
                                        .size(px(16.))
                                        .rounded_full()
                                        .icon(IconName::Close)
                                        .disabled(running || !has_attachments)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_ai_attached_file(&remove_path, cx);
                                        })),
                                ),
                        );
                    }
                    Some(motion::wrap_collapse(
                        has_attachments,
                        prog,
                        alpha,
                        &measure,
                        px(6.),
                        row,
                    ))
                });

        let agent_dropdown = self.ai_agent_dropdown(window, cx);
        div()
            .relative()
            .w_full()
            .max_w(px(780.))
            .mx_auto()
            .p(px(10.))
            .child(measure(composer_bounds))
            .child(crate::ai_effects::wavy_shimmer_border_canvas(
                crate::ai_effects::WavyShimmerStyle {
                    phase: shimmer_phase,
                    energy,
                    radius: f32::from(px(14.)),
                    pad: f32::from(px(10.)),
                    dark,
                    reduce_motion,
                    border,
                },
            ))
            .child(
                div()
                    .relative()
                    .w_full()
                    .rounded(px(14.))
                    .bg(composer_surface)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(14.))
                    .pt(px(11.))
                    .pb(px(9.))
                    .children(editing_banner)
                    .children(attached_strip)
                    .child(div().w_full().min_w_0().min_h(px(28.)).child(prompt_editor))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(Space::CONTROL)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .min_w_0()
                                    .child(
                                        ui_button::button("ai-attach-file-btn")
                                            .ghost()
                                            .size(px(24.))
                                            .px(px(0.))
                                            .rounded(px(6.))
                                            .icon(ui_button::plus().size(px(13.5)))
                                            .text_color(muted)
                                            .tooltip(self.text("添加附件文件", "Attach files"))
                                            .disabled(running)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.pick_ai_attach_files(window, cx);
                                            })),
                                    )
                                    .child(self.ai_trigger_button(
                                        "ai-insert-at-trigger",
                                        '@',
                                        self.text("引用文件", "Mention files"),
                                        running,
                                        cx,
                                    ))
                                    .child(self.ai_trigger_button(
                                        "ai-insert-slash-trigger",
                                        '/',
                                        self.text("快捷指令", "Commands"),
                                        running,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(1.))
                                            .h(px(12.))
                                            .mx(px(5.))
                                            .bg(border),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(scaled_px(11.5))
                                            .line_height(scaled_px(15.))
                                            .truncate()
                                            .text_color(muted.opacity(0.9))
                                            .child(context_files_text),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .flex_shrink_0()
                                    .child(agent_dropdown)
                                    .child(if running {
                                        action("ai-stop-btn", Treatment::SoftDanger, cx)
                                            .h(px(28.))
                                            .px(px(11.))
                                            .rounded(px(8.))
                                            .icon(IconName::Close)
                                            .label(self.text("停止", "Stop"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_ai_task(cx);
                                            }))
                                    } else {
                                        action("ai-send-btn", Treatment::Primary, cx)
                                            .accessibility_id("trial.ai-send")
                                            .h(px(28.))
                                            .px(px(12.))
                                            .rounded(px(8.))
                                            .icon(ui_button::ai_mcp())
                                            .label(self.text("执行", "Run"))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.submit_ai_prompt(window, cx);
                                            }))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn ai_center_header(
        &self,
        active_session_id: u64,
        active_title: String,
        sidebar_state: (bool, f32),
        inspector_state: (bool, f32),
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (show_sidebar, sidebar_t) = sidebar_state;
        let (show_inspector, inspector_t) = inspector_state;
        let dark = cx.theme().mode.is_dark();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let mcp_badge_count = self.mcp_events.len();
        let left_btn_t = (1.0 - sidebar_t).clamp(0.0, 1.0);
        let right_btn_t = (1.0 - inspector_t).clamp(0.0, 1.0);

        div()
            .flex_none()
            .h(px(46.))
            .px(px(14.))
            .border_b_1()
            .border_color(border.opacity(0.65))
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::CONTROL)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .when(!show_sidebar || left_btn_t > 0.005, |row| {
                        let btns = div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .flex_none()
                            .child(
                                ui_button::button("ai-sidebar-expand")
                                    .ghost()
                                    .size(px(28.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(ui_button::sidebar().size(px(15.)))
                                    .text_color(muted)
                                    .tooltip(self.text("展开历史对话栏", "Show conversations"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.ai_assistant.sidebar_open = true;
                                        if window.viewport_size().width < px(1020.) {
                                            this.ai_assistant.inspector_open = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui_button::button("ai-header-new-session")
                                    .ghost()
                                    .size(px(28.))
                                    .px(px(0.))
                                    .rounded(px(6.))
                                    .icon(ui_button::plus().size(px(14.)))
                                    .text_color(muted)
                                    .tooltip(self.text("新对话", "New chat"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.new_ai_session(window, cx);
                                    })),
                            );
                        if !show_sidebar && left_btn_t >= 0.995 {
                            row.child(btns)
                        } else {
                            row.child(
                                div()
                                    .w(px(60. * left_btn_t))
                                    .mr(px(-6. * (1.0 - left_btn_t)))
                                    .flex_none()
                                    .overflow_hidden()
                                    .opacity(left_btn_t)
                                    .child(btns),
                            )
                        }
                    })
                    .child(
                        div()
                            .id("workspace-sheet-title")
                            .role(Role::Heading)
                            .text_size(scaled_px(13.5))
                            .line_height(scaled_px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.begin_rename_ai_session(active_session_id, window, cx);
                            }))
                            .child(active_title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        ui_button::compact_action("ai-open-external-mcp", Treatment::Secondary, cx)
                            .h(px(28.))
                            .px(px(9.))
                            .rounded(px(7.))
                            .caption()
                            .label(self.text("外部 MCP", "External MCP"))
                            .tooltip(self.text(
                                "查看实时 MCP 会话或配置外部 AI 客户端",
                                "View live MCP sessions or configure external AI clients",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ai_assistant.agent_menu_open = false;
                                this.close_ai_path_picker(cx);
                                this.refresh_mcp_overview(cx);
                                this.refresh_mcp_events_async(cx);
                                this.show_mcp_sheet(window, cx);
                            })),
                    )
                    .when(!show_inspector || right_btn_t > 0.005, |row| {
                        let btns = div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .flex_none()
                            .child(
                                ui_button::compact_action(
                                    "ai-inspector-toggle",
                                    Treatment::Secondary,
                                    cx,
                                )
                                .h(px(28.))
                                .px(px(9.))
                                .rounded(px(7.))
                                .caption()
                                .tooltip(self.text(
                                    "展开右侧摘要与 MCP 日志面板",
                                    "Show right Summary & MCP Logs panel",
                                ))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if window.viewport_size().width < px(1020.)
                                        && !this.ai_assistant.inspector_open
                                    {
                                        this.ai_assistant.sidebar_open = false;
                                    }
                                    this.toggle_ai_inspector(cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .child(self.text("摘要 / MCP", "Summary / MCP"))
                                        .when(mcp_badge_count > 0, |el| {
                                            el.child(
                                                div()
                                                    .px(px(4.5))
                                                    .py(px(0.5))
                                                    .rounded_full()
                                                    .bg(cx.theme().primary.opacity(if dark {
                                                        0.24
                                                    } else {
                                                        0.14
                                                    }))
                                                    .text_size(scaled_px(9.5))
                                                    .text_color(accent)
                                                    .child(mcp_badge_count.to_string()),
                                            )
                                        }),
                                ),
                            )
                            .child(
                                ui_button::button("workspace-sheet-close")
                                    .accessibility_id("trial.sheet.close")
                                    .ghost()
                                    .size(px(28.))
                                    .px(px(0.))
                                    .rounded(px(7.))
                                    .icon(IconName::Close)
                                    .accessibility_label(self.text("关闭", "Close"))
                                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_sheet(cx))),
                            );
                        if !show_inspector && right_btn_t >= 0.995 {
                            row.child(btns)
                        } else {
                            row.child(
                                div()
                                    .opacity(right_btn_t)
                                    .overflow_hidden()
                                    .max_w(px(164. * right_btn_t))
                                    .mr(px(-6. * (1.0 - right_btn_t)))
                                    .child(btns),
                            )
                        }
                    }),
            )
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn ai_assistant_content(
        &self,
        elapsed_secs: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let dark = cx.theme().mode.is_dark();
        let muted = cx.theme().muted_foreground;
        let main_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x191d26))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };

        let active_session = self.ai_assistant.store.active_session();
        let active_session_id = active_session.id;
        let active_title = active_session.display_title(self.english);
        let running_in_active = self.ai_assistant.running
            && self.ai_assistant.active_run_session_id == Some(active_session_id);

        let chat_scroll = scroll_handle("ai-assistant-chat-scroll", window, cx);
        if self
            .ai_assistant
            .chat_scroll_to_bottom_pending
            .replace(false)
        {
            chat_scroll.scroll_to_bottom();
        }

        let mut chat_body = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .w_full()
            .max_w(px(760.))
            .mx_auto()
            .py(px(20.))
            .min_w_0();

        if active_session.messages.is_empty() && !running_in_active {
            chat_body = chat_body.child(self.ai_empty_state(elapsed_secs, cx));
        } else {
            let messages = &active_session.messages;
            for (msg_idx, msg) in messages.iter().enumerate() {
                match msg.role {
                    AiChatRole::User => {
                        chat_body = chat_body.child(self.ai_user_message(msg, cx));
                    }
                    AiChatRole::System => {
                        chat_body = chat_body.child(
                            div().w_full().flex().justify_center().child(
                                div()
                                    .px(px(10.))
                                    .py(px(3.))
                                    .rounded_full()
                                    .bg(cx.theme().muted.opacity(0.45))
                                    .text_size(scaled_px(11.))
                                    .text_color(muted)
                                    .child(selectable_text(
                                        ("ai-sys-msg-text", msg.id),
                                        msg.text.clone(),
                                    )),
                            ),
                        );
                    }
                    AiChatRole::Agent => {
                        let prev_prompt = messages[..msg_idx]
                            .iter()
                            .rev()
                            .find(|m| m.role == AiChatRole::User)
                            .map(|m| m.text.clone());
                        chat_body =
                            chat_body.child(self.ai_agent_message(msg, prev_prompt, window, cx));
                    }
                }
            }
        }

        if running_in_active {
            chat_body = chat_body.child(self.ai_live_running_card(elapsed_secs, window, cx));
        }

        let sess_t = if cx.reduce_motion() {
            1.0
        } else {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(self.ai_assistant.session_switched_at)
                .as_secs_f32();
            let t = motion::ease_enter(elapsed / 0.16);
            if t < 1.0 {
                window.request_animation_frame();
            }
            t
        };
        let chat_body = chat_body
            .relative()
            .top(if cx.reduce_motion() {
                px(0.)
            } else {
                px(4.0 * (1.0 - sess_t))
            })
            .opacity(0.35 + 0.65 * sess_t);

        let composer_bounds_state =
            window.use_keyed_state("ai-composer-box-bounds", cx, |_, _| Measured::default());
        let composer_bounds = composer_bounds_state.read(cx).clone();
        let composer_card = self.ai_composer_card(&composer_bounds, window, cx);
        let picker_popover = self.ai_picker_popover(&composer_bounds, window, cx);

        let viewport_w = window.viewport_size().width;
        let show_inspector = self.ai_assistant.inspector_open;
        let show_sidebar =
            self.ai_assistant.sidebar_open && !(viewport_w < px(1020.) && show_inspector);
        let sidebar_t = motion::value_asymmetric(
            "ai-left-sidebar-open",
            show_sidebar,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let inspector_t = motion::value_asymmetric(
            "ai-right-inspector-open",
            show_inspector,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let center_header = self.ai_center_header(
            active_session_id,
            active_title,
            (show_sidebar, sidebar_t),
            (show_inspector, inspector_t),
            cx,
        );

        let border = cx.theme().border;
        let sidebar_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x14171f))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf6f7fa))
        };
        let panel_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x151921))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xfafbfd))
        };
        let sidebar_w = 236. * sidebar_t;
        let inspector_w = 276. * inspector_t;
        let center_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .when(sidebar_w < 14., |el| {
                el.rounded_tl(px(13.)).rounded_bl(px(13.))
            })
            .when(inspector_w < 14., |el| {
                el.rounded_tr(px(13.)).rounded_br(px(13.))
            })
            .bg(main_bg)
            .flex()
            .flex_col()
            .child(center_header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("ai-assistant-chat-body")
                            .track_scroll(&chat_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .px(px(20.))
                            .child(chat_body),
                    )
                    .child(scroll_edges(chat_scroll.clone(), main_bg))
                    .vertical_scrollbar(&chat_scroll),
            )
            .child(div().flex_none().w_full().px(px(16.)).child(composer_card));

        let mut root = div()
            .relative()
            .size_full()
            .min_h_0()
            .rounded(px(13.))
            .bg(main_bg)
            .flex()
            .overflow_hidden();
        if show_sidebar && sidebar_t >= 0.998 {
            root = root.child(self.ai_sidebar_pane(false, window, cx));
        } else if show_sidebar || sidebar_t > 0.003 {
            let reduce = cx.reduce_motion();
            let pane = self.ai_sidebar_pane(true, window, cx);
            root = root.child(
                div()
                    .w(px(sidebar_w))
                    .flex_none()
                    .h_full()
                    .min_h_0()
                    .rounded_tl(px(13.))
                    .rounded_bl(px(13.))
                    .bg(sidebar_bg)
                    .when(sidebar_w >= 2.0, |el| {
                        el.border_r_1().border_color(border.opacity(0.75))
                    })
                    .overflow_hidden()
                    .opacity(if reduce {
                        sidebar_t
                    } else {
                        (sidebar_t * 1.15).clamp(0.0, 1.0)
                    })
                    .child(
                        div()
                            .relative()
                            .left(if reduce {
                                px(0.)
                            } else {
                                px(-24. * (1.0 - sidebar_t))
                            })
                            .w(px(236.))
                            .h_full()
                            .child(pane),
                    ),
            );
        }
        root = root.child(center_pane);
        if show_inspector && inspector_t >= 0.998 {
            root = root.child(self.ai_inspector_pane(false, window, cx));
        } else if show_inspector || inspector_t > 0.003 {
            let reduce = cx.reduce_motion();
            let pane = self.ai_inspector_pane(true, window, cx);
            root = root.child(
                div()
                    .w(px(inspector_w))
                    .flex_none()
                    .h_full()
                    .min_h_0()
                    .rounded_tr(px(13.))
                    .rounded_br(px(13.))
                    .bg(panel_bg)
                    .when(inspector_w >= 2.0, |el| {
                        el.border_l_1().border_color(border.opacity(0.75))
                    })
                    .overflow_hidden()
                    .opacity(if reduce {
                        inspector_t
                    } else {
                        (inspector_t * 1.15).clamp(0.0, 1.0)
                    })
                    .child(
                        div()
                            .relative()
                            .left(if reduce {
                                px(0.)
                            } else {
                                px(24. * (1.0 - inspector_t))
                            })
                            .w(px(276.))
                            .h_full()
                            .child(pane),
                    ),
            );
        }
        root.children(picker_popover).into_any_element()
    }
}
