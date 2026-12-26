// From Uiverse.io by ErzenXz - https://uiverse.io/ErzenXz/horrible-rattlesnake-14
// MIT License, Copyright (c) ErzenXz (Erzen Krasniqi)
use gpui_kit::base::{Transition, TransitionId, animation::cubic_bezier, transition};
use gpui_kit::component::{
    ActiveTheme,
    input::{Input, InputState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    Styled, Window, canvas, div, point, px,
};
use std::time::Duration;

pub fn input_field(
    state: &Entity<InputState>,
    id: &'static str,
    input: Input,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    input_field_invalid(state, id, input, enabled, false, window, cx)
}

pub fn input_field_invalid(
    state: &Entity<InputState>,
    id: &'static str,
    input: Input,
    enabled: bool,
    invalid: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let focused = enabled && state.read(cx).focus_handle(cx).is_focused(window);
    let emphasis = focus_emphasis(("field-focus", id), focused, window, cx);
    field_surface_styled(
        id,
        // 13 DIP keeps entered values and placeholder hints on the same visual tier as the
        // 12–14 DIP captions and controls around every field.
        input
            .appearance(false)
            .text_size(crate::design_tokens::scaled_px(13.))
            .w_full()
            .min_w_0(),
        enabled,
        emphasis,
        invalid,
        cx,
    )
}

pub(super) fn focus_emphasis(
    id: impl Into<TransitionId>,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    transition(
        id,
        f32::from(focused),
        if focused {
            Transition::new(Duration::from_millis(155)).ease(cubic_bezier(0.25, 0.65, 0.35, 1.))
        } else {
            Transition::new(Duration::from_millis(110)).ease(|t| t * (2. - t))
        },
        window,
        cx,
    )
}

pub(super) fn field_surface(
    id: &'static str,
    content: impl IntoElement,
    enabled: bool,
    emphasis: f32,
    cx: &App,
) -> Div {
    field_surface_styled(id, content, enabled, emphasis, false, cx)
}

fn field_surface_styled(
    id: &'static str,
    content: impl IntoElement,
    enabled: bool,
    emphasis: f32,
    invalid: bool,
    cx: &App,
) -> Div {
    let dark = cx.theme().mode.is_dark();
    let accent = if invalid {
        cx.theme().danger
    } else {
        cx.theme().ring
    };
    let border = if invalid {
        cx.theme().danger
    } else {
        cx.theme().input
    };
    let hover = if invalid {
        cx.theme().danger
    } else {
        border.blend(cx.theme().foreground.opacity(0.22))
    };
    let field_bg = if invalid {
        if dark {
            gpui_kit::rgb(0x25181c)
        } else {
            gpui_kit::rgb(0xfff5f6)
        }
    } else if dark {
        gpui_kit::rgb(0x191c23)
    } else {
        gpui_kit::rgb(0xffffff)
    };
    let radius = crate::design_tokens::Radius::CONTROL;
    let ring_emphasis = if invalid { 1.0 } else { emphasis };
    div()
        .relative()
        .group(id)
        .min_w_0()
        .w_full()
        .child(
            div()
                .id(id)
                .absolute()
                .inset_0()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(field_bg)
                .when(enabled, |el| el.group_hover(id, |s| s.border_color(hover))),
        )
        .child(content)
        .when(ring_emphasis > 0., |el| {
            el.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if ring_emphasis >= 1. {
                            window.paint_quad(gpui_kit::quad(
                                bounds,
                                radius,
                                gpui_kit::transparent_black(),
                                px(1.5),
                                accent,
                                Default::default(),
                            ));
                            return;
                        }
                        // Trace the two halves by arc length, including the rounded corners.
                        let half = f32::from(bounds.size.width) / 2. - 1.;
                        let height = f32::from(bounds.size.height) - 2.;
                        if half <= 0. || height <= 0. {
                            return;
                        }
                        let r = (f32::from(radius) - 0.5).min(half).min(height / 2.);
                        let flat = half - r;
                        let side = height - 2. * r;
                        let corner = r * std::f32::consts::FRAC_PI_2;
                        let distance = (2. * (flat + corner) + side) * ring_emphasis;
                        let mut path = PathBuilder::stroke(px(1.5));
                        for sign in [-1., 1.] {
                            let at = |x, y| {
                                point(
                                    bounds.center().x + px(sign * x),
                                    bounds.bottom() - px(1. + y),
                                )
                            };
                            path.move_to(at(0., 0.));
                            path.line_to(at(distance.min(flat), 0.));
                            if distance <= flat {
                                continue;
                            }
                            let angle = ((distance - flat) / r).min(std::f32::consts::FRAC_PI_2);
                            let radii = point(px(r), px(r));
                            path.arc_to(
                                radii,
                                px(0.),
                                false,
                                sign < 0.,
                                at(flat + r * angle.sin(), r * (1. - angle.cos())),
                            );
                            let up = distance - flat - corner;
                            if up <= 0. {
                                continue;
                            }
                            path.line_to(at(half, r + up.min(side)));
                            if up <= side {
                                continue;
                            }
                            let angle = ((up - side) / r).min(std::f32::consts::FRAC_PI_2);
                            path.arc_to(
                                radii,
                                px(0.),
                                false,
                                sign < 0.,
                                at(flat + r * angle.cos(), height - r + r * angle.sin()),
                            );
                            if up > side + corner {
                                path.line_to(at((flat - (up - side - corner)).max(0.), height));
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, accent);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
}
