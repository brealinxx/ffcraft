//! Precision Studio button treatments and iconography.
//! Icons from Glisse's MIT examples:
//! https://github.com/0kzh/glisse/tree/91ea5e93786588b57c952ba28add1a4192caecc0/site/src/examples
use crate::design_tokens::{Radius, WorkspaceText as _, scaled_px as px};
use gpui_kit::component::{
    ActiveTheme, Icon,
    button::{Button, ButtonCustomVariant, ButtonVariants},
};
use gpui_kit::{
    App, Div, ElementId, FontWeight, InteractiveElement, MouseButton, ParentElement, Styled,
    Window, div,
};

/// Compact tactile pill toggle graphic with smooth physics-spring knob travel and blended track tint.
pub(crate) fn switch_track_animated(
    id: ElementId,
    checked: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let progress = crate::motion::spring_value(
        (id, "sw-knob"),
        f32::from(checked),
        crate::motion::fast_spatial_spring(),
        window,
        cx,
    )
    .clamp(0.0, 1.0);
    let dark = cx.theme().mode.is_dark();
    let off_bg = if dark {
        gpui_kit::white().opacity(0.18)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.22)
    };
    let on_alpha = if dark { 0.86 } else { 0.90 };
    let track_bg = off_bg.blend(cx.theme().primary.opacity(on_alpha * progress));
    let knob_left = px(2.0 + 11.0 * progress);
    div()
        .relative()
        .w(px(26.))
        .h(px(15.))
        .rounded_full()
        .flex_none()
        .bg(track_bg)
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(knob_left)
                .size(px(11.))
                .rounded_full()
                .bg(gpui_kit::white())
                .shadow_xs(),
        )
}

/// Interactive compact switch control ("pill switch + label") backed by `Button` for full
/// keyboard focus, accessibility, and testability without mimicking a Primary CTA button.
pub(crate) fn compact_switch(
    id: impl Into<ElementId>,
    checked: bool,
    label: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let id: ElementId = id.into();
    let track = switch_track_animated(id.clone(), checked, window, cx);
    let dark = cx.theme().mode.is_dark();
    let bg = if dark {
        gpui_kit::white().opacity(0.04)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0xf7f9fc))
    };
    let hover = if dark {
        gpui_kit::white().opacity(0.08)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0xedf1f7))
    };
    let active_bg = if dark {
        gpui_kit::white().opacity(0.11)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0xe3e9f3))
    };
    button(id)
        .accessibility_label(label)
        .toggled(checked)
        .h(px(26.))
        .px(px(8.))
        .rounded(Radius::CONTROL)
        .border_1()
        .border_color(cx.theme().border.opacity(if dark { 0.85 } else { 0.82 }))
        .custom(
            ButtonCustomVariant::new(cx)
                .color(bg)
                .foreground(if checked {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                })
                .hover(hover)
                .active(active_bg)
                .shadow(false),
        )
        .child(
            div().flex().items_center().gap(px(6.)).child(track).child(
                div()
                    .caption()
                    .font_weight(if checked {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .child(label),
            ),
        )
}

/// Recessed neutral 2-way choice track for binary view modes (e.g. `1× | 2×`, `Orig | FX`).
pub(crate) fn compact_pair_track(cx: &App) -> Div {
    let dark = cx.theme().mode.is_dark();
    div()
        .h(px(26.))
        .p(px(2.))
        .rounded(Radius::CONTROL)
        .bg(cx.theme().tab_bar_segmented)
        .border_1()
        .border_color(cx.theme().border.opacity(if dark { 0.82 } else { 0.72 }))
        .flex()
        .items_center()
        .gap(px(2.))
}

/// One selectable option inside `compact_pair_track`, backed by `Button` with smooth spring selection blend.
pub(crate) fn compact_pair_item(
    id: impl Into<ElementId>,
    active: bool,
    label: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Button {
    let id: ElementId = id.into();
    let t = crate::motion::spring_value(
        (id.clone(), "pair-pill"),
        f32::from(active),
        crate::motion::fast_spatial_spring(),
        window,
        cx,
    )
    .clamp(0.0, 1.0);
    let dark = cx.theme().mode.is_dark();
    let active_bg = if dark {
        gpui_kit::Hsla::from(gpui_kit::rgb(0x323948))
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
    };
    let active_border = if dark {
        gpui_kit::white().opacity(0.12)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.14)
    };
    let subtle_hover = if dark {
        gpui_kit::white().opacity(0.06)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.06)
    };
    let pill_bg = cx.theme().transparent.blend(active_bg.opacity(t));
    let hover_color = subtle_hover.blend(active_bg.opacity(t));
    let fg = cx
        .theme()
        .muted_foreground
        .blend(cx.theme().foreground.opacity(t));
    let base = button(id)
        .accessibility_label(label)
        .toggled(active)
        .h_full()
        .px(px(8.))
        .rounded(px(5.))
        .caption()
        .custom(
            ButtonCustomVariant::new(cx)
                .color(pill_bg)
                .foreground(fg)
                .hover(hover_color)
                .active(hover_color)
                .shadow(false),
        )
        .border_1()
        .border_color(active_border.opacity(active_border.a * t))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .label(label);
    if t > 0.5 { base.shadow_xs() } else { base }
}

#[derive(Clone, Copy)]
pub(crate) enum Treatment {
    /// Clean studio secondary action button.
    Secondary,
    /// Primary brand emphasis button (strictly reserved for the single main CTA per view/modal).
    Primary,
    /// Restrained tinted/outlined danger button (used in toolbars/lists so primary blue keeps focus).
    SoftDanger,
    /// Warning / retry action button.
    Warning,
}

pub(crate) fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).capture_any_mouse_down(|event, window, _| {
        if event.button == MouseButton::Right {
            window.prevent_default();
        }
    })
}

/// Standard studio action: 30 DIP tall so it sits level with inputs, segmented tracks and
/// captions instead of towering over neighbouring controls.
pub(crate) fn action(id: impl Into<ElementId>, treatment: Treatment, _cx: &App) -> Button {
    let base = button(id).rounded(Radius::CONTROL).h(px(30.)).px(px(12.));
    match treatment {
        Treatment::Secondary => base.secondary().border_1(),
        Treatment::Primary => base.primary(),
        Treatment::SoftDanger => base.danger().outline(),
        Treatment::Warning => base.warning(),
    }
}

/// Compact studio toolbar button (e.g. preview controls and inline row actions).
pub(crate) fn compact_action(id: impl Into<ElementId>, treatment: Treatment, cx: &App) -> Button {
    action(id, treatment, cx)
        .h(px(26.))
        .px(px(10.))
        .rounded(Radius::CONTROL)
}

/// Compact capsule badge reserved exclusively for live status indicators
/// (e.g. footer MCP connection and GPU acceleration pills).
pub(crate) fn status_pill(id: impl Into<ElementId>, _cx: &App) -> Button {
    button(id)
        .secondary()
        .border_1()
        .h(px(26.))
        .px(px(10.))
        .rounded_full()
}

pub(crate) fn plus() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/plus.svg"))
}
pub(crate) fn trash() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/trash.svg"))
}
pub(crate) fn copy() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/copy.svg"))
}
pub(crate) fn sidebar() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/sidebar.svg"))
}
pub(crate) fn image_icon() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/image.svg"))
}
pub(crate) fn ai_mcp() -> Icon {
    Icon::default().data(include_bytes!("../assets/glisse/ai-mcp.svg"))
}
