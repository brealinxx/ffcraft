use super::*;
use crate::design_tokens::{Radius, Space, Surface, WorkspaceText as _, scaled_px};
use crate::input_field::{field_surface, focus_emphasis, input_field, input_field_invalid};
use crate::motion;
use crate::ui_button::{self, Treatment, action};
use gpui_kit::base::{
    ElementExt as _, ResizeHandleState, SelectableText, TextSelection, TextSelectionScopeId,
};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, TitleBar,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    h_resizable,
    input::Input,
    resizable_panel,
    scroll::ScrollableElement,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement,
    Pixels, Render, Role, Stateful, StatefulInteractiveElement, Styled, StyledImage, WeakEntity,
    assets::IconName, div, img, relative, uniform_list,
};
use gpui_kit::{Bounds, Focusable, canvas, point, size};
use std::{cell::Cell, rc::Rc, time::Instant};

#[path = "parameter_help.rs"]
mod parameter_help;
#[path = "parameter_segments.rs"]
mod parameter_segments;
use parameter_help::ParameterHelp;
use parameter_segments::DraggableSegments;
#[path = "workspace_ai.rs"]
mod ai_studio;
#[path = "workspace_changes.rs"]
mod changes;
#[path = "workspace_dropdown.rs"]
mod dropdown;
#[path = "workspace_preferences.rs"]
mod preferences;
#[path = "workspace_sheet.rs"]
mod sheet;
pub(super) use sheet::WorkspaceSheet;

type Rect = Bounds<Pixels>;
type Measured = Rc<Cell<Rect>>;
use crate::design_tokens::scaled_px as px;

#[cfg(test)]
thread_local! {
    static TEST_SELECTABLE_BOUNDS: std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[cfg(test)]
pub(in crate::workspace) fn test_selectable_bounds(id: &str) -> Option<Bounds<Pixels>> {
    TEST_SELECTABLE_BOUNDS.with(|map| map.borrow().get(id).copied())
}

#[cfg(test)]
pub(in crate::workspace) fn test_clear_selectable_bounds() {
    TEST_SELECTABLE_BOUNDS.with(|map| map.borrow_mut().clear());
}

#[cfg(test)]
pub(in crate::workspace) fn test_any_selectable_bounds() -> Option<(String, Bounds<Pixels>)> {
    TEST_SELECTABLE_BOUNDS.with(|map| {
        map.borrow()
            .iter()
            .find(|(_, b)| b.size.width > px(40.) && b.size.height > px(10.))
            .map(|(k, b)| (k.clone(), *b))
    })
}

struct ReactiveSelectableState {
    handle: gpui_kit::base::TextSelectionHandle,
    _refresh_sub: Subscription,
}

/// Wrapper around `gpui_kit::base::SelectableText` that subscribes `window.refresh()` to
/// `TextSelectionEvent::SelectionChanged` (missing from `SelectableText::new` in `gpui-base` 0.7.1)
/// and paints a crisp Windows-style blue selection highlight as the user drags.
struct ReactiveSelectableText {
    id: gpui_kit::ElementId,
    text: gpui_kit::SharedString,
    inner: Option<SelectableText>,
}

impl IntoElement for ReactiveSelectableText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl gpui_kit::Element for ReactiveSelectableText {
    type RequestLayoutState = <SelectableText as gpui_kit::Element>::RequestLayoutState;
    type PrepaintState = <SelectableText as gpui_kit::Element>::PrepaintState;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        let handle = window.with_element_state(
            global_id.expect("ReactiveSelectableText requires a stable element id"),
            |retained: Option<ReactiveSelectableState>, window| {
                let state = retained.unwrap_or_else(|| {
                    let handle = gpui_kit::base::TextSelectionHandle::new(self.text.clone(), cx);
                    let refresh_sub = handle.refresh_window_on_change(window, cx);
                    ReactiveSelectableState {
                        handle,
                        _refresh_sub: refresh_sub,
                    }
                });
                (state.handle.clone(), state)
            },
        );
        let dark = cx.theme().mode.is_dark();
        let selection_blue = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x2b74e8)).opacity(0.46)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x0078d7)).opacity(0.30)
        };
        let mut inner = SelectableText::with_handle(self.id.clone(), handle, self.text.clone())
            .selection_color(selection_blue);
        let layout = inner.request_layout(global_id, inspector_id, window, cx);
        self.inner = Some(inner);
        layout
    }

    fn prepaint(
        &mut self,
        global_id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        #[cfg(test)]
        TEST_SELECTABLE_BOUNDS.with(|map| {
            map.borrow_mut().insert(self.id.to_string(), bounds);
        });
        self.inner
            .as_mut()
            .expect("ReactiveSelectableText::prepaint before request_layout")
            .prepaint(global_id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        global_id: Option<&gpui_kit::GlobalElementId>,
        inspector_id: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .as_mut()
            .expect("ReactiveSelectableText::paint before request_layout")
            .paint(
                global_id,
                inspector_id,
                bounds,
                request_layout,
                prepaint,
                window,
                cx,
            );
    }
}

/// Read-only text element that users can freely drag-select with the mouse (with live Windows-blue
/// selection highlight) and copy with Ctrl+C. Inherits typography from its parent container.
pub(in crate::workspace) fn selectable_text(
    id: impl Into<gpui_kit::ElementId>,
    text: impl Into<gpui_kit::SharedString>,
) -> Div {
    div().min_w_0().cursor_text().child(ReactiveSelectableText {
        id: id.into(),
        text: text.into(),
        inner: None,
    })
}

fn stable_hint_id(prefix: &'static str, text: &str) -> gpui_kit::ElementId {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    gpui_kit::ElementId::NamedInteger(prefix.into(), hasher.finish())
}

pub(super) fn file_size(bytes: u64) -> String {
    for (unit, divisor) in [("GiB", 1_u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
        if bytes >= divisor {
            return format!("{:.1} {unit}", bytes as f64 / divisor as f64);
        }
    }
    format!("{bytes} B")
}

fn timecode(seconds: f64) -> String {
    let ms = (seconds * 1000.).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

fn broken_ring(turns: f32, breath: f32, color: gpui_kit::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let radius = px(6.5 * (1. - 0.18 * breath));
            let center = bounds.center();
            let on_ring = |turn: f32| {
                let angle = turn * std::f32::consts::TAU;
                point(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                )
            };
            let mut path = gpui_kit::PathBuilder::stroke(px(1.8));
            for dash in 0..7 {
                let from = turns + dash as f32 / 7.;
                path.move_to(on_ring(from));
                path.arc_to(
                    point(radius, radius),
                    px(0.),
                    false,
                    true,
                    on_ring(from + 0.085),
                );
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color.opacity(1. - 0.45 * breath));
            }
        },
    )
    .size(px(18.))
    .flex_none()
}

fn sample_rounded_rect_point(rect: Rect, radius: f32, s_raw: f32) -> gpui_kit::Point<Pixels> {
    let x0 = f32::from(rect.origin.x);
    let y0 = f32::from(rect.origin.y);
    let w = f32::from(rect.size.width).max(1.);
    let h = f32::from(rect.size.height).max(1.);
    let x1 = x0 + w;
    let y1 = y0 + h;
    let r = radius.clamp(0., (w.min(h) * 0.5).max(0.));
    let top_len = (w - 2. * r).max(0.);
    let right_len = (h - 2. * r).max(0.);
    let arc_len = 0.5 * std::f32::consts::PI * r;
    let perimeter = (2. * (top_len + right_len) + 4. * arc_len).max(1.);
    let mut s = s_raw.rem_euclid(perimeter);

    if s <= top_len {
        return point(gpui_kit::px(x0 + r + s), gpui_kit::px(y0));
    }
    s -= top_len;
    if s <= arc_len && r > 0.01 {
        let a = -std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        return point(
            gpui_kit::px(x1 - r + r * a.cos()),
            gpui_kit::px(y0 + r + r * a.sin()),
        );
    }
    s -= arc_len;
    if s <= right_len {
        return point(gpui_kit::px(x1), gpui_kit::px(y0 + r + s));
    }
    s -= right_len;
    if s <= arc_len && r > 0.01 {
        let a = (s / arc_len) * std::f32::consts::FRAC_PI_2;
        return point(
            gpui_kit::px(x1 - r + r * a.cos()),
            gpui_kit::px(y1 - r + r * a.sin()),
        );
    }
    s -= arc_len;
    if s <= top_len {
        return point(gpui_kit::px(x1 - r - s), gpui_kit::px(y1));
    }
    s -= top_len;
    if s <= arc_len && r > 0.01 {
        let a = std::f32::consts::FRAC_PI_2 + (s / arc_len) * std::f32::consts::FRAC_PI_2;
        return point(
            gpui_kit::px(x0 + r + r * a.cos()),
            gpui_kit::px(y1 - r + r * a.sin()),
        );
    }
    s -= arc_len;
    if s <= right_len {
        return point(gpui_kit::px(x0), gpui_kit::px(y1 - r - s));
    }
    s -= right_len;
    if r > 0.01 {
        let a = std::f32::consts::PI
            + (s / arc_len.max(0.001)).clamp(0., 1.) * std::f32::consts::FRAC_PI_2;
        point(
            gpui_kit::px(x0 + r + r * a.cos()),
            gpui_kit::px(y0 + r + r * a.sin()),
        )
    } else {
        point(gpui_kit::px(x0), gpui_kit::px(y0))
    }
}

fn paint_rounded_rect_stroke(
    window: &mut Window,
    rect: Rect,
    radius: f32,
    stroke_width: Pixels,
    color: gpui_kit::Hsla,
) {
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    if w <= 2. || h <= 2. || color.a <= 0.002 {
        return;
    }
    let r = radius.clamp(0., (w.min(h) * 0.5).max(0.));
    let perimeter = 2. * ((w - 2. * r).max(0.) + (h - 2. * r).max(0.)) + std::f32::consts::TAU * r;
    let steps = ((perimeter / 6.0).ceil() as usize).clamp(32, 320);
    let mut path = gpui_kit::PathBuilder::stroke(stroke_width);
    let first = sample_rounded_rect_point(rect, r, 0.);
    path.move_to(first);
    for i in 1..=steps {
        let s = perimeter * (i as f32 / steps as f32);
        path.line_to(sample_rounded_rect_point(rect, r, s));
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

struct DashStroke {
    radius: f32,
    stroke_width: Pixels,
    dash_len: f32,
    gap_len: f32,
    phase_px: f32,
    color: gpui_kit::Hsla,
}

fn paint_marching_dashed_rounded_rect(window: &mut Window, rect: Rect, style: DashStroke) {
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    if w <= 4. || h <= 4. || style.color.a <= 0.002 {
        return;
    }
    let r = style.radius.clamp(0., (w.min(h) * 0.5).max(0.));
    let perimeter = 2. * ((w - 2. * r).max(0.) + (h - 2. * r).max(0.)) + std::f32::consts::TAU * r;
    let period = (style.dash_len + style.gap_len).max(4.);
    let count = (perimeter / period).floor().max(4.) as usize;
    let adjusted_period = perimeter / count as f32;
    let adjusted_dash = (adjusted_period * (style.dash_len / period)).max(2.);
    let offset = style.phase_px.rem_euclid(adjusted_period);
    let sub_steps = ((adjusted_dash / 3.0).ceil() as usize).clamp(2, 8);
    let mut path = gpui_kit::PathBuilder::stroke(style.stroke_width);
    for i in 0..count {
        let start = i as f32 * adjusted_period + offset;
        let p0 = sample_rounded_rect_point(rect, r, start);
        path.move_to(p0);
        for k in 1..=sub_steps {
            let s = start + adjusted_dash * (k as f32 / sub_steps as f32);
            path.line_to(sample_rounded_rect_point(rect, r, s));
        }
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, style.color);
    }
}

#[derive(Default)]
pub(super) struct CardGeometry {
    focus: std::cell::OnceCell<FocusHandle>,
    pub(super) frame: Measured,
    pub(super) metadata: Measured,
}

fn measure(target: &Measured) -> impl IntoElement {
    let target = target.clone();
    canvas(move |bounds, _, _| target.set(bounds), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

pub(super) struct DetailsMotion {
    id: u64,
    started: Instant,
    from: f32,
    closing: bool,
    reduce_motion: bool,
    source_rect: Option<Rect>,
    origin_focus: FocusHandle,
    modal_focus: FocusHandle,
    heading_focus: FocusHandle,
    selection_scope: TextSelectionScopeId,
}

impl DetailsMotion {
    fn progress(&self, now: Instant) -> f32 {
        let target = if self.closing { 0. } else { 1. };
        let seconds = if self.reduce_motion {
            if self.closing { 0.135 } else { 0.145 }
        } else if self.closing {
            0.235
        } else {
            0.260
        };
        let span = (target - self.from).abs();
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / (seconds * span).max(0.001))
        .min(1.);
        if t >= 1. {
            return target;
        }
        let eased = if self.reduce_motion {
            motion::ease_out_quad(t)
        } else if self.closing {
            // Smooth drawer slide-back curve: crisp acceleration out of center, gentle dock into slot.
            gpui_kit::base::animation::cubic_bezier(0.32, 0.04, 0.22, 1.0)(t)
        } else {
            // Expressive drawer pull-out curve: snappy emergence from left-rail slot, soft settle.
            gpui_kit::base::animation::cubic_bezier(0.22, 1.0, 0.36, 1.0)(t)
        };
        self.from + (target - self.from) * eased
    }
}

enum SegmentLayout {
    Horizontal,
    Vertical,
}

fn scroll_handle(id: &'static str, window: &mut Window, cx: &mut App) -> gpui_kit::ScrollHandle {
    window
        .use_keyed_state(id, cx, |_, _| gpui_kit::ScrollHandle::new())
        .read(cx)
        .clone()
}

// Paint in the viewport after the scrolled content. Using the live handle here
// also follows keyboard scrolling and layout changes without a second render.
// Uses a gentle dual-layer ease-out fade instead of a dense linear bar so light
// studio surfaces never show a hard gray band at scroll boundaries.
fn scroll_edges(handle: gpui_kit::ScrollHandle, surface: gpui_kit::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let bounds = handle.bounds();
            let above = -handle.offset().y;
            let below = handle.max_offset().y - above;
            for (top, distance) in [(true, above), (false, below)] {
                if distance <= px(0.5) {
                    continue;
                }
                let factor = (f32::from(distance) / 28.).clamp(0., 1.);
                let angle = if top { 180. } else { 0. };
                let outer_depth = distance.min(px(28.)).min(bounds.size.height * 0.22);
                let inner_depth = (outer_depth * 0.42).max(px(1.));
                let outer_y = if top {
                    bounds.top()
                } else {
                    bounds.bottom() - outer_depth
                };
                let inner_y = if top {
                    bounds.top()
                } else {
                    bounds.bottom() - inner_depth
                };
                window.paint_quad(gpui_kit::fill(
                    Rect::new(
                        point(bounds.left(), outer_y),
                        size(bounds.size.width, outer_depth),
                    ),
                    gpui_kit::linear_gradient(
                        angle,
                        gpui_kit::linear_color_stop(surface.opacity(0.30 * factor), 0.),
                        gpui_kit::linear_color_stop(surface.opacity(0.), 1.),
                    ),
                ));
                window.paint_quad(gpui_kit::fill(
                    Rect::new(
                        point(bounds.left(), inner_y),
                        size(bounds.size.width, inner_depth),
                    ),
                    gpui_kit::linear_gradient(
                        angle,
                        gpui_kit::linear_color_stop(surface.opacity(0.38 * factor), 0.),
                        gpui_kit::linear_color_stop(surface.opacity(0.), 1.),
                    ),
                ));
            }
        },
    )
    .absolute()
    .inset_0()
}

fn parameter_action(id: &'static str, cx: &App) -> Button {
    action(id, Treatment::Secondary, cx)
        .min_w_0()
        .max_w_full()
        .flex_shrink_0()
        .overflow_hidden()
}

fn indexed_checkbox(
    id: (&'static str, usize),
    checked: bool,
    disabled: bool,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let phase = motion::value(
        (id.0, id.1.to_string()),
        f32::from(checked),
        motion::ROW,
        window,
        cx,
    );
    let scale = 1. - 0.08 * (std::f32::consts::TAU * phase).sin();
    let theme = cx.theme();
    let ring = theme.ring;
    let surface = theme.muted.blend(theme.primary.opacity(phase));
    let mark = Icon::default()
        .data(include_bytes!("../assets/glisse/check.svg"))
        .size(px(16. * scale))
        .text_color(theme.primary_foreground);
    gpui_kit::base::Checkbox::new(id)
        .checked(checked)
        .disabled(disabled)
        .flex()
        .items_center()
        .rounded(Radius::CONTROL)
        .border_1()
        .border_color(theme.transparent)
        .focus_visible(move |s| s.border_color(ring))
        .opacity(if disabled { 0.45 } else { 1. })
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border.blend(theme.primary.opacity(phase)))
                .bg(surface)
                .flex()
                .items_center()
                .justify_center()
                .child(div().opacity(phase).child(mark)),
        )
        .on_change(move |state, _, window, cx| {
            change(
                &matches!(state, gpui_kit::base::CheckboxState::Checked),
                window,
                cx,
            )
        })
}

fn checkbox(
    id: &'static str,
    label: &'static str,
    checked: bool,
    disabled: bool,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let phase = motion::value((id, "check"), f32::from(checked), motion::ROW, window, cx);
    let scale = 1. - 0.08 * (std::f32::consts::TAU * phase).sin();
    let theme = cx.theme();
    let ring = theme.ring;
    let surface = theme.muted.blend(theme.primary.opacity(phase));
    let mark = Icon::default()
        .data(include_bytes!("../assets/glisse/check.svg"))
        .size(px(20. * scale))
        .text_color(theme.primary_foreground);
    gpui_kit::base::Checkbox::new(id)
        .checked(checked)
        .disabled(disabled)
        .accessibility_label(label)
        .flex()
        .items_center()
        .gap(Space::CONTROL)
        .min_h(px(32.))
        .rounded(Radius::CONTROL)
        .border_1()
        .border_color(theme.transparent)
        .focus_visible(move |s| s.border_color(ring))
        .opacity(if disabled { 0.45 } else { 1. })
        .child(
            div()
                .size(px(24.))
                .flex_none()
                .flex()
                .justify_center()
                .items_center()
                .child(
                    div()
                        .size(px(20. * scale))
                        .rounded(px(6. * scale))
                        .bg(surface)
                        .border_1()
                        .border_color(
                            theme
                                .muted_foreground
                                .opacity(0.62)
                                .blend(theme.primary.opacity(phase)),
                        )
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().flex_none().opacity(phase).child(mark)),
                ),
        )
        .child(div().min_w_0().body_text().child(label))
        .on_change(move |state, _, window, cx| {
            change(
                &(state == gpui_kit::base::CheckboxState::Checked),
                window,
                cx,
            )
        })
}

fn sliding_control(
    id: &'static str,
    selected: usize,
    buttons: Vec<Button>,
    layout: SegmentLayout,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let count = buttons.len();
    let columns = match layout {
        SegmentLayout::Horizontal => count,
        SegmentLayout::Vertical => 1,
    };
    let rows = count.div_ceil(columns);
    let mut track = div().relative().flex().flex_col();
    let indicator_motion = if selected < count {
        let row = selected / columns;
        let row_len = (count - row * columns).min(columns);
        let target_width = 1. / row_len as f32;
        let target_x = (selected % columns) as f32 * target_width;
        let target_y = row as f32 / rows as f32;
        let x = motion::spring_value(
            (id, "x"),
            target_x,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        let y = motion::spring_value(
            (id, "y"),
            target_y,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        let width = motion::spring_value(
            (id, "width"),
            target_width,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        Some((x, y, width))
    } else {
        None
    };
    if let Some((x, y, width)) = indicator_motion {
        let indicator = div()
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(width))
            .h(relative(1. / rows as f32))
            .rounded(Radius::CONTROL)
            .bg(cx.theme().tab_active)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_xs();
        track = track.child(indicator);
    }
    let theme = cx.theme();
    let track_color = if id == "trial-mode-indicator" {
        theme.transparent
    } else {
        theme.tab_bar_segmented
    };
    let subtle_hover = if theme.mode.is_dark() {
        gpui_kit::white().opacity(0.06)
    } else {
        gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.06)
    };
    let mut buttons = buttons.into_iter().enumerate().map(|(index, button)| {
        let active = index == selected;
        let text = if active {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let hover = if active {
            theme.transparent
        } else {
            subtle_hover
        };
        button
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(text)
                    .hover(hover)
                    .active(theme.transparent)
                    .shadow(false),
            )
            .toggled(active)
            .rounded(Radius::CONTROL)
            .flex_1()
            .min_w_0()
            .when(!active, |b| b.cursor_pointer())
            .when(matches!(layout, SegmentLayout::Vertical), |b| {
                b.justify_start()
            })
            .when(!matches!(layout, SegmentLayout::Vertical), |b| {
                b.justify_center()
            })
    });
    for _ in 0..rows {
        track = track.child(
            div()
                .flex()
                .w_full()
                .children(buttons.by_ref().take(columns)),
        );
    }
    div()
        .when(id != "trial-mode-indicator", |track| track.p(Space::INSET))
        .rounded(Radius::TRACK)
        .bg(track_color)
        .child(track)
}

#[derive(Clone)]
struct QueueRowDrag {
    row_id: u64,
    title: String,
}

struct QueueRowDragPreview {
    title: String,
}

impl Render for QueueRowDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().mode.is_dark();
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(Radius::CONTROL)
            .bg(if dark {
                gpui_kit::rgb(0x252b38)
            } else {
                gpui_kit::rgb(0xffffff)
            })
            .border_1()
            .border_color(cx.theme().primary.opacity(0.7))
            .shadow_md()
            .caption()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().foreground)
            .max_w(px(220.))
            .truncate()
            .child(self.title.clone())
    }
}

fn format_size_delta(input_bytes: u64, output_bytes: u64) -> (String, i32) {
    if input_bytes == 0 || output_bytes == 0 {
        return (file_size(output_bytes), 0);
    }
    let pct =
        (((output_bytes as f64 - input_bytes as f64) / input_bytes as f64) * 100.0).round() as i32;
    let label = format!(
        "{} → {} ({pct:+}%)",
        file_size(input_bytes),
        file_size(output_bytes)
    );
    (label, pct)
}

impl TrialWorkspace {
    fn field_id(index: usize) -> &'static str {
        [
            "trial.value",
            "trial.height",
            "trial.fps",
            "trial.audio-kbps",
            "trial.png",
            "trial.output",
            "trial.pattern",
            "trial.trim-start",
            "trial.trim-end",
            "trial.image-target",
            "trial.width",
            "trial.crop-top",
            "trial.crop-bottom",
            "trial.crop-left",
            "trial.crop-right",
            "trial.brightness",
            "trial.contrast",
            "trial.saturation",
            "trial.audio-gain",
            "trial.encoder-profile",
            "trial.extra-options",
            "trial.pdf-pages",
            "trial.pdf-pages-per-file",
            "trial.pdf-dpi",
            "trial.pdf-quality",
            "trial.pdf-margin",
            "trial.pdf-watermark",
            "trial.pdf-max-dim",
            "trial.speed",
            "trial.audio-fade-in",
            "trial.audio-fade-out",
            "trial.wm-opacity",
            "trial.wm-scale",
            "trial.wm-margin",
            "trial.sub-font-size",
            "trial.sub-margin-v",
            "trial.icon-radius",
            "trial.icon-padding",
            "trial.icon-sizes",
            "trial.alpha-dilate",
            "trial.audio-sample-rate",
            "trial.audio-highpass",
            "trial.lut-intensity",
            "trial.audio-delay-ms",
            "trial.audio-silence-db",
            "trial.video-fade-in",
            "trial.video-fade-out",
            "trial.text-wm-text",
            "trial.text-wm-font-size",
            "trial.text-wm-color",
            "trial.text-wm-opacity",
            "trial.text-wm-margin",
            "trial.ext-audio-vol",
        ][index]
    }

    fn field(
        &self,
        index: usize,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = Self::field_id(index);
        let numeric = !matches!(
            index,
            OUTPUT
                | PATTERN
                | ENCODER_PROFILE
                | EXTRA_OPTIONS
                | PDF_PAGES
                | PDF_WATERMARK
                | ICON_SIZES
                | TEXT_WM_TEXT
                | TEXT_WM_COLOR
        );
        let invalid = self.is_field_invalid(index);
        let editor = input_field_invalid(
            &self.fields[index],
            id,
            Input::new(&self.fields[index])
                .id(id)
                .accessibility_id(id)
                .aria_label(label)
                .disabled(self.busy()),
            !self.busy(),
            invalid,
            window,
            cx,
        );
        div()
            .flex()
            .min_w_0()
            .gap(Space::CONTROL)
            .when(numeric, |row| row.items_center().justify_between())
            .when(!numeric, |row| row.flex_col())
            .child(
                div()
                    .min_w_0()
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .when_some(
                        parameter_help::field_help(index, self.current()),
                        |text, help| text.parameter_help(label, help, cx),
                    )
                    .child(label),
            )
            .child(
                div()
                    .when(numeric, |el| el.w(px(90.)).flex_shrink_0())
                    .child(editor),
            )
    }
    fn header(&self, _cx: &Context<Self>) -> TitleBar {
        // Leave top-left clean and uncluttered (reserves space for future macOS traffic lights
        // while keeping Windows drag region clean and focused).
        TitleBar::new().child(div().flex_1().h_full())
    }
    fn workflow_toggle(&self, wide: bool, cx: &Context<Self>) -> Button {
        let toggle_label = if self.workflow_collapsed {
            self.text("展开工作流", "Expand workflow")
        } else {
            self.text("收起工作流", "Collapse workflow")
        };
        ui_button::button("trial-toggle-workflow")
            .ghost()
            .w(if wide { px(40.) } else { px(36.) })
            .h(if wide { px(38.) } else { px(36.) })
            .rounded(Radius::CONTROL)
            .p_0()
            .flex_none()
            .border_0()
            .accessibility_id("trial.toggle-workflow")
            .accessibility_label(toggle_label)
            .tooltip(toggle_label)
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ui_button::sidebar().size(px(18.))),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                gpui_kit::base::apply_system_reduce_motion(cx);
                this.workflow_collapsed = !this.workflow_collapsed;
                cx.notify();
            }))
    }
    fn navigation(
        &self,
        wide: bool,
        open: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let dark = cx.theme().mode.is_dark();
        let ext_agents = self.detected_external_agent_count();
        let mcp_live = matches!(
            self.mcp_overview.summary,
            core::McpConnectionSummary::Connected | core::McpConnectionSummary::Busy
        );
        let ai_running = self.ai_assistant.running
            || self.mcp_overview.summary == core::McpConnectionSummary::Busy;
        let ai_dot = if ai_running {
            cx.theme().warning
        } else if ext_agents > 0 || mcp_live {
            cx.theme().success
        } else {
            cx.theme().primary
        };
        let ai_tooltip = if self.english {
            if ai_running {
                "FFCraft AI · Running task… Click to open".to_owned()
            } else if ext_agents > 0 {
                format!("FFCraft AI / MCP · {ext_agents} local agent(s) ready")
            } else {
                "FFCraft AI / MCP · Natural-language media processing".to_owned()
            }
        } else if ai_running {
            "FFCraft AI · 正在处理媒体任务… 点击查看".to_owned()
        } else if ext_agents > 0 {
            format!("FFCraft AI / MCP · 已识别 {ext_agents} 个本地引擎，点击直接对话处理媒体")
        } else {
            "FFCraft AI / MCP · 自然语言处理媒体与管理本地引擎".to_owned()
        };
        let ai_sub_label = if ai_running {
            self.text("处理中…", "Busy…").to_owned()
        } else if ext_agents > 0 {
            if self.english {
                format!("{ext_agents} ready")
            } else {
                format!("{ext_agents} 个就绪")
            }
        } else {
            "MCP".to_owned()
        };
        let ai_tint_bg = cx.theme().primary.opacity(if dark { 0.14 } else { 0.10 });
        let ai_tint_hover = cx.theme().primary.opacity(if dark { 0.22 } else { 0.16 });
        let ai_tint_active = cx.theme().primary.opacity(if dark { 0.28 } else { 0.21 });
        let ai_tint_border = cx.theme().primary.opacity(if dark { 0.36 } else { 0.28 });
        let ai_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let modes = [
            (
                Mode::Media,
                "trial-media",
                Icon::new(IconName::Play).size(px(18.)),
                self.text("影音", "Media"),
                self.text("视频/音频", "Video/Audio"),
            ),
            (
                Mode::Audio,
                "trial-audio",
                Icon::new(IconName::Mic).size(px(18.)),
                self.text("音频", "Audio"),
                self.text("音频处理", "Audio processing"),
            ),
            (
                Mode::Image,
                "trial-image",
                ui_button::image_icon().size(px(18.)),
                self.text("图片", "Images"),
                self.text("图片处理", "Image processing"),
            ),
            (
                Mode::Pdf,
                "trial-pdf",
                Icon::new(IconName::FileText).size(px(18.)),
                self.text("PDF", "PDF"),
                self.text("PDF 文档处理", "PDF tools"),
            ),
        ];
        let mode_count = modes.len() as f32;
        // Reserve the exact icon slot width (40px wide rail = 56px rail - 2*8px scaled padding;
        // 36px in compact horizontal mode) so every icon stays dead-center at every UI scale.
        let slot_w = if wide { px(40.) } else { px(36.) };
        let slot_h = if wide { px(38.) } else { px(36.) };
        let label_alpha = ((open - 0.78) / 0.22).clamp(0., 1.);
        let selected_mode = modes.iter().position(|m| m.0 == self.mode).unwrap();
        let buttons = modes
            .into_iter()
            .map(|(mode, id, icon, label, description)| {
                ui_button::button(id)
                    .ghost()
                    .accessibility_id(id)
                    .accessibility_label(description)
                    .tooltip(description)
                    .h(slot_h)
                    .p_0()
                    .border_0()
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .h_full()
                            .items_center()
                            .when(mode == self.mode && !self.busy(), |el| {
                                el.text_color(cx.theme().sidebar_primary_foreground)
                            })
                            .child(
                                div()
                                    .w(slot_w)
                                    .h(slot_h)
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon),
                            )
                            .when(label_alpha > 0., |el| {
                                el.child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .opacity(label_alpha)
                                        .body_text()
                                        .child(label),
                                )
                            }),
                    )
                    .disabled(self.busy())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.change_mode(mode, window, cx)),
                    )
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .when(wide, |el| el.h_full())
            .p(px(8.))
            .gap(px(8.))
            .bg(Surface::Chrome.background(cx))
            .when(!wide, |el| {
                el.rounded(Radius::PANEL)
                    .border_1()
                    .border_color(cx.theme().border)
                    .flex_row()
                    .items_center()
            })
            .relative()
            .overflow_hidden()
            .child(self.workflow_toggle(wide, cx))
            .child(
                sliding_control(
                    "trial-mode-indicator",
                    selected_mode,
                    buttons,
                    if wide {
                        SegmentLayout::Vertical
                    } else {
                        SegmentLayout::Horizontal
                    },
                    window,
                    cx,
                )
                .when(!wide, |track| {
                    track.flex_none().w(px(mode_count * (36. + 68. * open)))
                }),
            )
            .child(div().flex_1())
            .child(
                ui_button::button("trial-ai-assistant")
                    .min_w_0()
                    .p_0()
                    .h(if wide { px(42.) } else { px(36.) })
                    .when(wide, |el| el.w_full())
                    .when(!wide, |el| el.w(px(38. + 74. * open)))
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(ai_tint_border)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(ai_tint_bg)
                            .foreground(ai_fg)
                            .hover(ai_tint_hover)
                            .active(ai_tint_active)
                            .shadow(false),
                    )
                    .accessibility_id("trial.ai-assistant")
                    .accessibility_label("FFCraft AI / MCP")
                    .tooltip(ai_tooltip)
                    .on_click(cx.listener(|this, _, window, cx| this.open_ai_assistant(window, cx)))
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .h_full()
                            .items_center()
                            .child(
                                div()
                                    .relative()
                                    .w(slot_w)
                                    .h_full()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(ui_button::ai_mcp().size(px(19.)).text_color(ai_fg))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(7.))
                                            .right(px(7.))
                                            .size(px(6.))
                                            .rounded_full()
                                            .bg(ai_dot),
                                    ),
                            )
                            .when(label_alpha > 0., |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .min_w_0()
                                        .pr(px(6.))
                                        .opacity(label_alpha)
                                        .child(
                                            div()
                                                .caption()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .whitespace_nowrap()
                                                .text_color(cx.theme().foreground)
                                                .child("FFCraft AI"),
                                        )
                                        .child(
                                            div()
                                                .text_size(scaled_px(10.5))
                                                .line_height(scaled_px(13.))
                                                .whitespace_nowrap()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(ai_sub_label),
                                        ),
                                )
                            }),
                    ),
            )
    }
    fn param_card(&self, title: &'static str, cx: &App) -> Div {
        self.param_card_inner(title, false, None, cx)
    }

    fn param_card_resettable(
        &self,
        title: &'static str,
        modified: bool,
        reset_id: &'static str,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let reset_btn = (modified && !self.busy()).then(|| {
            div()
                .id(reset_id)
                .caption()
                .px(px(6.))
                .py(px(1.))
                .rounded_full()
                .text_color(cx.theme().primary)
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().primary.opacity(0.12)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_reset(this, window, cx);
                    this.load_editor(window, cx);
                    cx.notify();
                }))
                .child(self.text("还原", "Reset"))
                .into_any_element()
        });
        self.param_card_inner(title, modified, reset_btn, cx)
    }

    fn param_card_inner(
        &self,
        title: &'static str,
        modified: bool,
        reset_btn: Option<gpui_kit::AnyElement>,
        cx: &App,
    ) -> Div {
        let dark = cx.theme().mode.is_dark();
        // Precision Studio tonal card surface on top of the right Parameters Inspector (`Surface::Files`).
        let fill = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x232833))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf7f9fc))
        };
        let border = if modified {
            cx.theme().primary.opacity(if dark { 0.42 } else { 0.34 })
        } else {
            cx.theme().border.opacity(if dark { 0.68 } else { 0.72 })
        };
        div()
            .flex()
            .flex_col()
            .gap(Space::CONTROL)
            .p(px(10.))
            .rounded(Radius::CONTROL)
            .bg(fill)
            .border_1()
            .border_color(border)
            .min_w_0()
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
                            .when(modified, |row| {
                                row.child(
                                    div()
                                        .w(px(2.5))
                                        .h(px(11.))
                                        .rounded_full()
                                        .bg(cx.theme().primary),
                                )
                            })
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground.opacity(0.88))
                                    .child(title),
                            ),
                    )
                    .when_some(reset_btn, |row, btn| row.child(btn)),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn collapsible_param_card(
        &self,
        key: &'static str,
        title: &'static str,
        summary: String,
        modified: bool,
        body: impl IntoElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let expanded = self.is_section_expanded(key);
        let dark = cx.theme().mode.is_dark();
        let fill = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x222631))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf7f9fc))
        };
        let border = if modified {
            cx.theme().primary.opacity(if dark { 0.38 } else { 0.30 })
        } else {
            cx.theme().border.opacity(if dark { 0.62 } else { 0.68 })
        };
        let chev_t = motion::value_asymmetric(
            ("sec-chev", key),
            expanded,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let rot = if cx.reduce_motion() {
            if expanded { std::f32::consts::PI } else { 0.0 }
        } else {
            chev_t * std::f32::consts::PI
        };
        let header = div()
            .id(key)
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::TIGHT)
            .cursor_pointer()
            .rounded(Radius::CONTROL)
            .py(px(1.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_section(key, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .when(modified, |row| {
                        row.child(
                            div()
                                .w(px(2.5))
                                .h(px(11.))
                                .rounded_full()
                                .bg(cx.theme().primary),
                        )
                    })
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground.opacity(0.88))
                            .child(title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .when(!summary.is_empty(), |el| {
                        el.child(
                            div()
                                .caption()
                                .truncate()
                                .max_w(px(150.))
                                .text_color(if modified {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(summary),
                        )
                    })
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(13.))
                            .text_color(cx.theme().muted_foreground)
                            .rotate(gpui_kit::radians(rot)),
                    ),
            );

        let mut card = div()
            .flex()
            .flex_col()
            .p(px(10.))
            .rounded(Radius::CONTROL)
            .bg(fill)
            .border_1()
            .border_color(border)
            .min_w_0()
            .child(header);
        if let Some((progress, alpha, measure)) =
            motion::collapse_progress(("sec-body", key), expanded, window, cx)
        {
            card = card.child(motion::wrap_collapse(
                expanded,
                progress,
                alpha,
                &measure,
                px(0.),
                div()
                    .pt(Space::CONTROL)
                    .flex()
                    .flex_col()
                    .gap(Space::CONTROL)
                    .min_w_0()
                    .child(body),
            ));
        }
        card
    }

    /// Compact inline Key-Value inspector row (left muted label, right flexible control).
    fn kv_row(&self, label: &'static str, control: impl IntoElement, cx: &App) -> Div {
        div()
            .flex()
            .items_center()
            .gap(Space::CONTROL)
            .w_full()
            .min_w_0()
            .child(
                div()
                    .w(px(86.))
                    .flex_none()
                    .caption()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(control))
    }

    /// Compact inline Key-Value inspector row with hover parameter help on the left label.
    fn kv_row_help(
        &self,
        label: &'static str,
        help_title: &'static str,
        help_body: (&'static str, &'static str),
        control: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(Space::CONTROL)
            .w_full()
            .min_w_0()
            .child(
                div()
                    .w(px(86.))
                    .flex_none()
                    .caption()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .parameter_help(help_title, help_body, cx)
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(control))
    }

    /// Hybrid preset dropdown + direct custom numeric input composite row (`kv_combo_number`).
    /// Picking a preset immediately applies it and syncs the numeric field; typing any valid
    /// value switches the preset dropdown indicator to "Custom" without blocking free input.
    #[allow(clippy::too_many_arguments)]
    fn kv_combo_number(
        &self,
        label: &'static str,
        dropdown_id: &'static str,
        dropdown_aria: &'static str,
        preset_labels: Vec<String>,
        matched_preset: Option<usize>,
        field_index: usize,
        unit: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_preset: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let fid = Self::field_id(field_index);
        let invalid = self.is_field_invalid(field_index);
        let trigger_override = matched_preset
            .is_none()
            .then(|| self.text("自定义", "Custom").to_owned());
        let dropdown = self.dropdown_inner(
            dropdown_id,
            dropdown_aria,
            preset_labels,
            trigger_override,
            matched_preset.unwrap_or(0),
            self.busy(),
            window,
            cx,
            move |this, idx, window, cx| {
                on_preset(this, idx, window, cx);
                this.load_editor(window, cx);
                cx.notify();
            },
        );
        let editor = input_field_invalid(
            &self.fields[field_index],
            fid,
            Input::new(&self.fields[field_index])
                .id(fid)
                .accessibility_id(fid)
                .aria_label(label)
                .disabled(self.busy()),
            !self.busy(),
            invalid,
            window,
            cx,
        );
        let combo = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .w_full()
            .min_w_0()
            .child(div().flex_1().min_w(px(68.)).child(dropdown))
            .child(div().w(px(64.)).flex_none().child(editor))
            .when(!unit.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(scaled_px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child(unit),
                )
            });
        self.kv_row(label, combo, cx)
    }

    /// Subtle inline preflight hint shown beside parameters affected by container/mode constraints.
    fn inline_preflight_hint(&self, warn: bool, message: impl Into<String>, cx: &App) -> Div {
        let message = message.into();
        let hint_id = stable_hint_id("preflight-hint", &message);
        let dark = cx.theme().mode.is_dark();
        let (bg, border, fg) = if warn {
            let c = cx.theme().button_warning;
            (
                c.opacity(if dark { 0.14 } else { 0.12 }),
                c.opacity(if dark { 0.42 } else { 0.45 }),
                if dark {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0xf6c373))
                } else {
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x9a5800))
                },
            )
        } else {
            let c = cx.theme().primary;
            (
                c.opacity(if dark { 0.10 } else { 0.06 }),
                c.opacity(if dark { 0.28 } else { 0.20 }),
                if dark {
                    cx.theme().sidebar_primary_foreground
                } else {
                    cx.theme().muted_foreground
                },
            )
        };
        div()
            .w_full()
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_size(scaled_px(11.))
            .line_height(scaled_px(15.))
            .text_color(fg)
            .child(selectable_text(hint_id, message))
    }

    fn compact_field(
        &self,
        index: usize,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = Self::field_id(index);
        let invalid = self.is_field_invalid(index);
        let editor = input_field_invalid(
            &self.fields[index],
            id,
            Input::new(&self.fields[index])
                .id(id)
                .accessibility_id(id)
                .aria_label(label)
                .disabled(self.busy()),
            !self.busy(),
            invalid,
            window,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(Space::TIGHT)
            .child(
                div()
                    .caption()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .when_some(
                        parameter_help::field_help(index, self.current()),
                        |text, help| text.parameter_help(label, help, cx),
                    )
                    .child(label),
            )
            .child(editor)
    }

    fn quick_chips<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        items: &[(T, &'static str)],
        selected: T,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let busy = self.busy();
        let dark = cx.theme().mode.is_dark();
        let active_bg = cx.theme().primary.opacity(if dark { 0.18 } else { 0.11 });
        let active_hover = cx.theme().primary.opacity(if dark { 0.24 } else { 0.16 });
        let active_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let active_border = cx.theme().primary.opacity(if dark { 0.52 } else { 0.42 });
        let mut row = div().flex().flex_wrap().gap(Space::TIGHT);
        for (idx, &(value, label)) in items.iter().enumerate() {
            let active = value == selected;
            let apply = apply.clone();
            let base = ui_button::button((id, idx))
                .label(label)
                .h(px(24.))
                .px(Space::CONTROL)
                .rounded(Radius::CONTROL)
                .caption()
                .disabled(busy);
            let btn = if active {
                base.custom(
                    ButtonCustomVariant::new(cx)
                        .color(active_bg)
                        .foreground(active_fg)
                        .hover(active_hover)
                        .active(active_hover)
                        .shadow(false),
                )
                .border_1()
                .border_color(active_border)
                .font_weight(FontWeight::SEMIBOLD)
            } else {
                base.secondary().border_1()
            }
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.busy() {
                    apply(this, value, window, cx);
                    cx.notify();
                }
            }));
            row = row.child(btn);
        }
        row
    }

    fn picture_section(
        &self,
        s: &Settings,
        for_image: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut sec = div().flex().flex_col().gap(Space::CARD).min_w_0();
        let res_presets: &[(u32, &'static str)] = &[
            (0, self.text("原画", "Source")),
            (2160, "4K"),
            (1440, "1440p"),
            (1080, "1080p"),
            (720, "720p"),
            (480, "480p"),
        ];
        sec = sec.child(
            self.param_card_resettable(
                self.text("尺寸缩放", "Dimensions"),
                s.max_width > 0 || s.max_height > 0,
                "trial-reset-card-dims",
                |this, _, _| {
                    let cur = this.current_mut();
                    cur.max_width = 0;
                    cur.max_height = 0;
                },
                cx,
            )
            .child(self.quick_chips(
                "trial-quick-height",
                res_presets,
                s.max_height,
                cx,
                |this, h, window, cx| {
                    this.current_mut().max_height = h;
                    this.load_editor(window, cx);
                },
            ))
            .child(
                div()
                    .flex()
                    .gap(Space::CONTROL)
                    .min_w_0()
                    .child(self.compact_field(
                        WIDTH,
                        self.text("最大宽度 (0=不限)", "Max width (0=auto)"),
                        window,
                        cx,
                    ))
                    .child(self.compact_field(
                        HEIGHT,
                        self.text("最大高度 (0=原始)", "Max height (0=orig)"),
                        window,
                        cx,
                    )),
            ),
        );
        if !for_image {
            let fps_presets: &[(u32, &'static str)] = &[
                (0, self.text("原帧率", "Source")),
                (60, "60"),
                (30, "30"),
                (24, "24"),
            ];
            let mut fps_card = self
                .param_card_resettable(
                    self.text("帧率控制", "Frame rate"),
                    s.fps > 0,
                    "trial-reset-card-fps",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.fps = 0;
                        cur.fps_mode = core::FrameRateMode::Peak;
                    },
                    cx,
                )
                .child(self.quick_chips(
                    "trial-quick-fps",
                    fps_presets,
                    s.fps,
                    cx,
                    |this, fps, window, cx| {
                        this.current_mut().fps = fps;
                        this.load_editor(window, cx);
                    },
                ))
                .child(self.compact_field(
                    FPS,
                    self.text(
                        "自定义帧率 (0=原始，最高 120)",
                        "Custom FPS (0=orig, max 120)",
                    ),
                    window,
                    cx,
                ));
            let show_fps_mode = s.fps > 0;
            if let Some((prog, alpha, measure)) =
                motion::collapse_progress("trial-fps-mode-collapse", show_fps_mode, window, cx)
            {
                let modes = [
                    (
                        core::FrameRateMode::Peak,
                        self.text("峰值上限 (VFR)", "Peak (VFR)"),
                    ),
                    (
                        core::FrameRateMode::Constant,
                        self.text("恒定帧率 (CFR)", "Constant (CFR)"),
                    ),
                ];
                let items = modes
                    .into_iter()
                    .enumerate()
                    .map(|(i, (m, label))| (m, ui_button::button(("fpsm", i)).label(label)))
                    .collect();
                fps_card = fps_card.child(motion::wrap_collapse(
                    show_fps_mode,
                    prog,
                    alpha,
                    &measure,
                    px(8.),
                    self.draggable_segments(
                        ("trial-fps-mode", 2),
                        items,
                        s.fps_mode,
                        window,
                        cx,
                        |this, mode, _, cx| {
                            this.current_mut().fps_mode = mode;
                            cx.notify();
                        },
                    ),
                ));
            }
            sec = sec.child(fps_card);
        }
        let rotations = [
            (
                core::Rotation::None,
                self.text("0° · 原始方向", "0° · Original"),
            ),
            (
                core::Rotation::Rotate90,
                self.text("90° · 顺时针", "90° · Clockwise"),
            ),
            (
                core::Rotation::Rotate180,
                self.text("180° · 倒置", "180° · Upside down"),
            ),
            (
                core::Rotation::Rotate270,
                self.text("270° · 逆时针", "270° · Counter-CW"),
            ),
        ];
        let rot_idx = rotations
            .iter()
            .position(|(r, _)| *r == s.rotation)
            .unwrap_or(0);
        sec = sec
            .child(
                self.param_card_resettable(
                    self.text("旋转与镜像", "Orientation"),
                    s.rotation != core::Rotation::None || s.flip_h || s.flip_v,
                    "trial-reset-card-orient",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.rotation = core::Rotation::None;
                        cur.flip_h = false;
                        cur.flip_v = false;
                    },
                    cx,
                )
                .child(self.kv_row(
                    self.text("旋转角度", "Rotation"),
                    self.dropdown(
                        "trial-rotation",
                        self.text("旋转角度", "Rotation"),
                        rotations.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        rot_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            if let Some((rot, _)) = rotations.get(idx) {
                                this.current_mut().rotation = *rot;
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(Space::CARD)
                        .child(checkbox(
                            "trial-flip-h",
                            self.text("水平镜像", "Flip H"),
                            s.flip_h,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().flip_h = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .child(checkbox(
                            "trial-flip-v",
                            self.text("垂直翻转", "Flip V"),
                            s.flip_v,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().flip_v = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        )),
                ),
            )
            .child(
                self.param_card_resettable(
                    self.text("边缘裁剪 (像素)", "Crop margins (px)"),
                    !s.crop.is_empty(),
                    "trial-reset-card-crop",
                    |this, _, _| {
                        this.current_mut().crop = core::Crop::default();
                    },
                    cx,
                )
                .child(
                    div()
                        .flex()
                        .gap(Space::CONTROL)
                        .min_w_0()
                        .child(self.compact_field(CROP_TOP, self.text("上 Top", "Top"), window, cx))
                        .child(self.compact_field(
                            CROP_BOTTOM,
                            self.text("下 Bottom", "Bottom"),
                            window,
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(Space::CONTROL)
                        .min_w_0()
                        .child(self.compact_field(
                            CROP_LEFT,
                            self.text("左 Left", "Left"),
                            window,
                            cx,
                        ))
                        .child(self.compact_field(
                            CROP_RIGHT,
                            self.text("右 Right", "Right"),
                            window,
                            cx,
                        )),
                )
                .child(
                    div().flex().justify_end().child(
                        ui_button::compact_action(
                            "trial-picture-autocrop",
                            Treatment::Secondary,
                            cx,
                        )
                        .caption()
                        .label(if self.preview.crop_detecting {
                            self.text("正在检测黑边…", "Detecting…")
                        } else {
                            self.text("自动检测黑边", "Auto-detect black bars")
                        })
                        .disabled(
                            self.busy() || self.preview.crop_detecting || self.selected.is_none(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run_auto_crop(window, cx);
                        })),
                    ),
                ),
            );
        if !for_image {
            let ratios = [
                (
                    core::AspectRatio::Original,
                    self.text("原始比例", "Original ratio"),
                ),
                (
                    core::AspectRatio::Ratio16x9,
                    self.text("16:9 · 宽屏横版", "16:9 · Widescreen"),
                ),
                (
                    core::AspectRatio::Ratio9x16,
                    self.text("9:16 · 短视频竖版", "9:16 · Vertical"),
                ),
                (
                    core::AspectRatio::Ratio1x1,
                    self.text("1:1 · 方形画幅", "1:1 · Square"),
                ),
                (
                    core::AspectRatio::Ratio4x3,
                    self.text("4:3 · 经典画幅", "4:3 · Classic"),
                ),
            ];
            let fit_modes = [
                (
                    core::AspectFitMode::PadBlur,
                    self.text("模糊背景填充", "Blur background pad"),
                ),
                (
                    core::AspectFitMode::PadBlack,
                    self.text("纯黑边填充", "Black bars pad"),
                ),
                (
                    core::AspectFitMode::CropCenter,
                    self.text("居中裁切铺满", "Center crop fill"),
                ),
            ];
            let ratio_idx = ratios
                .iter()
                .position(|(v, _)| *v == s.aspect_ratio)
                .unwrap_or(0);
            let fit_idx = fit_modes
                .iter()
                .position(|(v, _)| *v == s.aspect_fit_mode)
                .unwrap_or(0);
            let mut aspect_card = self
                .param_card_resettable(
                    self.text("画幅比例与横竖屏适配", "Aspect ratio & framing"),
                    s.aspect_ratio != core::AspectRatio::Original,
                    "trial-reset-card-aspect",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.aspect_ratio = core::AspectRatio::Original;
                        cur.aspect_fit_mode = core::AspectFitMode::PadBlur;
                    },
                    cx,
                )
                .child(self.kv_row(
                    self.text("画幅比例", "Aspect ratio"),
                    self.dropdown(
                        "trial-aspect-ratio",
                        self.text("画幅比例", "Aspect ratio"),
                        ratios.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        ratio_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            if let Some((v, _)) = ratios.get(idx) {
                                this.current_mut().aspect_ratio = *v;
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                ));
            let aspect_fit_open = s.aspect_ratio != core::AspectRatio::Original;
            if let Some((progress, alpha, measure)) =
                motion::collapse_progress("trial-aspect-fit-collapse", aspect_fit_open, window, cx)
            {
                let fit_el = self.kv_row(
                    self.text("填充方式", "Fit mode"),
                    self.dropdown(
                        "trial-aspect-fit",
                        self.text("填充方式", "Fit mode"),
                        fit_modes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        fit_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            if let Some((v, _)) = fit_modes.get(idx) {
                                this.current_mut().aspect_fit_mode = *v;
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                );
                aspect_card = aspect_card.child(motion::wrap_collapse(
                    aspect_fit_open,
                    progress,
                    alpha,
                    &measure,
                    px(8.),
                    fit_el,
                ));
            }
            sec = sec.child(aspect_card);
        }
        sec
    }

    fn filters_section(&self, s: &Settings, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let deint = [
            (core::Deinterlace::Off, self.text("关闭", "Off")),
            (core::Deinterlace::Fast, self.text("快速", "Fast")),
            (core::Deinterlace::Default, self.text("标准", "Bwdif")),
            (core::Deinterlace::Bob, self.text("倍帧", "Bob")),
        ];
        let denoise = [
            (core::Denoise::Off, self.text("关闭", "Off")),
            (core::Denoise::Light, self.text("轻度", "Light")),
            (core::Denoise::Medium, self.text("中度", "Medium")),
            (core::Denoise::Strong, self.text("强力", "Strong")),
        ];
        let sharpen = [
            (core::Sharpen::Off, self.text("关闭", "Off")),
            (core::Sharpen::Light, self.text("轻锐", "Light")),
            (core::Sharpen::Medium, self.text("中锐", "Medium")),
            (core::Sharpen::Adaptive, "CAS"),
        ];
        let has_eq = s.brightness.abs() > 0.001
            || (s.contrast - 1.).abs() > 0.001
            || (s.saturation - 1.).abs() > 0.001;
        div()
            .flex()
            .flex_col()
            .gap(Space::CARD)
            .min_w_0()
            .child(
                self.param_card_resettable(
                    self.text("画质优化", "Enhancement"),
                    s.deinterlace != core::Deinterlace::Off
                        || s.denoise != core::Denoise::Off
                        || s.sharpen != core::Sharpen::Off
                        || s.deband
                        || s.grayscale,
                    "trial-reset-card-enhance",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.deinterlace = core::Deinterlace::Off;
                        cur.denoise = core::Denoise::Off;
                        cur.sharpen = core::Sharpen::Off;
                        cur.deband = false;
                        cur.grayscale = false;
                    },
                    cx,
                )
                .child(
                    self.kv_row(
                        self.text("去隔行", "Deinterlace"),
                        self.dropdown(
                            "trial-deinterlace",
                            self.text("去隔行 (Deinterlace)", "Deinterlace"),
                            deint.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            deint
                                .iter()
                                .position(|(v, _)| *v == s.deinterlace)
                                .unwrap_or(0),
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((v, _)) = deint.get(idx) {
                                    this.current_mut().deinterlace = *v;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ),
                )
                .child(
                    self.kv_row(
                        self.text("画面降噪", "Denoise"),
                        self.dropdown(
                            "trial-denoise",
                            self.text("降噪 (hqdn3d)", "Denoise (hqdn3d)"),
                            denoise.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            denoise
                                .iter()
                                .position(|(v, _)| *v == s.denoise)
                                .unwrap_or(0),
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((v, _)) = denoise.get(idx) {
                                    this.current_mut().denoise = *v;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ),
                )
                .child(
                    self.kv_row(
                        self.text("画面锐化", "Sharpen"),
                        self.dropdown(
                            "trial-sharpen",
                            self.text("锐化 (Unsharp / CAS)", "Sharpen (Unsharp / CAS)"),
                            sharpen.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            sharpen
                                .iter()
                                .position(|(v, _)| *v == s.sharpen)
                                .unwrap_or(0),
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((v, _)) = sharpen.get(idx) {
                                    this.current_mut().sharpen = *v;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(Space::CARD)
                        .child(
                            div()
                                .child(checkbox(
                                    "trial-deband",
                                    self.text("去色带", "Deband"),
                                    s.deband,
                                    self.busy(),
                                    cx.listener(|this, checked: &bool, _, cx| {
                                        this.current_mut().deband = *checked;
                                        cx.notify();
                                    }),
                                    window,
                                    cx,
                                ))
                                .parameter_help(
                                    self.text("去色带", "Deband"),
                                    parameter_help::DEBAND,
                                    cx,
                                ),
                        )
                        .child(checkbox(
                            "trial-grayscale",
                            self.text("黑白灰度", "Grayscale"),
                            s.grayscale,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().grayscale = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        )),
                ),
            )
            .child(
                self.param_card_resettable(
                    self.text("色彩微调 (EQ)", "Color adjustment (EQ)"),
                    has_eq,
                    "trial-reset-eq",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.brightness = 0.;
                        cur.contrast = 1.;
                        cur.saturation = 1.;
                    },
                    cx,
                )
                .child(
                    div()
                        .flex()
                        .gap(Space::TIGHT)
                        .min_w_0()
                        .child(self.compact_field(
                            BRIGHTNESS,
                            self.text("亮度 (-0.5~0.5)", "Bright."),
                            window,
                            cx,
                        ))
                        .child(self.compact_field(
                            CONTRAST,
                            self.text("对比度 (0.5~2)", "Contrast"),
                            window,
                            cx,
                        ))
                        .child(self.compact_field(
                            SATURATION,
                            self.text("饱和度 (0~2)", "Saturat."),
                            window,
                            cx,
                        )),
                ),
            )
            .child({
                let has_wm = !s.watermark_path.trim().is_empty();
                let wm_label = if has_wm {
                    std::path::Path::new(&s.watermark_path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| s.watermark_path.clone())
                } else {
                    self.text(
                        "未选择水印图片 (PNG/WebP/JPG)",
                        "No watermark image selected",
                    )
                    .to_owned()
                };
                let mut wm_card = self
                    .param_card_resettable(
                        self.text("图片水印叠加", "Watermark overlay"),
                        has_wm,
                        "trial-reset-watermark",
                        |this, _, _| {
                            let cur = this.current_mut();
                            cur.watermark_path.clear();
                            cur.watermark_position = core::WatermarkPosition::TopRight;
                            cur.watermark_opacity = 0.75;
                            cur.watermark_scale_percent = 15;
                            cur.watermark_margin_px = 16;
                        },
                        cx,
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .child(
                                ui_button::compact_action(
                                    "trial-pick-watermark",
                                    Treatment::Secondary,
                                    cx,
                                )
                                .h(px(28.))
                                .caption()
                                .label(self.text("选择水印图", "Choose logo"))
                                .disabled(self.busy())
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.pick_aux_file(window, cx, |this, path, _, cx| {
                                            this.current_mut().watermark_path =
                                                core::display_path(&path);
                                            cx.notify();
                                        });
                                    },
                                )),
                            )
                            .when(has_wm, |row| {
                                row.child(
                                    ui_button::button("trial-clear-watermark")
                                        .ghost()
                                        .label(self.text("移除", "Clear"))
                                        .disabled(self.busy())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.current_mut().watermark_path.clear();
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .caption()
                                    .text_ellipsis()
                                    .text_color(if has_wm {
                                        cx.theme().foreground
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .child(wm_label),
                            ),
                    );
                if let Some((progress, alpha, measure)) =
                    motion::collapse_progress("trial-wm-controls-collapse", has_wm, window, cx)
                {
                    let positions = [
                        (core::WatermarkPosition::TopLeft, self.text("左上", "TL")),
                        (core::WatermarkPosition::TopRight, self.text("右上", "TR")),
                        (core::WatermarkPosition::BottomLeft, self.text("左下", "BL")),
                        (
                            core::WatermarkPosition::BottomRight,
                            self.text("右下", "BR"),
                        ),
                        (core::WatermarkPosition::Center, self.text("居中", "Ctr")),
                    ];
                    let opacities = [(40u8, "40%"), (60, "60%"), (75, "75%"), (100, "100%")];
                    let current_op = (s.watermark_opacity * 100.0).round() as u8;
                    let scales = [(10u32, "10%"), (15, "15%"), (25, "25%"), (35, "35%")];
                    let margins = [(8u32, "8px"), (16, "16px"), (24, "24px"), (36, "36px")];
                    let pos_idx = positions
                        .iter()
                        .position(|(v, _)| *v == s.watermark_position)
                        .unwrap_or(1);
                    let wm_controls = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .child(self.kv_row(
                            self.text("水印位置", "Position"),
                            self.dropdown(
                                "trial-wm-pos",
                                self.text("水印位置", "Watermark position"),
                                positions.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                pos_idx,
                                self.busy(),
                                window,
                                cx,
                                move |this, idx, _, cx| {
                                    if let Some((v, _)) = positions.get(idx) {
                                        this.current_mut().watermark_position = *v;
                                        cx.notify();
                                    }
                                },
                            ),
                            cx,
                        ))
                        .child(self.kv_combo_number(
                            self.text("不透明度", "Opacity"),
                            "trial-wm-op",
                            self.text("水印不透明度", "Watermark opacity"),
                            opacities.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            opacities.iter().position(|(v, _)| *v == current_op),
                            WM_OPACITY,
                            "%",
                            window,
                            cx,
                            move |this, idx, _, _| {
                                if let Some((v, _)) = opacities.get(idx) {
                                    this.current_mut().watermark_opacity = f32::from(*v) / 100.0;
                                }
                            },
                        ))
                        .child(
                            self.kv_combo_number(
                                self.text("宽度比例", "Scale"),
                                "trial-wm-scale",
                                self.text("水印宽度比例", "Watermark scale"),
                                scales.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                scales
                                    .iter()
                                    .position(|(v, _)| *v == s.watermark_scale_percent),
                                WM_SCALE,
                                "%",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = scales.get(idx) {
                                        this.current_mut().watermark_scale_percent = *v;
                                    }
                                },
                            ),
                        )
                        .child(
                            self.kv_combo_number(
                                self.text("边缘边距", "Margin"),
                                "trial-wm-margin",
                                self.text("水印边距 (px)", "Watermark margin (px)"),
                                margins.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                margins
                                    .iter()
                                    .position(|(v, _)| *v == s.watermark_margin_px),
                                WM_MARGIN,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = margins.get(idx) {
                                        this.current_mut().watermark_margin_px = *v;
                                    }
                                },
                            ),
                        );
                    wm_card = wm_card.child(motion::wrap_collapse(
                        has_wm,
                        progress,
                        alpha,
                        &measure,
                        px(8.),
                        wm_controls,
                    ));
                }
                wm_card
            })
            .child({
                let has_twm = !s.text_watermark.trim().is_empty();
                let mut twm_card = self
                    .param_card_resettable(
                        self.text("纯文字水印", "Text watermark"),
                        has_twm,
                        "trial-reset-text-watermark",
                        |this, _, _| {
                            let cur = this.current_mut();
                            cur.text_watermark.clear();
                            cur.text_watermark_position = core::WatermarkPosition::BottomRight;
                            cur.text_watermark_font_size = 36;
                            cur.text_watermark_color = "#FFFFFF".into();
                            cur.text_watermark_opacity = 0.85;
                            cur.text_watermark_margin_px = 24;
                        },
                        cx,
                    )
                    .child(self.compact_field(
                        TEXT_WM_TEXT,
                        self.text("水印文字（留空关闭）", "Watermark text (blank = off)"),
                        window,
                        cx,
                    ));
                if let Some((progress, alpha, measure)) =
                    motion::collapse_progress("trial-twm-controls-collapse", has_twm, window, cx)
                {
                    let positions = [
                        (core::WatermarkPosition::TopLeft, self.text("左上", "TL")),
                        (core::WatermarkPosition::TopRight, self.text("右上", "TR")),
                        (core::WatermarkPosition::BottomLeft, self.text("左下", "BL")),
                        (
                            core::WatermarkPosition::BottomRight,
                            self.text("右下", "BR"),
                        ),
                        (core::WatermarkPosition::Center, self.text("居中", "Ctr")),
                    ];
                    let pos_idx = positions
                        .iter()
                        .position(|(v, _)| *v == s.text_watermark_position)
                        .unwrap_or(3);
                    let font_sizes = [(24u32, "24px"), (36, "36px"), (48, "48px"), (72, "72px")];
                    let opacities = [(40u8, "40%"), (65, "65%"), (85, "85%"), (100, "100%")];
                    let cur_twm_op = (s.text_watermark_opacity * 100.0).round() as u8;
                    let margins = [(12u32, "12px"), (24, "24px"), (40, "40px"), (64, "64px")];
                    let swatches: [(&'static str, u32); 4] = [
                        ("#FFFFFF", 0xffffff),
                        ("#000000", 0x111111),
                        ("#FFD43B", 0xffd43b),
                        ("#FF5A5F", 0xff5a5f),
                    ];
                    let color_row =
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .w_full()
                            .min_w_0()
                            .children(swatches.into_iter().enumerate().map(
                                |(si, (hex, rgb_hex))| {
                                    let active = s.text_watermark_color.eq_ignore_ascii_case(hex);
                                    div()
                                        .id(("trial-twm-swatch", si))
                                        .size(px(20.))
                                        .rounded_full()
                                        .bg(gpui_kit::rgb(rgb_hex))
                                        .border_1()
                                        .border_color(if active {
                                            cx.theme().primary
                                        } else {
                                            cx.theme().border
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if !this.busy() {
                                                this.current_mut().text_watermark_color =
                                                    hex.to_owned();
                                                this.load_editor(window, cx);
                                                cx.notify();
                                            }
                                        }))
                                },
                            ))
                            .child(
                                div().flex_1().min_w(px(72.)).child(input_field_invalid(
                                    &self.fields[TEXT_WM_COLOR],
                                    Self::field_id(TEXT_WM_COLOR),
                                    Input::new(&self.fields[TEXT_WM_COLOR])
                                        .id(Self::field_id(TEXT_WM_COLOR))
                                        .accessibility_id(Self::field_id(TEXT_WM_COLOR))
                                        .disabled(self.busy()),
                                    !self.busy(),
                                    self.is_field_invalid(TEXT_WM_COLOR),
                                    window,
                                    cx,
                                )),
                            );
                    let twm_controls = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .child(self.kv_row(
                            self.text("文字位置", "Position"),
                            self.dropdown(
                                "trial-twm-pos",
                                self.text("文字水印位置", "Text watermark position"),
                                positions.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                pos_idx,
                                self.busy(),
                                window,
                                cx,
                                move |this, idx, _, cx| {
                                    if let Some((v, _)) = positions.get(idx) {
                                        this.current_mut().text_watermark_position = *v;
                                        cx.notify();
                                    }
                                },
                            ),
                            cx,
                        ))
                        .child(
                            self.kv_combo_number(
                                self.text("文字字号", "Font size"),
                                "trial-twm-size",
                                self.text("文字水印字号", "Text watermark font size"),
                                font_sizes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                font_sizes
                                    .iter()
                                    .position(|(v, _)| *v == s.text_watermark_font_size),
                                TEXT_WM_FONT_SIZE,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = font_sizes.get(idx) {
                                        this.current_mut().text_watermark_font_size = *v;
                                    }
                                },
                            ),
                        )
                        .child(self.kv_row(self.text("文字颜色", "Color"), color_row, cx))
                        .child(self.kv_combo_number(
                            self.text("不透明度", "Opacity"),
                            "trial-twm-op",
                            self.text("文字水印透明度", "Text watermark opacity"),
                            opacities.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            opacities.iter().position(|(v, _)| *v == cur_twm_op),
                            TEXT_WM_OPACITY,
                            "%",
                            window,
                            cx,
                            move |this, idx, _, _| {
                                if let Some((v, _)) = opacities.get(idx) {
                                    this.current_mut().text_watermark_opacity =
                                        f32::from(*v) / 100.0;
                                }
                            },
                        ))
                        .child(
                            self.kv_combo_number(
                                self.text("边缘边距", "Margin"),
                                "trial-twm-margin",
                                self.text("文字水印边距", "Text watermark margin"),
                                margins.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                margins
                                    .iter()
                                    .position(|(v, _)| *v == s.text_watermark_margin_px),
                                TEXT_WM_MARGIN,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = margins.get(idx) {
                                        this.current_mut().text_watermark_margin_px = *v;
                                    }
                                },
                            ),
                        );
                    twm_card = twm_card.child(motion::wrap_collapse(
                        has_twm,
                        progress,
                        alpha,
                        &measure,
                        px(8.),
                        twm_controls,
                    ));
                }
                twm_card
            })
            .child({
                let vfade_mod = s.video_fade_in > 0.01 || s.video_fade_out > 0.01;
                let vfade_presets = [
                    (0u16, self.text("关", "Off")),
                    (5, "0.5s"),
                    (10, "1.0s"),
                    (20, "2.0s"),
                    (30, "3.0s"),
                ];
                let in_ds = (s.video_fade_in * 10.0).round() as u16;
                let out_ds = (s.video_fade_out * 10.0).round() as u16;
                let in_match = ((s.video_fade_in * 10.0) - f64::from(in_ds))
                    .abs()
                    .lt(&0.05)
                    .then(|| vfade_presets.iter().position(|(v, _)| *v == in_ds))
                    .flatten();
                let out_match = ((s.video_fade_out * 10.0) - f64::from(out_ds))
                    .abs()
                    .lt(&0.05)
                    .then(|| vfade_presets.iter().position(|(v, _)| *v == out_ds))
                    .flatten();
                self.param_card_resettable(
                    self.text("画面淡入 / 淡出", "Video fade in / out"),
                    vfade_mod,
                    "trial-reset-video-fade",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.video_fade_in = 0.0;
                        cur.video_fade_out = 0.0;
                    },
                    cx,
                )
                .child(self.kv_combo_number(
                    self.text("画面淡入", "Fade in"),
                    "trial-video-fade-in",
                    self.text("画面淡入时长 (秒)", "Video fade-in duration (s)"),
                    vfade_presets.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    in_match,
                    VIDEO_FADE_IN,
                    "s",
                    window,
                    cx,
                    move |this, idx, _, _| {
                        if let Some((v, _)) = vfade_presets.get(idx) {
                            this.current_mut().video_fade_in = f64::from(*v) / 10.0;
                        }
                    },
                ))
                .child(self.kv_combo_number(
                    self.text("画面淡出", "Fade out"),
                    "trial-video-fade-out",
                    self.text("画面淡出时长 (秒)", "Video fade-out duration (s)"),
                    vfade_presets.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    out_match,
                    VIDEO_FADE_OUT,
                    "s",
                    window,
                    cx,
                    move |this, idx, _, _| {
                        if let Some((v, _)) = vfade_presets.get(idx) {
                            this.current_mut().video_fade_out = f64::from(*v) / 10.0;
                        }
                    },
                ))
            })
    }

    fn video_advanced_section(
        &self,
        s: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(Space::CARD)
            .min_w_0()
            .child(
                self.param_card_resettable(
                    self.text("编码速度与调优", "Speed & tune"),
                    s.encoder_preset != core::EncoderPreset::Medium
                        || s.encoder_tune != core::EncoderTune::None
                        || s.ten_bit,
                    "trial-reset-card-speed",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.encoder_preset = core::EncoderPreset::Medium;
                        cur.encoder_tune = core::EncoderTune::None;
                        cur.ten_bit = false;
                    },
                    cx,
                )
                .child(self.kv_row(
                    self.text("编码速度", "Speed preset"),
                    self.encoder_preset_control(window, cx),
                    cx,
                ))
                .child(self.kv_row(
                    self.text("画质调优", "Encoder tune"),
                    self.encoder_tune_control(window, cx),
                    cx,
                ))
                .child(
                    div()
                        .child(checkbox(
                            "trial-ten-bit",
                            self.text("10-bit 色深输出（减少色带）", "10-bit color depth"),
                            s.ten_bit,
                            self.busy() || s.hw_accel != core::HardwareAccel::Software,
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().ten_bit = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .parameter_help(
                            self.text("10-bit 色深", "10-bit color"),
                            parameter_help::TEN_BIT,
                            cx,
                        ),
                )
                .when(s.hw_accel != core::HardwareAccel::Software, |card| {
                    card.child(self.inline_preflight_hint(
                        false,
                        self.text(
                            "10-bit 色深需切换为软件 (CPU) 编码",
                            "10-bit color depth requires Software (CPU) encoding",
                        ),
                        cx,
                    ))
                }),
            )
            .child(
                self.param_card_resettable(
                    self.text("进阶参数", "Advanced encoder"),
                    !s.encoder_profile.trim().is_empty() || !s.extra_options.trim().is_empty(),
                    "trial-reset-card-adv",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.encoder_profile.clear();
                        cur.extra_options.clear();
                    },
                    cx,
                )
                .child(self.compact_field(
                    ENCODER_PROFILE,
                    self.text("Profile（high / main，空=自动）", "Profile (blank=auto)"),
                    window,
                    cx,
                ))
                .child(self.compact_field(
                    EXTRA_OPTIONS,
                    self.text("附加参数（key=val:key2=val2）", "Extra args (key=val:...)"),
                    window,
                    cx,
                )),
            )
    }

    fn audio_subtitles_section(
        &self,
        s: &Settings,
        audio_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut sec = div().flex().flex_col().gap(Space::CARD).min_w_0();
        let selected_row = self
            .selected
            .and_then(|id| self.rows.iter().find(|r| r.id == id));
        if let Some(row) = selected_row {
            let track_info = format!(
                "{}: {} · {}: {}",
                self.text("源音轨", "Audio tracks"),
                row.info.audio_tracks.len(),
                self.text("内嵌字幕", "Subtitles"),
                row.info.subtitle_tracks.len(),
            );
            sec = sec.child(
                div()
                    .caption()
                    .px(Space::CONTROL)
                    .py(Space::TIGHT)
                    .rounded(Radius::CONTROL)
                    .bg(cx.theme().muted.opacity(0.62))
                    .text_color(cx.theme().muted_foreground)
                    .child(track_info),
            );
        }
        if !audio_only {
            let mut track_card = self
                .param_card(self.text("音频轨道", "Audio track"), cx)
                .child(self.kv_row_help(
                    self.text("音频处理", "Audio mode"),
                    self.text("音频处理", "Audio handling"),
                    parameter_help::AUDIO_HANDLING,
                    self.audio_control(window, cx),
                    cx,
                ));
            let show_tracks = s.audio != Audio::Remove;
            if let Some((prog, alpha, measure)) =
                motion::collapse_progress("trial-audio-tracks-collapse", show_tracks, window, cx)
            {
                let track_modes = [
                    (
                        core::AudioTracks::First,
                        self.text("首条音轨", "First track"),
                    ),
                    (core::AudioTracks::All, self.text("全部音轨", "All tracks")),
                ];
                track_card = track_card.child(motion::wrap_collapse(
                    show_tracks,
                    prog,
                    alpha,
                    &measure,
                    px(8.),
                    self.draggable_segments(
                        ("trial-audio-tracks", 2),
                        track_modes
                            .into_iter()
                            .enumerate()
                            .map(|(i, (v, l))| (v, ui_button::button(("at", i)).label(l)))
                            .collect(),
                        match s.audio_tracks {
                            core::AudioTracks::All => core::AudioTracks::All,
                            _ => core::AudioTracks::First,
                        },
                        window,
                        cx,
                        |this, v, _, cx| {
                            this.current_mut().audio_tracks = v;
                            cx.notify();
                        },
                    ),
                ));
            }
            sec = sec.child(track_card);
        }
        let show_audio_transcode = audio_only || s.audio == Audio::Transcode;
        if let Some((at_prog, at_alpha, at_measure)) = motion::collapse_progress(
            "trial-audio-transcode-collapse",
            show_audio_transcode,
            window,
            cx,
        ) {
            let mut transcode_col = div().flex().flex_col().gap(Space::CARD).min_w_0();
            let mut quality_card = self.param_card(
                if audio_only {
                    self.text("音质与码率", "Audio quality & bitrate")
                } else {
                    self.text("音频编码", "Audio encoding")
                },
                cx,
            );
            let mut adv_audio_body = div().flex().flex_col().gap(Space::CONTROL).min_w_0();
            if matches!(s.format, Format::Wav | Format::Flac) {
                let depths: Vec<(core::libff::AudioBitDepth, &'static str)> =
                    if s.format == Format::Wav {
                        vec![
                            (
                                core::libff::AudioBitDepth::Auto,
                                self.text("16-bit 默认", "16-bit"),
                            ),
                            (core::libff::AudioBitDepth::Bit24, "24-bit"),
                            (core::libff::AudioBitDepth::Float32, "32-bit Float"),
                        ]
                    } else {
                        vec![
                            (core::libff::AudioBitDepth::Auto, self.text("自动", "Auto")),
                            (core::libff::AudioBitDepth::Bit16, "16-bit"),
                            (core::libff::AudioBitDepth::Bit24, "24-bit"),
                        ]
                    };
                let cur_depth = if s.format == Format::Wav
                    && s.audio_bit_depth == core::libff::AudioBitDepth::Bit16
                {
                    core::libff::AudioBitDepth::Auto
                } else {
                    s.audio_bit_depth
                };
                let cur_depth_idx = depths
                    .iter()
                    .position(|(d, _)| *d == cur_depth)
                    .unwrap_or(0);
                let depth_values: Vec<_> = depths.iter().map(|(d, _)| *d).collect();
                quality_card = quality_card.child(self.kv_row(
                    self.text("采样位深", "Bit depth"),
                    self.dropdown(
                        "trial-audio-bitdepth",
                        self.text("采样位深 (PCM / FLAC)", "Sample bit depth"),
                        depths.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        cur_depth_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            if let Some(d) = depth_values.get(idx) {
                                this.current_mut().audio_bit_depth = *d;
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                ));
            }
            if !matches!(
                s.format,
                Format::Wav | Format::Flac | Format::Mp3 | Format::Ogg | Format::Opus
            ) {
                let codecs = [
                    (
                        core::AudioCodec::Auto,
                        self.text("自动（按容器）", "Auto (by format)"),
                    ),
                    (core::AudioCodec::Aac, "AAC"),
                    (core::AudioCodec::Opus, "Opus"),
                    (core::AudioCodec::Mp3, "MP3"),
                    (core::AudioCodec::Ac3, "AC3 (Dolby)"),
                    (core::AudioCodec::Eac3, "E-AC3"),
                    (core::AudioCodec::Flac, "FLAC"),
                ];
                let current_idx = codecs
                    .iter()
                    .position(|(c, _)| *c == s.audio_codec)
                    .unwrap_or(0);
                let codec_block = self.kv_row(
                    self.text("音频编码", "Audio codec"),
                    self.dropdown(
                        "trial-audio-codec",
                        self.text("音频编码器", "Audio codec"),
                        codecs.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        current_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            this.current_mut().audio_codec = codecs[idx].0;
                            cx.notify();
                        },
                    ),
                    cx,
                );
                if audio_only {
                    adv_audio_body = adv_audio_body.child(codec_block);
                } else {
                    quality_card = quality_card.child(codec_block);
                }
            }
            let has_bitrate = !matches!(s.format, Format::Wav | Format::Flac)
                && !matches!(
                    s.audio_codec,
                    core::AudioCodec::Flac | core::AudioCodec::Pcm
                );
            if has_bitrate {
                let kbps_presets: &[(u32, &'static str)] = &[
                    (96, "96k"),
                    (128, "128k"),
                    (192, "192k"),
                    (256, "256k"),
                    (320, "320k"),
                ];
                quality_card = quality_card
                    .child(self.quick_chips(
                        "trial-quick-akbps",
                        kbps_presets,
                        s.audio_kbps,
                        cx,
                        |this, rate, window, cx| {
                            this.current_mut().audio_kbps = rate;
                            this.load_editor(window, cx);
                        },
                    ))
                    .child(self.compact_field(
                        AUDIO,
                        self.text("码率 kb/s (16–512)", "Bitrate kb/s (16–512)"),
                        window,
                        cx,
                    ));
            } else if audio_only {
                quality_card = quality_card.child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.text(
                            "当前为无损音频格式，直接保留原始音质。",
                            "Lossless audio format selected; original quality is preserved.",
                        )),
                );
            }
            let mixdowns = [
                (core::AudioMixdown::Original, self.text("原声道", "Source")),
                (core::AudioMixdown::Stereo, self.text("立体声", "Stereo")),
                (core::AudioMixdown::Mono, self.text("单声道", "Mono")),
                (core::AudioMixdown::Surround51, "5.1"),
            ];
            let rates: [(u32, &'static str); 7] = [
                (0, self.text("自动", "Auto")),
                (16000, "16k"),
                (22050, "22.05k"),
                (32000, "32k"),
                (44100, "44.1k"),
                (48000, "48k"),
                (96000, "96k"),
            ];
            let mix_idx = mixdowns
                .iter()
                .position(|(v, _)| *v == s.audio_mixdown)
                .unwrap_or(0);
            let rate_match = rates.iter().position(|(v, _)| *v == s.audio_sample_rate);
            let mix_block = self.kv_row(
                self.text("声道混音", "Mixdown"),
                self.dropdown(
                    "trial-audio-mixdown",
                    self.text("声道混音", "Mixdown"),
                    mixdowns.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    mix_idx,
                    self.busy(),
                    window,
                    cx,
                    move |this, idx, _, cx| {
                        if let Some((v, _)) = mixdowns.get(idx) {
                            this.current_mut().audio_mixdown = *v;
                            cx.notify();
                        }
                    },
                ),
                cx,
            );
            let rate_block = self.kv_combo_number(
                self.text("采样率", "Sample rate"),
                "trial-audio-rate",
                self.text("采样率 (Hz)", "Sample rate (Hz)"),
                rates.iter().map(|(_, l)| (*l).to_owned()).collect(),
                rate_match,
                AUDIO_SAMPLE_RATE,
                "Hz",
                window,
                cx,
                move |this, idx, _, _| {
                    if let Some((v, _)) = rates.get(idx) {
                        this.current_mut().audio_sample_rate = *v;
                    }
                },
            );
            if audio_only {
                adv_audio_body = adv_audio_body.child(mix_block).child(rate_block);
                let adv_mod = s.audio_codec != core::AudioCodec::Auto
                    || s.audio_mixdown != core::AudioMixdown::Original
                    || s.audio_sample_rate != 0;
                let mix_lbl = match s.audio_mixdown {
                    core::AudioMixdown::Original => self.text("原声道", "Source"),
                    core::AudioMixdown::Stereo => self.text("立体声", "Stereo"),
                    core::AudioMixdown::Mono => self.text("单声道", "Mono"),
                    core::AudioMixdown::Surround51 => "5.1",
                };
                let rate_lbl = if s.audio_sample_rate == 0 {
                    self.text("自动采样", "Auto Hz").to_owned()
                } else {
                    format!("{} Hz", s.audio_sample_rate)
                };
                transcode_col =
                    transcode_col
                        .child(quality_card)
                        .child(self.collapsible_param_card(
                            "sec-audio-advanced",
                            self.text("编码器、声道与采样率", "Codec, mixdown & sample rate"),
                            format!("{mix_lbl} · {rate_lbl}"),
                            adv_mod,
                            adv_audio_body,
                            window,
                            cx,
                        ));
            } else {
                quality_card = quality_card.child(mix_block).child(rate_block);
                transcode_col = transcode_col.child(quality_card);
            }

            let fade_choices = [
                (0u16, self.text("关", "Off")),
                (5, "0.5s"),
                (15, "1.5s"),
                (30, "3.0s"),
            ];
            let fade_in_ds = (s.audio_fade_in * 10.0).round() as u16;
            let fade_out_ds = (s.audio_fade_out * 10.0).round() as u16;
            let fade_in_match = ((s.audio_fade_in * 10.0) - f64::from(fade_in_ds))
                .abs()
                .lt(&0.05)
                .then(|| fade_choices.iter().position(|(v, _)| *v == fade_in_ds))
                .flatten();
            let fade_out_match = ((s.audio_fade_out * 10.0) - f64::from(fade_out_ds))
                .abs()
                .lt(&0.05)
                .then(|| fade_choices.iter().position(|(v, _)| *v == fade_out_ds))
                .flatten();
            let hpf_choices = [
                (0u32, self.text("关", "Off")),
                (60, "60Hz"),
                (80, "80Hz"),
                (100, "100Hz"),
                (120, "120Hz"),
            ];
            let delay_choices = [
                (-500i32, "-500ms"),
                (-200, "-200ms"),
                (0, "0ms"),
                (200, "+200ms"),
                (500, "+500ms"),
            ];
            let silence_choices = [
                (-50i32, "-50dB"),
                (-40, "-40dB"),
                (-30, "-30dB"),
                (-20, "-20dB"),
            ];
            let silence_int = s.audio_silence_threshold_db.round() as i32;
            let silence_match = (s.audio_silence_threshold_db - silence_int as f32)
                .abs()
                .lt(&0.05)
                .then(|| silence_choices.iter().position(|(v, _)| *v == silence_int))
                .flatten();
            let vol_modified = s.audio_gain_db.abs() > 0.05
                || s.audio_normalize
                || s.audio_compress
                || s.audio_remove_vocals
                || s.audio_trim_silence
                || s.audio_highpass_hz > 0
                || s.audio_delay_ms != 0
                || s.audio_fade_in > 0.01
                || s.audio_fade_out > 0.01;
            let vol_body = div()
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .min_w_0()
                .child(self.compact_field(
                    AUDIO_GAIN,
                    self.text("音量增益 dB (-20 ~ +20)", "Volume gain dB (-20 ~ +20)"),
                    window,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(Space::CARD)
                        .child(
                            div()
                                .child(checkbox(
                                    "trial-audio-norm",
                                    self.text("EBU R128 响度归一化", "EBU R128 Loudness normalize"),
                                    s.audio_normalize,
                                    self.busy(),
                                    cx.listener(|this, checked: &bool, _, cx| {
                                        this.current_mut().audio_normalize = *checked;
                                        cx.notify();
                                    }),
                                    window,
                                    cx,
                                ))
                                .parameter_help(
                                    self.text("响度归一化", "Loudness normalization"),
                                    parameter_help::LOUDNORM,
                                    cx,
                                ),
                        )
                        .child(checkbox(
                            "trial-audio-trim-silence",
                            self.text("自动裁剪首尾静音", "Trim silence"),
                            s.audio_trim_silence,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().audio_trim_silence = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .child(checkbox(
                            "trial-audio-compress",
                            self.text("播客人声动态压缩", "Voice compressor"),
                            s.audio_compress,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().audio_compress = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .child(checkbox(
                            "trial-audio-remove-vocals",
                            self.text("消除人声留伴奏", "Remove vocals"),
                            s.audio_remove_vocals,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().audio_remove_vocals = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .when(audio_only, |el| {
                            el.child(checkbox(
                                "trial-audio-preserve-cover",
                                self.text("保留原音频内嵌封面", "Preserve embedded cover art"),
                                s.preserve_cover_art,
                                self.busy(),
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.current_mut().preserve_cover_art = *checked;
                                    cx.notify();
                                }),
                                window,
                                cx,
                            ))
                        }),
                )
                .children(
                    motion::collapse_progress(
                        "trial-audio-silence-db-collapse",
                        s.audio_trim_silence,
                        window,
                        cx,
                    )
                    .map(|(prog, alpha, measure)| {
                        motion::wrap_collapse(
                            s.audio_trim_silence,
                            prog,
                            alpha,
                            &measure,
                            px(8.),
                            self.kv_combo_number(
                                self.text("静音阈值", "Silence dB"),
                                "trial-audio-silence-db",
                                self.text("静音裁剪阈值 (dB)", "Silence trim threshold (dB)"),
                                silence_choices
                                    .iter()
                                    .map(|(_, l)| (*l).to_owned())
                                    .collect(),
                                silence_match,
                                AUDIO_SILENCE_DB,
                                "dB",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = silence_choices.get(idx) {
                                        this.current_mut().audio_silence_threshold_db = *v as f32;
                                    }
                                },
                            ),
                        )
                    }),
                )
                .child(
                    self.kv_combo_number(
                        self.text("高通低切", "Highpass"),
                        "trial-audio-highpass",
                        self.text(
                            "高通滤波频率 (去闷声/风噪)",
                            "Highpass filter frequency (Hz)",
                        ),
                        hpf_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        hpf_choices
                            .iter()
                            .position(|(v, _)| *v == s.audio_highpass_hz),
                        AUDIO_HIGHPASS,
                        "Hz",
                        window,
                        cx,
                        move |this, idx, _, _| {
                            if let Some((v, _)) = hpf_choices.get(idx) {
                                this.current_mut().audio_highpass_hz = *v;
                            }
                        },
                    ),
                )
                .child(self.kv_combo_number(
                    self.text("音频淡入", "Fade in"),
                    "trial-audio-fade-in",
                    self.text("音频首部淡入时长", "Audio fade-in duration"),
                    fade_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    fade_in_match,
                    AUDIO_FADE_IN,
                    "s",
                    window,
                    cx,
                    move |this, idx, _, _| {
                        if let Some((v, _)) = fade_choices.get(idx) {
                            this.current_mut().audio_fade_in = f64::from(*v) / 10.0;
                        }
                    },
                ))
                .child(self.kv_combo_number(
                    self.text("音频淡出", "Fade out"),
                    "trial-audio-fade-out",
                    self.text("音频尾部淡出时长", "Audio fade-out duration"),
                    fade_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                    fade_out_match,
                    AUDIO_FADE_OUT,
                    "s",
                    window,
                    cx,
                    move |this, idx, _, _| {
                        if let Some((v, _)) = fade_choices.get(idx) {
                            this.current_mut().audio_fade_out = f64::from(*v) / 10.0;
                        }
                    },
                ))
                .child(
                    self.kv_combo_number(
                        self.text("音频偏移", "A/V delay"),
                        "trial-audio-delay",
                        self.text("声画偏移校正 (ms)", "Audio sync offset (ms)"),
                        delay_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        delay_choices
                            .iter()
                            .position(|(v, _)| *v == s.audio_delay_ms),
                        AUDIO_DELAY_MS,
                        "ms",
                        window,
                        cx,
                        move |this, idx, _, _| {
                            if let Some((v, _)) = delay_choices.get(idx) {
                                this.current_mut().audio_delay_ms = *v;
                            }
                        },
                    ),
                );
            if audio_only {
                let mut vol_tags = Vec::new();
                if s.audio_gain_db.abs() > 0.05 {
                    vol_tags.push(format!("{:+.1}dB", s.audio_gain_db));
                }
                if s.audio_normalize {
                    vol_tags.push(self.text("响度均衡", "Loudnorm").into());
                }
                if s.audio_trim_silence {
                    vol_tags.push(self.text("去静音", "Trim sil").into());
                }
                if s.audio_compress {
                    vol_tags.push(self.text("人声压缩", "Comp").into());
                }
                if s.audio_remove_vocals {
                    vol_tags.push(self.text("去人声", "No vocals").into());
                }
                if s.audio_highpass_hz > 0 {
                    vol_tags.push(format!("{}Hz", s.audio_highpass_hz));
                }
                if s.audio_delay_ms != 0 {
                    vol_tags.push(format!("{:+}ms", s.audio_delay_ms));
                }
                let vol_summary = if vol_tags.is_empty() {
                    self.text("原声无处理", "Dry").into()
                } else {
                    vol_tags.join(" · ")
                };
                transcode_col = transcode_col.child(self.collapsible_param_card(
                    "sec-audio-enhance",
                    self.text("音量、响度与淡入淡出", "Volume, loudness & fades"),
                    vol_summary,
                    vol_modified,
                    vol_body,
                    window,
                    cx,
                ));
            } else {
                transcode_col = transcode_col.child(
                    self.param_card_resettable(
                        self.text("音量、响度与淡入淡出", "Volume, loudness & fades"),
                        vol_modified,
                        "trial-reset-card-vol",
                        |this, _, _| {
                            let cur = this.current_mut();
                            cur.audio_gain_db = 0.;
                            cur.audio_normalize = false;
                            cur.audio_compress = false;
                            cur.audio_remove_vocals = false;
                            cur.audio_trim_silence = false;
                            cur.audio_silence_threshold_db = -40.;
                            cur.audio_highpass_hz = 0;
                            cur.audio_delay_ms = 0;
                            cur.audio_fade_in = 0.;
                            cur.audio_fade_out = 0.;
                        },
                        cx,
                    )
                    .child(vol_body),
                );
            }
            if audio_only {
                sec = sec.child(transcode_col);
            } else {
                sec = sec.child(motion::wrap_collapse(
                    show_audio_transcode,
                    at_prog,
                    at_alpha,
                    &at_measure,
                    px(12.),
                    transcode_col,
                ));
            }
        }
        if !audio_only && s.format != Format::Gif {
            let has_ext_audio = !s.external_audio_path.trim().is_empty();
            let ext_audio_name = if has_ext_audio {
                std::path::Path::new(&s.external_audio_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| s.external_audio_path.clone())
            } else {
                self.text(
                    "未选择外挂音轨 (.mp3 / .wav / .m4a / .flac)",
                    "No external audio track selected",
                )
                .to_owned()
            };
            let mut ext_audio_card = self
                .param_card_resettable(
                    self.text(
                        "外挂音轨 (替换 / 混音)",
                        "External audio track (replace / mix)",
                    ),
                    has_ext_audio,
                    "trial-reset-ext-audio",
                    |this, _, _| {
                        let cur = this.current_mut();
                        cur.external_audio_path.clear();
                        cur.external_audio_mode = core::ExternalAudioMode::Replace;
                        cur.external_audio_volume_db = 0.0;
                        cur.external_audio_loop = true;
                    },
                    cx,
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::TIGHT)
                        .child(
                            ui_button::compact_action(
                                "trial-pick-ext-audio",
                                Treatment::Secondary,
                                cx,
                            )
                            .h(px(28.))
                            .caption()
                            .label(self.text("选择音轨", "Choose audio"))
                            .disabled(self.busy())
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.pick_aux_file(window, cx, |this, path, _, cx| {
                                        this.current_mut().external_audio_path =
                                            core::display_path(&path);
                                        cx.notify();
                                    });
                                },
                            )),
                        )
                        .when(has_ext_audio, |row| {
                            row.child(
                                ui_button::button("trial-clear-ext-audio")
                                    .ghost()
                                    .label(self.text("移除", "Clear"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.current_mut().external_audio_path.clear();
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .caption()
                                .text_ellipsis()
                                .text_color(if has_ext_audio {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(ext_audio_name),
                        ),
                );
            if let Some((prog, alpha, measure)) =
                motion::collapse_progress("trial-ext-audio-collapse", has_ext_audio, window, cx)
            {
                let vol_choices = [(-12i32, "-12dB"), (-6, "-6dB"), (0, "0dB"), (6, "+6dB")];
                let vol_int = s.external_audio_volume_db.round() as i32;
                let vol_match = (s.external_audio_volume_db - vol_int as f32)
                    .abs()
                    .lt(&0.05)
                    .then(|| vol_choices.iter().position(|(v, _)| *v == vol_int))
                    .flatten();
                let ext_controls = div()
                    .flex()
                    .flex_col()
                    .gap(Space::CONTROL)
                    .child(self.draggable_segments(
                        ("trial-ext-audio-mode", 2),
                        vec![
                            (
                                core::ExternalAudioMode::Replace,
                                ui_button::button("ext-aud-0")
                                    .label(self.text("替换原音轨", "Replace audio")),
                            ),
                            (
                                core::ExternalAudioMode::Mix,
                                ui_button::button("ext-aud-1")
                                    .label(self.text("与原声混音", "Mix with original")),
                            ),
                        ],
                        s.external_audio_mode,
                        window,
                        cx,
                        |this, mode, _, cx| {
                            this.current_mut().external_audio_mode = mode;
                            cx.notify();
                        },
                    ))
                    .child(self.kv_combo_number(
                        self.text("音轨音量", "Gain"),
                        "trial-ext-audio-vol",
                        self.text("外挂音轨音量 (dB)", "External audio volume (dB)"),
                        vol_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        vol_match,
                        EXT_AUDIO_VOL,
                        "dB",
                        window,
                        cx,
                        move |this, idx, _, _| {
                            if let Some((v, _)) = vol_choices.get(idx) {
                                this.current_mut().external_audio_volume_db = *v as f32;
                            }
                        },
                    ))
                    .child(checkbox(
                        "trial-ext-audio-loop",
                        self.text(
                            "音轨较短时自动循环铺满视频",
                            "Loop audio to match video duration",
                        ),
                        s.external_audio_loop,
                        self.busy(),
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.current_mut().external_audio_loop = *checked;
                            cx.notify();
                        }),
                        window,
                        cx,
                    ));
                ext_audio_card = ext_audio_card.child(motion::wrap_collapse(
                    has_ext_audio,
                    prog,
                    alpha,
                    &measure,
                    px(8.),
                    ext_controls,
                ));
            }
            sec = sec.child(ext_audio_card);
        }
        if !audio_only
            && matches!(
                s.format,
                Format::Mkv | Format::Mp4 | Format::Mov | Format::Webm
            )
        {
            let subs: Vec<(core::Subtitles, &'static str)> = if s.format == Format::Webm {
                vec![
                    (core::Subtitles::None, self.text("不保留", "None")),
                    (
                        core::Subtitles::BurnFirst,
                        self.text("烧录首条", "Burn 1st"),
                    ),
                ]
            } else {
                vec![
                    (core::Subtitles::None, self.text("不保留", "None")),
                    (
                        core::Subtitles::CopyFirst,
                        self.text("首条透传", "Copy 1st"),
                    ),
                    (core::Subtitles::CopyAll, self.text("全部透传", "Copy All")),
                    (
                        core::Subtitles::BurnFirst,
                        self.text("烧录首条", "Burn 1st"),
                    ),
                ]
            };
            let subs_cols = subs.len();
            let active_sub = if s.format == Format::Webm
                && matches!(
                    s.subtitles,
                    core::Subtitles::CopyFirst | core::Subtitles::CopyAll
                ) {
                core::Subtitles::None
            } else {
                s.subtitles
            };
            let has_ext_sub = !s.subtitle_burn_in.trim().is_empty();
            let ext_sub_name = if has_ext_sub {
                std::path::Path::new(&s.subtitle_burn_in)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| s.subtitle_burn_in.clone())
            } else {
                self.text(
                    "未选择外挂字幕 (.srt / .ass / .vtt)",
                    "No external subtitle selected",
                )
                .to_owned()
            };
            let font_sizes = [
                (0u32, self.text("自动", "Auto")),
                (18, "18px"),
                (22, "22px"),
                (28, "28px"),
                (36, "36px"),
            ];
            let margin_vs = [
                (0u32, self.text("自动", "Auto")),
                (16, "16px"),
                (28, "28px"),
                (48, "48px"),
            ];
            let sub_idx = subs.iter().position(|(v, _)| *v == active_sub).unwrap_or(0);
            let sub_values: Vec<_> = subs.iter().map(|(v, _)| *v).collect();
            let _ = subs_cols;
            sec = sec
                .child(
                    self.param_card_resettable(
                        self.text(
                            "内嵌字幕（透传 / 硬烧录）",
                            "Embedded subtitles (copy / burn)",
                        ),
                        s.subtitles != core::Subtitles::None,
                        "trial-reset-card-subs",
                        |this, _, _| {
                            this.current_mut().subtitles = core::Subtitles::None;
                        },
                        cx,
                    )
                    .child(self.kv_row_help(
                        self.text("字幕处理", "Subtitles"),
                        self.text("内嵌字幕", "Embedded subtitles"),
                        parameter_help::SUBTITLES,
                        self.dropdown(
                            "trial-subtitles",
                            self.text("内嵌字幕", "Embedded subtitles"),
                            subs.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            sub_idx,
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some(v) = sub_values.get(idx) {
                                    this.current_mut().subtitles = *v;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    )),
                )
                .child({
                    let mut burn_card = self
                        .param_card_resettable(
                            self.text("外挂硬字幕烧录", "External hardsub burn-in"),
                            has_ext_sub,
                            "trial-reset-ext-sub",
                            |this, _, _| {
                                let cur = this.current_mut();
                                cur.subtitle_burn_in.clear();
                                cur.subtitle_font_size = 0;
                                cur.subtitle_margin_v = 0;
                            },
                            cx,
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::TIGHT)
                                .child(
                                    ui_button::compact_action(
                                        "trial-pick-subtitle",
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .h(px(28.))
                                    .caption()
                                    .label(self.text("选择字幕文件", "Choose subtitle"))
                                    .disabled(self.busy() || s.stream_copy)
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.pick_aux_file(window, cx, |this, path, _, cx| {
                                                this.current_mut().subtitle_burn_in =
                                                    core::display_path(&path);
                                                cx.notify();
                                            });
                                        },
                                    )),
                                )
                                .when(has_ext_sub, |row| {
                                    row.child(
                                        ui_button::button("trial-clear-subtitle")
                                            .ghost()
                                            .label(self.text("移除", "Clear"))
                                            .disabled(self.busy())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let cur = this.current_mut();
                                                cur.subtitle_burn_in.clear();
                                                cur.subtitle_font_size = 0;
                                                cur.subtitle_margin_v = 0;
                                                this.load_editor(window, cx);
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .caption()
                                        .text_ellipsis()
                                        .text_color(if has_ext_sub {
                                            cx.theme().foreground
                                        } else {
                                            cx.theme().muted_foreground
                                        })
                                        .child(ext_sub_name),
                                ),
                        );
                    if let Some((progress, alpha, measure)) =
                        motion::collapse_progress("trial-sub-fs-collapse", has_ext_sub, window, cx)
                    {
                        let sub_controls = div()
                            .flex()
                            .flex_col()
                            .gap(Space::CONTROL)
                            .child(self.kv_combo_number(
                                self.text("烧录字号", "Font size"),
                                "trial-sub-font-size",
                                self.text("烧录字号 (px)", "Subtitle font size (px)"),
                                font_sizes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                font_sizes
                                    .iter()
                                    .position(|(v, _)| *v == s.subtitle_font_size),
                                SUB_FONT_SIZE,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = font_sizes.get(idx) {
                                        this.current_mut().subtitle_font_size = *v;
                                    }
                                },
                            ))
                            .child(self.kv_combo_number(
                                self.text("底部边距", "Bottom pad"),
                                "trial-sub-margin-v",
                                self.text("字幕底部边距 (px)", "Subtitle bottom margin (px)"),
                                margin_vs.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                margin_vs
                                    .iter()
                                    .position(|(v, _)| *v == s.subtitle_margin_v),
                                SUB_MARGIN_V,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((v, _)) = margin_vs.get(idx) {
                                        this.current_mut().subtitle_margin_v = *v;
                                    }
                                },
                            ));
                        burn_card = burn_card.child(motion::wrap_collapse(
                            has_ext_sub,
                            progress,
                            alpha,
                            &measure,
                            px(8.),
                            sub_controls,
                        ));
                    }
                    burn_card
                })
                .child({
                    let has_embed = !s.subtitle_embed_path.trim().is_empty();
                    let embed_name = if has_embed {
                        std::path::Path::new(&s.subtitle_embed_path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| s.subtitle_embed_path.clone())
                    } else {
                        self.text(
                            "未选择软封装字幕 (.srt / .ass / .vtt)",
                            "No soft subtitle file selected",
                        )
                        .to_owned()
                    };
                    let mut embed_card = self
                        .param_card_resettable(
                            self.text("外挂软字幕封装 (MKV)", "Soft subtitle embed (MKV)"),
                            has_embed,
                            "trial-reset-embed-sub",
                            |this, _, _| {
                                this.current_mut().subtitle_embed_path.clear();
                            },
                            cx,
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::TIGHT)
                                .child(
                                    ui_button::compact_action(
                                        "trial-pick-embed-subtitle",
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .h(px(28.))
                                    .caption()
                                    .label(self.text("选择软字幕", "Choose soft sub"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_aux_file(window, cx, |this, path, _, cx| {
                                            let cur = this.current_mut();
                                            cur.subtitle_embed_path =
                                                core::display_path(&path);
                                            cx.notify();
                                        });
                                    })),
                                )
                                .when(has_embed, |row| {
                                    row.child(
                                        ui_button::button("trial-clear-embed-subtitle")
                                            .ghost()
                                            .label(self.text("移除", "Clear"))
                                            .disabled(self.busy())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.current_mut().subtitle_embed_path.clear();
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .caption()
                                        .text_ellipsis()
                                        .text_color(if has_embed {
                                            cx.theme().foreground
                                        } else {
                                            cx.theme().muted_foreground
                                        })
                                        .child(embed_name),
                                ),
                        );
                    if s.format != Format::Mkv {
                        embed_card = embed_card.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div().flex_1().min_w_0().child(self.inline_preflight_hint(
                                        has_embed,
                                        self.text(
                                            "软封装外挂字幕需要 MKV 容器（MP4 请用上方硬烧录）",
                                            "Soft subtitle embedding requires MKV (use hardsub for MP4)",
                                        ),
                                        cx,
                                    )),
                                )
                                .child(
                                    ui_button::compact_action(
                                        "trial-switch-mkv-for-sub",
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .h(px(24.))
                                    .px(px(7.))
                                    .caption()
                                    .label(self.text("切到 MKV", "Use MKV"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.change_format(Format::Mkv, window, cx);
                                        this.apply_editor(cx);
                                        cx.notify();
                                    })),
                                ),
                        );
                    }
                    embed_card
                });
        }
        sec
    }

    fn pdf_section(&self, s: &Settings, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = &s.pdf;
        let mut sec = div().flex().flex_col().gap(Space::CARD).min_w_0();

        // 1. Clean Key-Value dropdown for all 9 PDF actions (replaces the bulky 3x3 segment grid)
        let all_actions = [
            (
                core::PdfAction::Compress,
                self.text("压缩瘦身 · 减小文件体积", "Compress · Reduce file size"),
                self.text("压缩瘦身", "Compress"),
            ),
            (
                core::PdfAction::Merge,
                self.text("合并 PDF · 多文件合成一份", "Merge PDF · Combine files"),
                self.text("合并 PDF", "Merge PDF"),
            ),
            (
                core::PdfAction::Split,
                self.text("拆分提取 · 按页码范围导出", "Split · Extract page ranges"),
                self.text("拆分提取", "Split & extract"),
            ),
            (
                core::PdfAction::ToImages,
                self.text("PDF 转图 · 逐页渲染图片", "PDF to images · Render pages"),
                self.text("PDF 转图", "To images"),
            ),
            (
                core::PdfAction::FromImages,
                self.text("图转 PDF · 多图排版成册", "Images to PDF · Assemble pages"),
                self.text("图转 PDF", "Images → PDF"),
            ),
            (
                core::PdfAction::ExtractImages,
                self.text(
                    "提取图片 · 导出内嵌原图",
                    "Extract images · Export embedded",
                ),
                self.text("提取图片", "Extract images"),
            ),
            (
                core::PdfAction::Rotate,
                self.text(
                    "旋转页面 · 90° / 180° / 270°",
                    "Rotate pages · 90° / 180° / 270°",
                ),
                self.text("旋转页面", "Rotate pages"),
            ),
            (
                core::PdfAction::DeletePages,
                self.text("删除页面 · 移除指定页码", "Delete pages · Remove pages"),
                self.text("删除页面", "Delete pages"),
            ),
            (
                core::PdfAction::Watermark,
                self.text(
                    "水印页码 · 叠加文字与页码",
                    "Watermark · Text & page numbers",
                ),
                self.text("水印页码", "Watermark"),
            ),
        ];
        let act_idx = all_actions
            .iter()
            .position(|(a, _, _)| *a == p.action)
            .unwrap_or(0);

        let mut action_card = self.param_card(self.text("PDF 处理方式", "PDF action"), cx);
        action_card = action_card.child(
            self.kv_row(
                self.text("处理方式", "Action"),
                self.dropdown_inner(
                    "pdf-action-grid",
                    self.text("PDF 处理方式", "PDF action"),
                    all_actions
                        .iter()
                        .map(|(_, l, _)| (*l).to_owned())
                        .collect(),
                    Some(all_actions[act_idx].2.to_owned()),
                    act_idx,
                    self.busy(),
                    window,
                    cx,
                    move |this, idx, window, cx| {
                        if let Some((act, _, _)) = all_actions.get(idx) {
                            this.current_mut().pdf.action = *act;
                            this.load_editor(window, cx);
                            cx.notify();
                        }
                    },
                ),
                cx,
            ),
        );
        sec = sec.child(action_card);

        // 2. Context-specific focused settings card (only show parameters relevant to active action)
        let mut opts_card = self.param_card(
            match p.action {
                core::PdfAction::Compress => self.text("压缩选项", "Compression"),
                core::PdfAction::Merge => self.text("合并说明", "Merge options"),
                core::PdfAction::Split => self.text("拆分与页码提取", "Split & extract"),
                core::PdfAction::ToImages => self.text("导出图片设置", "Render to images"),
                core::PdfAction::FromImages => self.text("排版与画质", "Page layout & quality"),
                core::PdfAction::Rotate => self.text("页面旋转", "Rotate pages"),
                core::PdfAction::DeletePages => self.text("删除指定页面", "Delete pages"),
                core::PdfAction::ExtractImages => self.text("导出内嵌图片", "Extract images"),
                core::PdfAction::Watermark => {
                    self.text("文字水印与页码", "Watermark & page numbers")
                }
            },
            cx,
        );

        match p.action {
            core::PdfAction::Compress => {
                let levels = [
                    (
                        core::libff::PdfCompressionLevel::Lossless,
                        self.text("无损结构", "Lossless"),
                    ),
                    (
                        core::libff::PdfCompressionLevel::Balanced,
                        self.text("均衡瘦身", "Balanced"),
                    ),
                    (
                        core::libff::PdfCompressionLevel::Strong,
                        self.text("强力压缩", "Strong"),
                    ),
                ];
                let lvl_idx = levels
                    .iter()
                    .position(|(v, _)| *v == p.compression)
                    .unwrap_or(1);
                opts_card = opts_card.child(self.kv_row(
                    self.text("压缩档位", "Level"),
                    self.dropdown(
                        "pdf-comp-level",
                        self.text("压缩档位", "Compression level"),
                        levels.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        lvl_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, window, cx| {
                            if let Some((lvl, _)) = levels.get(idx) {
                                let pdf = &mut this.current_mut().pdf;
                                pdf.compression = *lvl;
                                pdf.jpeg_quality = match lvl {
                                    core::libff::PdfCompressionLevel::Lossless => 90,
                                    core::libff::PdfCompressionLevel::Balanced => 78,
                                    core::libff::PdfCompressionLevel::Strong => 58,
                                };
                                this.load_editor(window, cx);
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                ));
                let show_pdf_q = p.compression != core::libff::PdfCompressionLevel::Lossless;
                if let Some((prog, alpha, measure)) =
                    motion::collapse_progress("pdf-compress-quality", show_pdf_q, window, cx)
                {
                    opts_card = opts_card.child(motion::wrap_collapse(
                        show_pdf_q,
                        prog,
                        alpha,
                        &measure,
                        px(8.),
                        self.compact_field(
                            PDF_QUALITY,
                            self.text(
                                "内嵌图 JPEG 质量 (10–100)",
                                "Embedded JPEG quality (10–100)",
                            ),
                            window,
                            cx,
                        ),
                    ));
                }
            }
            core::PdfAction::Merge => {
                let checked_count = self
                    .rows
                    .iter()
                    .filter(|r| r.mode == Mode::Pdf && r.included)
                    .count();
                opts_card = opts_card.child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(if self.english {
                            format!(
                                "Combines {checked_count} checked PDF/image file(s) in queue order into one PDF. Add 2+ files and click Start."
                            )
                        } else {
                            format!(
                                "按右侧队列顺序将已勾选的 {checked_count} 个 PDF / 图片无缝合并为一份 PDF。导入 2 个及以上文件后直接点击「开始处理」。"
                            )
                        }),
                );
            }
            core::PdfAction::Split => {
                opts_card = opts_card
                    .child(self.compact_field(
                        PDF_PAGES,
                        self.text(
                            "提取页码范围（如 1-3, 5；留空则按下方每份页数拆分）",
                            "Page range (e.g. 1-3, 5; blank to split every N pages)",
                        ),
                        window,
                        cx,
                    ))
                    .child(self.compact_field(
                        PDF_PAGES_PER_FILE,
                        self.text(
                            "留空时每份页数 (默认 1 = 逐页)",
                            "Pages per file when range blank",
                        ),
                        window,
                        cx,
                    ));
            }
            core::PdfAction::ToImages => {
                let fmts = [
                    (core::libff::PdfImageFormat::Png, "PNG"),
                    (core::libff::PdfImageFormat::Jpeg, "JPG"),
                    (core::libff::PdfImageFormat::Webp, "WEBP"),
                ];
                let dpi_presets: &[(u32, &'static str)] = &[
                    (96, "96 DPI"),
                    (150, "150 DPI"),
                    (200, "200 DPI"),
                    (300, "300 DPI"),
                ];
                let ifmt_idx = fmts
                    .iter()
                    .position(|(v, _)| *v == p.image_format)
                    .unwrap_or(0);
                opts_card = opts_card
                    .child(self.kv_row(
                        self.text("图片格式", "Format"),
                        self.dropdown(
                            "pdf-img-fmt",
                            self.text("导出图片格式", "Export image format"),
                            fmts.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            ifmt_idx,
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((fmt, _)) = fmts.get(idx) {
                                    this.current_mut().pdf.image_format = *fmt;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ))
                    .child(self.quick_chips(
                        "pdf-dpi-chips",
                        dpi_presets,
                        p.dpi,
                        cx,
                        |this, dpi, window, cx| {
                            this.current_mut().pdf.dpi = dpi;
                            this.load_editor(window, cx);
                        },
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(Space::CONTROL)
                            .child(self.compact_field(
                                PDF_DPI,
                                self.text("渲染 DPI (36–600)", "Render DPI (36–600)"),
                                window,
                                cx,
                            ))
                            .child(self.compact_field(
                                PDF_PAGES,
                                self.text("页码（空=全部）", "Pages (blank=all)"),
                                window,
                                cx,
                            )),
                    );
                let show_pdf_q = p.image_format != core::libff::PdfImageFormat::Png;
                if let Some((prog, alpha, measure)) =
                    motion::collapse_progress("pdf-toimg-quality", show_pdf_q, window, cx)
                {
                    opts_card = opts_card.child(motion::wrap_collapse(
                        show_pdf_q,
                        prog,
                        alpha,
                        &measure,
                        px(8.),
                        self.compact_field(
                            PDF_QUALITY,
                            self.text("图片质量 (10–100)", "Image quality (10–100)"),
                            window,
                            cx,
                        ),
                    ));
                }
            }
            core::PdfAction::FromImages => {
                let sizes = [
                    (
                        core::libff::PdfPageSize::FitImage,
                        self.text("自适应图片", "Fit image"),
                    ),
                    (core::libff::PdfPageSize::A4, "A4"),
                    (core::libff::PdfPageSize::Letter, "Letter"),
                ];
                let oris = [
                    (
                        core::libff::PdfOrientation::Auto,
                        self.text("自动方向", "Auto"),
                    ),
                    (
                        core::libff::PdfOrientation::Portrait,
                        self.text("纵向", "Portrait"),
                    ),
                    (
                        core::libff::PdfOrientation::Landscape,
                        self.text("横向", "Landscape"),
                    ),
                ];
                let sz_idx = sizes
                    .iter()
                    .position(|(v, _)| *v == p.page_size)
                    .unwrap_or(0);
                let ori_idx = oris
                    .iter()
                    .position(|(v, _)| *v == p.orientation)
                    .unwrap_or(0);
                opts_card = opts_card
                    .child(self.kv_row(
                        self.text("纸张尺寸", "Page size"),
                        self.dropdown(
                            "pdf-page-size",
                            self.text("纸张尺寸", "Page size"),
                            sizes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            sz_idx,
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((sz, _)) = sizes.get(idx) {
                                    this.current_mut().pdf.page_size = *sz;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ))
                    .child(self.kv_row(
                        self.text("页面方向", "Orientation"),
                        self.dropdown(
                            "pdf-ori",
                            self.text("页面方向", "Orientation"),
                            oris.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            ori_idx,
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((ori, _)) = oris.get(idx) {
                                    this.current_mut().pdf.orientation = *ori;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(Space::CONTROL)
                            .child(self.compact_field(
                                PDF_MARGIN,
                                self.text("页边距 pt (0–200)", "Margin pt (0–200)"),
                                window,
                                cx,
                            ))
                            .child(self.compact_field(
                                PDF_QUALITY,
                                self.text("JPEG 质量 (10–100)", "JPEG quality"),
                                window,
                                cx,
                            )),
                    );
            }
            core::PdfAction::Rotate => {
                let rots = [
                    (core::libff::PdfRotation::Deg90, "90° 顺时针"),
                    (core::libff::PdfRotation::Deg180, "180°"),
                    (core::libff::PdfRotation::Deg270, "270° 逆时针"),
                ];
                let rots_en = [
                    (core::libff::PdfRotation::Deg90, "90° CW"),
                    (core::libff::PdfRotation::Deg180, "180°"),
                    (core::libff::PdfRotation::Deg270, "270° CCW"),
                ];
                let choices = if self.english { rots_en } else { rots };
                let rot_idx = choices
                    .iter()
                    .position(|(v, _)| *v == p.rotation)
                    .unwrap_or(0);
                opts_card = opts_card
                    .child(self.kv_row(
                        self.text("旋转方向", "Rotation"),
                        self.dropdown(
                            "pdf-rot",
                            self.text("旋转方向", "Page rotation"),
                            choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            rot_idx,
                            self.busy(),
                            window,
                            cx,
                            move |this, idx, _, cx| {
                                if let Some((r, _)) = choices.get(idx) {
                                    this.current_mut().pdf.rotation = *r;
                                    cx.notify();
                                }
                            },
                        ),
                        cx,
                    ))
                    .child(self.compact_field(
                        PDF_PAGES,
                        self.text(
                            "目标页码（空=全部页面，如 1-3, 5）",
                            "Target pages (blank=all)",
                        ),
                        window,
                        cx,
                    ));
            }
            core::PdfAction::DeletePages => {
                opts_card = opts_card.child(self.compact_field(
                    PDF_PAGES,
                    self.text(
                        "要删除的页码（如 2, 4-6, last）",
                        "Pages to delete (e.g. 2, 4-6)",
                    ),
                    window,
                    cx,
                ));
            }
            core::PdfAction::ExtractImages => {
                let fmts = [
                    (core::libff::PdfImageFormat::Png, "PNG"),
                    (core::libff::PdfImageFormat::Jpeg, "JPG"),
                    (core::libff::PdfImageFormat::Webp, "WEBP"),
                ];
                let efmt_idx = fmts
                    .iter()
                    .position(|(v, _)| *v == p.image_format)
                    .unwrap_or(0);
                opts_card = opts_card.child(self.kv_row(
                    self.text("导出格式", "Format"),
                    self.dropdown(
                        "pdf-ext-fmt",
                        self.text("导出图片格式", "Export image format"),
                        fmts.iter().map(|(_, l)| (*l).to_owned()).collect(),
                        efmt_idx,
                        self.busy(),
                        window,
                        cx,
                        move |this, idx, _, cx| {
                            if let Some((fmt, _)) = fmts.get(idx) {
                                this.current_mut().pdf.image_format = *fmt;
                                cx.notify();
                            }
                        },
                    ),
                    cx,
                ));
                let show_pdf_q = p.image_format != core::libff::PdfImageFormat::Png;
                if let Some((prog, alpha, measure)) =
                    motion::collapse_progress("pdf-extimg-quality", show_pdf_q, window, cx)
                {
                    opts_card = opts_card.child(motion::wrap_collapse(
                        show_pdf_q,
                        prog,
                        alpha,
                        &measure,
                        px(8.),
                        self.compact_field(
                            PDF_QUALITY,
                            self.text("图片质量 (10–100)", "Image quality (10–100)"),
                            window,
                            cx,
                        ),
                    ));
                }
            }
            core::PdfAction::Watermark => {
                opts_card = opts_card
                    .child(self.compact_field(
                        PDF_WATERMARK,
                        self.text(
                            "斜排文字水印（ASCII 英文/数字）",
                            "Diagonal text watermark (ASCII)",
                        ),
                        window,
                        cx,
                    ))
                    .child(checkbox(
                        "trial-pdf-page-nums",
                        self.text("在底部添加页码（1 / N）", "Add bottom page numbers (1 / N)"),
                        p.page_numbers,
                        self.busy(),
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.current_mut().pdf.page_numbers = *checked;
                            this.apply_editor(cx);
                            cx.notify();
                        }),
                        window,
                        cx,
                    ))
                    .child(self.compact_field(
                        PDF_PAGES,
                        self.text("应用页码（空=全部页面）", "Pages (blank=all)"),
                        window,
                        cx,
                    ));
            }
        }
        sec = sec.child(opts_card);

        // 3. Collapsed advanced options card (privacy metadata strip & image max dim)
        let adv_modified = s.clear_metadata || p.max_image_dim > 0;
        let adv_summary = if s.clear_metadata && p.max_image_dim > 0 {
            format!(
                "{} · ≤{}px",
                self.text("清元数据", "Strip meta"),
                p.max_image_dim
            )
        } else if s.clear_metadata {
            self.text("清除元数据", "Strip metadata").into()
        } else if p.max_image_dim > 0 {
            format!("≤{}px", p.max_image_dim)
        } else {
            self.text("默认", "Default").into()
        };
        let mut adv_body = div().flex().flex_col().gap(Space::CONTROL).min_w_0();
        if p.action == core::PdfAction::Compress
            && p.compression != core::libff::PdfCompressionLevel::Lossless
        {
            adv_body = adv_body.child(self.compact_field(
                PDF_MAX_DIM,
                self.text(
                    "内嵌大图最大边长 px（0=按档位自动）",
                    "Max embedded image px (0=auto)",
                ),
                window,
                cx,
            ));
        }
        adv_body = adv_body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(Space::TIGHT)
                .child(checkbox(
                    "trial-pdf-clear-meta",
                    self.text(
                        "清除文档作者/标题等元数据",
                        "Strip PDF author/title metadata",
                    ),
                    s.clear_metadata,
                    self.busy(),
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.current_mut().clear_metadata = *checked;
                        this.apply_editor(cx);
                        cx.notify();
                    }),
                    window,
                    cx,
                ))
                .when_some(self.selected, |el, sel_id| {
                    el.child(
                        ui_button::compact_action(
                            "trial-pdf-open-meta-inspector",
                            Treatment::Secondary,
                            cx,
                        )
                        .caption()
                        .label(self.text("查看/脱敏", "Inspect"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_details_on_tab(sel_id, DetailTab::Metadata, window, cx);
                            },
                        )),
                    )
                }),
        );
        sec = sec.child(self.collapsible_param_card(
            "sec-pdf-advanced",
            self.text("更多选项", "More options"),
            adv_summary,
            adv_modified,
            adv_body,
            window,
            cx,
        ));
        sec
    }

    /// Subtle localized directional glide (`±6px` + `0.85..1.0` opacity, 165ms) applied ONLY
    /// to mode-specific content slots so panel frames, headers, output settings, console, and
    /// footer stay completely solid with zero full-screen refresh flicker.
    fn mode_content_motion(&self, window: &mut Window, cx: &mut App) -> (Pixels, f32) {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.mode_started)
            .as_secs_f32();
        let dur = if cx.reduce_motion() { 0.120 } else { 0.165 };
        let t = motion::ease_enter((elapsed / dur).clamp(0.0, 1.0));
        if t < 1.0 {
            window.request_animation_frame();
        }
        let slide_y = if cx.reduce_motion() {
            px(0.)
        } else {
            px(6.0 * f32::from(self.mode_direction) * (1.0 - t))
        };
        let opacity = if cx.reduce_motion() {
            0.92 + 0.08 * t
        } else {
            0.85 + 0.15 * t
        };
        (slide_y, opacity)
    }

    fn parameter_inspector_header(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let s = self.current().clone();
        let show_media_tabs =
            self.mode == Mode::Media && !s.format.audio_only() && s.format != Format::Gif;
        let active_tab = if show_media_tabs {
            self.param_tab
        } else {
            ParamTab::General
        };

        let mods = self.modified_params(&s);
        let tab_has_mods = |tab: ParamTab| mods.iter().any(|m| m.tab == tab);

        let dark = cx.theme().mode.is_dark();
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .flex_none()
            .gap(Space::CONTROL)
            .w_full()
            .id("trial-parameters-header")
            .role(Role::Group)
            .accessibility_id("trial.parameters-header")
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .min_w_0()
                            .child(
                                div()
                                    .body_text()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.text("处理参数", "Parameters")),
                            )
                            .when(!mods.is_empty(), |el| {
                                el.child(
                                    div()
                                        .caption()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.22
                                        } else {
                                            0.13
                                        }))
                                        .text_color(primary_fg)
                                        .child(if self.english {
                                            format!("{} custom", mods.len())
                                        } else {
                                            format!("已改 {} 项", mods.len())
                                        }),
                                )
                            }),
                    )
                    .child(
                        ui_button::button("trial-reset-params")
                            .ghost()
                            .h(px(24.))
                            .px(Space::TIGHT)
                            .caption()
                            .label(self.text("重置默认", "Reset"))
                            .tooltip(self.text(
                                "重置当前作用域参数为默认值",
                                "Reset current scope parameters to defaults",
                            ))
                            .disabled(self.busy())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reset_current_settings(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(Space::TIGHT)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.preset_control(window, cx)),
                    )
                    .child(
                        ui_button::compact_action("trial-manage-presets", Treatment::Secondary, cx)
                            .h(px(30.))
                            .caption()
                            .label(self.text("预设管理", "Presets"))
                            .tooltip(self.text(
                                "保存、重命名或管理自定义预设",
                                "Save, rename, or manage custom presets",
                            ))
                            .disabled(self.busy())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_preset_manager(window, cx)
                            })),
                    ),
            )
            .child({
                let q = self.param_search.read(cx).value().to_string();
                let matches = self.param_search_matches(&q);
                let has_q = !q.trim().is_empty();
                let mut search_wrap =
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(input_field(
                            &self.param_search,
                            "trial-param-search",
                            Input::new(&self.param_search)
                                .id("trial-param-search")
                                .accessibility_id("trial.param-search")
                                .cleanable(true)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .size(px(13.))
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            true,
                            window,
                            cx,
                        ));
                if has_q {
                    let mut list = div()
                        .w_full()
                        .p(px(4.))
                        .rounded(Radius::CONTROL)
                        .bg(Surface::Sheet.background(cx))
                        .border_1()
                        .border_color(cx.theme().border)
                        .flex()
                        .flex_col()
                        .gap(px(2.));
                    if matches.is_empty() {
                        list = list.child(
                            div()
                                .px(px(6.))
                                .py(px(4.))
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text(
                                    "当前模式无匹配参数",
                                    "No matching parameter in this mode",
                                )),
                        );
                    } else {
                        for (mi, entry) in matches.into_iter().enumerate() {
                            let label = if self.english {
                                entry.label_en
                            } else {
                                entry.label_zh
                            };
                            let tab_tag = match entry.tab {
                                ParamTab::General => self.text("常用", "Main"),
                                ParamTab::Picture => self.text("画面", "Pic"),
                                ParamTab::Filters => self.text("滤镜", "Flt"),
                                ParamTab::Video => self.text("编码", "Vid"),
                                ParamTab::Audio => self.text("音字", "Aud"),
                            };
                            list = list.child(
                                ui_button::button(("trial-param-hit", mi))
                                    .ghost()
                                    .w_full()
                                    .h(px(26.))
                                    .px(px(7.))
                                    .rounded(px(5.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.jump_to_param_search_entry(entry, window, cx);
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
                                                    .caption()
                                                    .text_color(cx.theme().foreground)
                                                    .truncate()
                                                    .child(label),
                                            )
                                            .child(
                                                div()
                                                    .text_size(scaled_px(10.))
                                                    .px(px(5.))
                                                    .py(px(1.))
                                                    .rounded(px(4.))
                                                    .bg(cx.theme().primary.opacity(if dark {
                                                        0.18
                                                    } else {
                                                        0.10
                                                    }))
                                                    .text_color(primary_fg)
                                                    .flex_none()
                                                    .child(tab_tag),
                                            ),
                                    ),
                            );
                        }
                    }
                    search_wrap = search_wrap.child(list);
                }
                search_wrap
            })
            .when(show_media_tabs, |el| {
                let items = vec![
                    (
                        ParamTab::General,
                        "ptab-general",
                        self.text("常用", "Main"),
                        tab_has_mods(ParamTab::General),
                        None,
                    ),
                    (
                        ParamTab::Picture,
                        "ptab-picture",
                        self.text("画面", "Pic"),
                        tab_has_mods(ParamTab::Picture),
                        None,
                    ),
                    (
                        ParamTab::Filters,
                        "ptab-filters",
                        self.text("滤镜", "Flt"),
                        tab_has_mods(ParamTab::Filters),
                        None,
                    ),
                    (
                        ParamTab::Video,
                        "ptab-video",
                        self.text("编码", "Vid"),
                        tab_has_mods(ParamTab::Video),
                        None,
                    ),
                    (
                        ParamTab::Audio,
                        "ptab-audio",
                        self.text("音字", "Aud"),
                        tab_has_mods(ParamTab::Audio),
                        None,
                    ),
                ];
                el.child(self.underline_tabs(
                    "trial-param-tabs",
                    items,
                    active_tab,
                    window,
                    cx,
                    |this, tab, _, cx| {
                        this.param_tab = tab;
                        cx.notify();
                    },
                ))
            })
    }

    fn parameter_inspector_body(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let s = self.current().clone();
        let show_media_tabs =
            self.mode == Mode::Media && !s.format.audio_only() && s.format != Format::Gif;
        let active_tab = if show_media_tabs {
            self.param_tab
        } else {
            ParamTab::General
        };
        let mods = self.modified_params(&s);

        let tab_index = match active_tab {
            ParamTab::General => 0usize,
            ParamTab::Picture => 1,
            ParamTab::Filters => 2,
            ParamTab::Video => 3,
            ParamTab::Audio => 4,
        };
        let tab_state = window.use_keyed_state("trial-param-tab-motion", cx, |_, cx| {
            (
                Cell::new(self.mode),
                Cell::new(tab_index),
                Cell::new(0i8),
                Cell::new(cx.background_executor().now() - Duration::from_secs(1)),
            )
        });
        let (last_mode, last_tab, tab_dir, tab_started) = tab_state.read(cx);
        let now = cx.background_executor().now();
        if last_mode.get() != self.mode {
            // Sync silently on mode change so tab slide never stacks on top of mode transition.
            last_mode.set(self.mode);
            last_tab.set(tab_index);
            tab_dir.set(0);
            tab_started.set(now - Duration::from_secs(1));
        } else if last_tab.get() != tab_index {
            let dir = if tab_index > last_tab.get() { 1 } else { -1 };
            last_tab.set(tab_index);
            tab_dir.set(dir);
            tab_started.set(now);
        }
        let tab_elapsed = now
            .saturating_duration_since(tab_started.get())
            .as_secs_f32();
        let tab_dur = if cx.reduce_motion() { 0.130 } else { 0.180 };
        let tab_t = (tab_elapsed / tab_dur).clamp(0., 1.);
        if tab_t < 1. {
            window.request_animation_frame();
        }
        let tab_eased = motion::ease_decelerate(tab_t);
        let tab_shift = if cx.reduce_motion() {
            px(0.)
        } else {
            px(7. * f32::from(tab_dir.get()) * (1. - tab_eased))
        };
        let tab_opacity = 0.85 + 0.15 * tab_eased;
        let (mode_slide_y, mode_opacity) = self.mode_content_motion(window, cx);

        let modified_strip = self.modified_summary_strip(&mods, show_media_tabs, window, cx);
        let mut panel = div()
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(Space::CARD)
            .left(tab_shift)
            .top(mode_slide_y)
            .opacity(tab_opacity * mode_opacity);

        if active_tab == ParamTab::General {
            if self.mode == Mode::Pdf {
                panel = panel.child(self.pdf_section(&s, window, cx));
            } else {
                let mut format_card = self.param_card(self.text("输出格式", "Output format"), cx);
                let fmt_help = parameter_help::format_help(s.format);
                match self.mode {
                    Mode::Pdf => {}
                    Mode::Image => {
                        format_card = format_card.child(self.kv_row_help(
                            self.text("目标格式", "Format"),
                            s.format.extension(),
                            fmt_help,
                            self.image_format_control(window, cx),
                            cx,
                        ));
                    }
                    Mode::Audio => {
                        format_card = format_card.child(self.kv_row_help(
                            self.text("目标格式", "Format"),
                            s.format.extension(),
                            fmt_help,
                            self.audio_format_control(window, cx),
                            cx,
                        ));
                    }
                    Mode::Media => {
                        format_card = format_card.child(self.kv_row_help(
                            self.text("目标格式", "Format"),
                            s.format.extension(),
                            fmt_help,
                            self.media_format_control(window, cx),
                            cx,
                        ));
                    }
                }
                panel = panel.child(format_card);

                if self.mode == Mode::Image && s.format.is_icon_pack() {
                    let is_icns = s.format == Format::Icns;
                    let mut icon_card = self.param_card(
                        if is_icns {
                            self.text("Apple ICNS 图标集选项", "Apple ICNS iconset options")
                        } else {
                            self.text("Windows ICO 图标集选项", "Windows ICO icon options")
                        },
                        cx,
                    );
                    let size_presets: Vec<(usize, &'static str, Vec<u32>)> = if is_icns {
                        vec![
                            (
                                0,
                                self.text("全套 16–1024", "Full 16–1024"),
                                vec![16, 32, 64, 128, 256, 512, 1024],
                            ),
                            (
                                1,
                                self.text("标准 16–512", "Std 16–512"),
                                vec![16, 32, 64, 128, 256, 512],
                            ),
                            (
                                2,
                                self.text("高清 128–1024", "HD 128–1024"),
                                vec![128, 256, 512, 1024],
                            ),
                        ]
                    } else {
                        vec![
                            (
                                0,
                                self.text("全套 16–256", "Full 16–256"),
                                vec![16, 24, 32, 48, 64, 128, 256],
                            ),
                            (1, self.text("精简 16–48", "Compact"), vec![16, 32, 48, 256]),
                            (2, self.text("高清 64–256", "HD 64–256"), vec![64, 128, 256]),
                        ]
                    };
                    let matched_size_idx = if s.icon.sizes.is_empty() {
                        Some(0)
                    } else {
                        size_presets
                            .iter()
                            .position(|(_, _, list)| s.icon.sizes == *list)
                    };
                    let size_choices: Vec<Vec<u32>> =
                        size_presets.iter().map(|(_, _, l)| l.clone()).collect();
                    icon_card = icon_card
                        .child(
                            self.kv_row(
                                self.text("尺寸档位", "Icon sizes"),
                                self.dropdown_inner(
                                    "trial-icon-sizes",
                                    self.text("内含分辨率档位", "Included icon sizes"),
                                    size_presets
                                        .iter()
                                        .map(|(_, label, _)| (*label).to_owned())
                                        .collect(),
                                    matched_size_idx
                                        .is_none()
                                        .then(|| self.text("自定义列表", "Custom list").to_owned()),
                                    matched_size_idx.unwrap_or(0),
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, window, cx| {
                                        if let Some(list) = size_choices.get(idx) {
                                            this.current_mut().icon.sizes = list.clone();
                                            this.load_editor(window, cx);
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ),
                        )
                        .child(self.compact_field(
                            ICON_SIZES,
                            self.text(
                                "自定义尺寸列表 (逗号分隔，如 16,32,48,128,256)",
                                "Custom sizes (comma-separated, e.g. 16,32,48,256)",
                            ),
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(Space::TIGHT)
                                .child(
                                    div()
                                        .caption()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(self.text("方形画布适配", "Square fit mode")),
                                )
                                .child(self.draggable_segments(
                                    ("trial-icon-fit", 2),
                                    vec![
                                            (
                                                core::libff::IconFitMode::Contain,
                                                ui_button::button("ic-fit-0").label(
                                                    self.text(
                                                        "完整适配 (留透明边)",
                                                        "Contain (pad)",
                                                    ),
                                                ),
                                            ),
                                            (
                                                core::libff::IconFitMode::Cover,
                                                ui_button::button("ic-fit-1").label(
                                                    self.text("居中裁切铺满", "Cover (crop)"),
                                                ),
                                            ),
                                        ],
                                    s.icon.fit,
                                    window,
                                    cx,
                                    |this, fit, _, cx| {
                                        this.current_mut().icon.fit = fit;
                                        cx.notify();
                                    },
                                )),
                        );
                    let icon_style_modified =
                        s.icon.corner_radius_percent != 0 || s.icon.padding_percent != 0;
                    let icon_style_summary = if self.english {
                        format!(
                            "Radius {}% · Pad {}%",
                            s.icon.corner_radius_percent, s.icon.padding_percent
                        )
                    } else {
                        format!(
                            "圆角 {}% · 留白 {}%",
                            s.icon.corner_radius_percent, s.icon.padding_percent
                        )
                    };
                    let icon_radii = [
                        (0u8, self.text("直角 (0%)", "Square (0%)")),
                        (12, "12%"),
                        (22, self.text("苹果超椭圆 (22%)", "macOS (22%)")),
                        (50, self.text("圆形 (50%)", "Circle (50%)")),
                    ];
                    let icon_pads = [(0u8, "0%"), (6, "6%"), (12, "12%"), (20, "20%")];
                    let icon_style_body = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .child(
                            self.kv_combo_number(
                                self.text("圆角样式", "Radius"),
                                "trial-icon-radius",
                                self.text("圆角 / 苹果风超椭圆", "Corner radius (%)"),
                                icon_radii.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                icon_radii
                                    .iter()
                                    .position(|(r, _)| *r == s.icon.corner_radius_percent),
                                ICON_RADIUS,
                                "%",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((r, _)) = icon_radii.get(idx) {
                                        this.current_mut().icon.corner_radius_percent = *r;
                                    }
                                },
                            ),
                        )
                        .child(
                            self.kv_combo_number(
                                self.text("内边距留白", "Padding"),
                                "trial-icon-padding",
                                self.text("内边距留白 (%)", "Inner padding (%)"),
                                icon_pads.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                icon_pads
                                    .iter()
                                    .position(|(p, _)| *p == s.icon.padding_percent),
                                ICON_PADDING,
                                "%",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((p, _)) = icon_pads.get(idx) {
                                        this.current_mut().icon.padding_percent = *p;
                                    }
                                },
                            ),
                        );
                    panel = panel.child(icon_card).child(self.collapsible_param_card(
                        "sec-icon-style",
                        self.text("图标圆角与留白", "Icon shape & padding"),
                        icon_style_summary,
                        icon_style_modified,
                        icon_style_body,
                        window,
                        cx,
                    ));
                } else if s.video_encoding()
                    || (self.mode == Mode::Image
                        && !matches!(
                            s.format,
                            Format::Ico | Format::Icns | Format::Dds | Format::Ktx2
                        ))
                {
                    let mut quality_card =
                        self.param_card(self.text("质量与体积", "Quality & size"), cx);
                    if s.format == Format::Webp {
                        quality_card = quality_card.child(checkbox(
                            "trial-webp-lossless",
                            self.text("无损 WebP（像素级保留）", "Lossless WebP"),
                            s.webp_lossless,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().webp_lossless = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ));
                    }
                    if s.video_encoding() {
                        let selected_goal: usize = match s.goal {
                            Goal::Quality(_) => 0,
                            Goal::Bitrate(_) => 1,
                            Goal::TargetMiB(_) => 2,
                            Goal::SourcePercent(_) => 3,
                            Goal::AudioBitrate => 0,
                        };
                        let goals = [
                            (
                                self.text("按画质 (CRF) · 推荐", "Quality (CRF) · Recommended"),
                                self.text("按画质 (CRF)", "Quality (CRF)"),
                            ),
                            (
                                self.text(
                                    "按码率 (kb/s) · 恒定带宽",
                                    "Bitrate (kb/s) · Fixed rate",
                                ),
                                self.text("按码率 (kb/s)", "Bitrate (kb/s)"),
                            ),
                            (
                                self.text("目标体积 (MiB) · 精准控大小", "Target size (MiB)"),
                                self.text("目标体积 (MiB)", "Target size"),
                            ),
                            (
                                self.text("源文件占比 (%) · 按比例压缩", "Source ratio (%)"),
                                self.text("源文件占比 (%)", "Source ratio"),
                            ),
                        ];
                        quality_card = quality_card.child(self.kv_row_help(
                            self.text("压缩模式", "Rate control"),
                            self.text("质量与体积模式", "Quality & size mode"),
                            parameter_help::GOALS[selected_goal],
                            self.dropdown_inner(
                                "trial-goal-select",
                                self.text("压缩模式", "Rate control mode"),
                                goals.iter().map(|(l, _)| (*l).to_owned()).collect(),
                                Some(goals[selected_goal].1.to_owned()),
                                selected_goal,
                                self.busy(),
                                window,
                                cx,
                                Self::change_goal,
                            ),
                            cx,
                        ));
                    }
                    if s.format == Format::Png {
                        quality_card = quality_card.child(self.compact_field(
                            PNG,
                            self.text("PNG 压缩等级 0–9（无损）", "PNG compression 0–9 (lossless)"),
                            window,
                            cx,
                        ));
                    } else if (s.format == Format::Webp && s.webp_lossless)
                        || (self.mode == Mode::Image
                            && matches!(
                                s.format,
                                Format::Bmp | Format::Tiff | Format::Tga | Format::Qoi
                            ))
                    {
                        // Lossless image formats do not expose a 1–100 lossy quality knob;
                        // users still get automatic target-size compression below.
                    } else {
                        let show_crf_chips =
                            s.video_encoding() && matches!(s.goal, Goal::Quality(_));
                        if let Some((progress, alpha, measure)) = motion::collapse_progress(
                            "trial-quick-crf-collapse",
                            show_crf_chips,
                            window,
                            cx,
                        ) {
                            let crf_presets: &[(u8, &'static str)] = &[
                                (18, self.text("18 高清", "18 HQ")),
                                (22, self.text("22 均衡", "22 Bal")),
                                (26, self.text("26 轻量", "26 Low")),
                                (30, "30"),
                            ];
                            let current_q = match s.goal {
                                Goal::Quality(q) => q,
                                _ => 23,
                            };
                            let chips = self.quick_chips(
                                "trial-quick-crf",
                                crf_presets,
                                current_q,
                                cx,
                                |this, q, window, cx| {
                                    this.current_mut().goal = Goal::Quality(q);
                                    this.load_editor(window, cx);
                                },
                            );
                            quality_card = quality_card.child(motion::wrap_collapse(
                                show_crf_chips,
                                progress,
                                alpha,
                                &measure,
                                px(8.),
                                chips,
                            ));
                        }
                        let label = match s.goal {
                            Goal::AudioBitrate => self.text("音频码率 kb/s", "Audio bitrate kb/s"),
                            Goal::Quality(_) if self.mode == Mode::Image => {
                                self.text("图片质量 1–100", "Image quality 1–100")
                            }
                            Goal::Quality(_) => {
                                self.text("CRF 0–51（越小越清晰）", "CRF 0–51 (lower is better)")
                            }
                            Goal::Bitrate(_) => self.text("视频码率 kb/s", "Video bitrate kb/s"),
                            Goal::TargetMiB(_) => {
                                self.text("目标 MiB（超限自动校正）", "Target MiB (auto-correct)")
                            }
                            Goal::SourcePercent(_) => {
                                self.text("目标占源文件 1–100%", "Target % of source (1–100)")
                            }
                        };
                        quality_card =
                            quality_card.child(self.compact_field(VALUE, label, window, cx));
                    }
                    let two_pass_open = s.supports_two_pass();
                    if let Some((progress, alpha, measure)) = motion::collapse_progress(
                        "trial-two-pass-collapse",
                        two_pass_open,
                        window,
                        cx,
                    ) {
                        let tp_el = div()
                            .child(checkbox(
                                "trial-two-pass",
                                self.text("两遍编码（更准体积）", "Two-pass encoding"),
                                s.two_pass,
                                self.busy(),
                                cx.listener(|this, checked: &bool, _, cx| {
                                    let settings = this.current_mut();
                                    settings.two_pass = *checked;
                                    cx.notify();
                                }),
                                window,
                                cx,
                            ))
                            .parameter_help(
                                self.text("两遍编码", "Two-pass encoding"),
                                parameter_help::TWO_PASS,
                                cx,
                            );
                        quality_card = quality_card.child(motion::wrap_collapse(
                            two_pass_open,
                            progress,
                            alpha,
                            &measure,
                            px(8.),
                            tp_el,
                        ));
                    }
                    if self.mode == Mode::Image {
                        if matches!(s.format, Format::Jpeg | Format::Bmp) {
                            let bg_choices = [
                                ("", self.text("默认白底", "White")),
                                ("#000000", self.text("纯黑", "Black")),
                                ("#F4F5F7", self.text("浅灰", "Light")),
                            ];
                            let cur_bg = match s.image_bg_color.trim().to_ascii_uppercase().as_str()
                            {
                                "#000000" => "#000000",
                                "#F4F5F7" => "#F4F5F7",
                                _ => "",
                            };
                            let bg_idx = bg_choices
                                .iter()
                                .position(|(hex, _)| *hex == cur_bg)
                                .unwrap_or(0);
                            quality_card = quality_card.child(self.kv_row(
                                self.text("透明底色", "Alpha fill"),
                                self.dropdown(
                                    "trial-img-bg",
                                    self.text(
                                        "透明图转不透明时的背景填充",
                                        "Alpha background fill",
                                    ),
                                    bg_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                    bg_idx,
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, _, cx| {
                                        if let Some((hex, _)) = bg_choices.get(idx) {
                                            this.current_mut().image_bg_color = (*hex).to_owned();
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ));
                        }
                        if !matches!(
                            s.format,
                            Format::Ico | Format::Icns | Format::Dds | Format::Ktx2
                        ) {
                            let target_input_el = {
                                let id = Self::field_id(IMAGE_TARGET);
                                let invalid = self.is_field_invalid(IMAGE_TARGET);
                                input_field_invalid(
                                    &self.fields[IMAGE_TARGET],
                                    id,
                                    Input::new(&self.fields[IMAGE_TARGET])
                                        .id(id)
                                        .accessibility_id(id)
                                        .aria_label(self.text("目标体积上限", "Target size limit"))
                                        .disabled(self.busy()),
                                    !self.busy(),
                                    invalid,
                                    window,
                                    cx,
                                )
                            };
                            let cur_unit = self.image_target_unit;
                            let unit_btn = |unit: ImageSizeUnit, id: &'static str| {
                                let active = cur_unit == unit;
                                ui_button::compact_action(
                                    id,
                                    if active {
                                        Treatment::Primary
                                    } else {
                                        Treatment::Secondary
                                    },
                                    cx,
                                )
                                .caption()
                                .label(unit.label())
                                .disabled(self.busy())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if this.image_target_unit != unit {
                                            this.apply_editor(cx);
                                            this.image_target_unit = unit;
                                            this.load_editor(window, cx);
                                            cx.notify();
                                        }
                                    },
                                ))
                            };
                            let target_row = div()
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .caption()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(self.text(
                                                    "目标体积上限（自动压缩，0=不限）",
                                                    "Target size (auto-compress, 0=off)",
                                                )),
                                        )
                                        .when(s.image_target_kib > 0.0, |el| {
                                            let badge = if s.image_target_kib >= 1024.0 {
                                                format!("≤ {:.2} MB", s.image_target_kib / 1024.0)
                                            } else {
                                                format!("≤ {:.0} KB", s.image_target_kib)
                                            };
                                            el.child(
                                                div()
                                                    .caption()
                                                    .text_color(cx.theme().primary)
                                                    .child(badge),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .min_w_0()
                                        .child(div().flex_1().min_w_0().child(target_input_el))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.))
                                                .flex_shrink_0()
                                                .child(unit_btn(
                                                    ImageSizeUnit::Kb,
                                                    "trial-img-target-unit-kb",
                                                ))
                                                .child(unit_btn(
                                                    ImageSizeUnit::Mb,
                                                    "trial-img-target-unit-mb",
                                                )),
                                        ),
                                )
                                .child({
                                    let presets: &[(f64, ImageSizeUnit, &str)] = &[
                                        (0.0, ImageSizeUnit::Kb, self.text("不限", "Off")),
                                        (200.0, ImageSizeUnit::Kb, "200 KB"),
                                        (500.0, ImageSizeUnit::Kb, "500 KB"),
                                        (1024.0, ImageSizeUnit::Mb, "1 MB"),
                                        (2048.0, ImageSizeUnit::Mb, "2 MB"),
                                        (5120.0, ImageSizeUnit::Mb, "5 MB"),
                                    ];
                                    let cur_kib = s.image_target_kib;
                                    let is_lossless = matches!(
                                        s.format,
                                        Format::Png
                                            | Format::Bmp
                                            | Format::Tiff
                                            | Format::Tga
                                            | Format::Qoi
                                    ) || (s.format == Format::Webp
                                        && s.webp_lossless);
                                    let mut bar = div().flex().flex_wrap().gap(px(4.));
                                    for (idx, (kib, unit, label)) in presets.iter().enumerate() {
                                        let kib = *kib;
                                        let unit = *unit;
                                        let active = (cur_kib - kib).abs() < 0.5;
                                        bar = bar.child(
                                            ui_button::compact_action(
                                                ("trial-img-target-preset", idx),
                                                if active {
                                                    Treatment::Primary
                                                } else {
                                                    Treatment::Secondary
                                                },
                                                cx,
                                            )
                                            .caption()
                                            .label(*label)
                                            .disabled(self.busy())
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.image_target_unit = unit;
                                                    {
                                                        let cur = this.current_mut();
                                                        cur.image_target_kib = kib;
                                                        if kib > 0.0 && is_lossless {
                                                            cur.allow_image_resize = true;
                                                        }
                                                    }
                                                    this.load_editor(window, cx);
                                                    cx.notify();
                                                }),
                                            ),
                                        );
                                    }
                                    bar
                                });
                            quality_card = quality_card.child(target_row);
                        }
                        let show_allow_resize = s.image_target_kib > 0.
                            && !matches!(
                                s.format,
                                Format::Ico | Format::Icns | Format::Dds | Format::Ktx2
                            );
                        if let Some((prog, alpha, measure)) = motion::collapse_progress(
                            "trial-image-resize-collapse",
                            show_allow_resize,
                            window,
                            cx,
                        ) {
                            quality_card = quality_card.child(motion::wrap_collapse(
                                show_allow_resize,
                                prog,
                                alpha,
                                &measure,
                                px(8.),
                                div()
                                    .child(checkbox(
                                        "trial-allow-image-resize",
                                        self.text(
                                            "允许缩小尺寸以达标",
                                            "Allow resizing to meet limit",
                                        ),
                                        s.allow_image_resize,
                                        self.busy(),
                                        cx.listener(|this, checked: &bool, _, cx| {
                                            let settings = this.current_mut();
                                            settings.allow_image_resize = *checked;
                                            cx.notify();
                                        }),
                                        window,
                                        cx,
                                    ))
                                    .parameter_help(
                                        self.text(
                                            "允许缩小尺寸以达标",
                                            "Allow resizing to meet limit",
                                        ),
                                        parameter_help::RESIZE,
                                        cx,
                                    ),
                            ));
                        }
                    }
                    panel = panel.child(quality_card);
                }

                if self.mode == Mode::Image {
                    let pic_modified = s.max_width != 0
                        || s.max_height != 0
                        || s.rotation != core::Rotation::None
                        || s.flip_h
                        || s.flip_v
                        || !s.crop.is_empty()
                        || s.auto_crop
                        || s.aspect_ratio != core::AspectRatio::Original;
                    let mut pic_parts = Vec::new();
                    if s.max_width > 0 || s.max_height > 0 {
                        pic_parts.push(format!(
                            "{}×{}",
                            if s.max_width > 0 {
                                s.max_width.to_string()
                            } else {
                                "∞".into()
                            },
                            if s.max_height > 0 {
                                s.max_height.to_string()
                            } else {
                                "∞".into()
                            }
                        ));
                    }
                    if s.rotation != core::Rotation::None || s.flip_h || s.flip_v {
                        pic_parts.push(self.text("旋转/镜像", "Orient").into());
                    }
                    if !s.crop.is_empty() || s.auto_crop {
                        pic_parts.push(self.text("裁剪", "Crop").into());
                    }
                    let pic_summary = if pic_parts.is_empty() {
                        self.text("原始尺寸与方向", "Original").into()
                    } else {
                        pic_parts.join(" · ")
                    };
                    panel = panel.child(self.collapsible_param_card(
                        "sec-image-picture",
                        self.text("尺寸、旋转与裁剪", "Resize, rotate & crop"),
                        pic_summary,
                        pic_modified,
                        self.picture_section(&s, true, window, cx),
                        window,
                        cx,
                    ));
                    let flt_modified = s.sharpen != core::Sharpen::Off
                        || s.grayscale
                        || s.brightness.abs() > 0.005
                        || (s.contrast - 1.).abs() > 0.005
                        || (s.saturation - 1.).abs() > 0.005;
                    let flt_summary = if flt_modified {
                        self.text("已调色 / 锐化", "Adjusted").into()
                    } else {
                        self.text("原图色彩", "Original").into()
                    };
                    let img_sharpen = [
                        (core::Sharpen::Off, self.text("关闭", "Off")),
                        (core::Sharpen::Light, self.text("轻度锐化", "Light")),
                        (core::Sharpen::Medium, self.text("中度锐化", "Medium")),
                        (core::Sharpen::Strong, self.text("强力锐化", "Strong")),
                    ];
                    let img_flt_body = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .min_w_0()
                        .child(
                            self.kv_row(
                                self.text("锐化增强", "Sharpen"),
                                self.dropdown(
                                    "trial-img-sharpen",
                                    self.text("锐化增强", "Sharpen"),
                                    img_sharpen.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                    img_sharpen
                                        .iter()
                                        .position(|(v, _)| *v == s.sharpen)
                                        .unwrap_or(0),
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, _, cx| {
                                        if let Some((v, _)) = img_sharpen.get(idx) {
                                            this.current_mut().sharpen = *v;
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ),
                        )
                        .child(checkbox(
                            "trial-img-grayscale",
                            self.text("黑白 / 灰度", "Grayscale"),
                            s.grayscale,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().grayscale = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(Space::TIGHT)
                                .min_w_0()
                                .child(self.compact_field(
                                    BRIGHTNESS,
                                    self.text("亮度", "Bright"),
                                    window,
                                    cx,
                                ))
                                .child(self.compact_field(
                                    CONTRAST,
                                    self.text("对比度", "Contrast"),
                                    window,
                                    cx,
                                ))
                                .child(self.compact_field(
                                    SATURATION,
                                    self.text("饱和度", "Sat"),
                                    window,
                                    cx,
                                )),
                        );
                    panel = panel.child(self.collapsible_param_card(
                        "sec-image-filters",
                        self.text("滤镜与调色", "Filters & color"),
                        flt_summary,
                        flt_modified,
                        img_flt_body,
                        window,
                        cx,
                    ));

                    // P1/P2 Professional Game Texture Pipeline (POT / Normal Y-flip / Alpha Dilation / GPU BCn + Mipmaps)
                    let tex = &s.texture;
                    let is_gpu_fmt = matches!(s.format, Format::Dds | Format::Ktx2);
                    let tex_modified = tex.is_active() || is_gpu_fmt;
                    let tex_summary = if !tex_modified {
                        self.text("关闭", "Off").to_owned()
                    } else {
                        let mut parts = Vec::new();
                        if is_gpu_fmt {
                            parts.push(match s.gpu_texture.compression {
                                core::libff::GpuTextureCompression::Bc1 => "BC1",
                                core::libff::GpuTextureCompression::Bc3 => "BC3/DXT5",
                                core::libff::GpuTextureCompression::Bc4 => "BC4",
                                core::libff::GpuTextureCompression::Bc5 => "BC5",
                                core::libff::GpuTextureCompression::Rgba8 => "RGBA8",
                            });
                            if s.gpu_texture.generate_mipmaps {
                                parts.push("Mip");
                            }
                        }
                        if tex.pot_align != core::libff::PotAlignMode::None {
                            parts.push("POT");
                        }
                        if tex.flip_normal_y {
                            parts.push("Normal-Y");
                        }
                        if tex.alpha_dilation_px > 0 {
                            parts.push("Dilate");
                        }
                        if tex.premultiply_alpha {
                            parts.push("Premul");
                        }
                        if parts.is_empty() {
                            self.text("已启用", "Active").to_owned()
                        } else {
                            parts.join(" · ")
                        }
                    };
                    let pot_choices = [
                        (core::libff::PotAlignMode::None, self.text("关闭", "Off")),
                        (
                            core::libff::PotAlignMode::Nearest,
                            self.text("最近", "Nearest"),
                        ),
                        (core::libff::PotAlignMode::Ceil, self.text("向上", "Ceil")),
                        (core::libff::PotAlignMode::Floor, self.text("向下", "Floor")),
                    ];
                    let dilate_choices = [(0u8, "0"), (2, "2px"), (4, "4px"), (8, "8px")];
                    let tex_body = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .min_w_0()
                        .child(
                            self.kv_row(
                                self.text("POT 对齐", "POT align"),
                                self.dropdown(
                                    "trial-tex-pot",
                                    self.text(
                                        "2 的幂次 (POT) 纹理对齐",
                                        "Power-of-two (POT) align",
                                    ),
                                    pot_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                    pot_choices
                                        .iter()
                                        .position(|(m, _)| *m == tex.pot_align)
                                        .unwrap_or(0),
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, _, cx| {
                                        if let Some((m, _)) = pot_choices.get(idx) {
                                            this.current_mut().texture.pot_align = *m;
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(Space::TIGHT)
                                .child(
                                    ui_button::compact_switch(
                                        "trial-tex-flip-normal-y",
                                        tex.flip_normal_y,
                                        self.text("法线翻转 G (DX↔GL)", "Flip Normal Y"),
                                        window,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let v = !this.current().texture.flip_normal_y;
                                            this.current_mut().texture.flip_normal_y = v;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    ui_button::compact_switch(
                                        "trial-tex-renorm",
                                        tex.renormalize_normal,
                                        self.text("法线归一化", "Renormalize"),
                                        window,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let v = !this.current().texture.renormalize_normal;
                                            this.current_mut().texture.renormalize_normal = v;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    ui_button::compact_switch(
                                        "trial-tex-premul",
                                        tex.premultiply_alpha,
                                        self.text("预乘 Alpha", "Premultiply Alpha"),
                                        window,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let v = !this.current().texture.premultiply_alpha;
                                            this.current_mut().texture.premultiply_alpha = v;
                                            if v {
                                                this.current_mut().texture.unpremultiply_alpha =
                                                    false;
                                            }
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                        .child(
                            self.kv_combo_number(
                                self.text("Alpha 扩色", "Edge dilate"),
                                "trial-tex-dilate",
                                self.text(
                                    "防黑边 Alpha 边缘扩色 (0–16 px)",
                                    "Alpha edge dilation (0–16 px)",
                                ),
                                dilate_choices
                                    .iter()
                                    .map(|(_, l)| (*l).to_owned())
                                    .collect(),
                                dilate_choices
                                    .iter()
                                    .position(|(v, _)| *v == tex.alpha_dilation_px),
                                ALPHA_DILATE,
                                "px",
                                window,
                                cx,
                                move |this, idx, _, _| {
                                    if let Some((px_v, _)) = dilate_choices.get(idx) {
                                        this.current_mut().texture.alpha_dilation_px = *px_v;
                                    }
                                },
                            ),
                        )
                        .when(is_gpu_fmt, |col| {
                            let comp_choices = [
                                (core::libff::GpuTextureCompression::Bc1, "BC1 (RGB)"),
                                (core::libff::GpuTextureCompression::Bc3, "BC3 / DXT5 (RGBA)"),
                                (core::libff::GpuTextureCompression::Bc4, "BC4 (Single)"),
                                (core::libff::GpuTextureCompression::Bc5, "BC5 (Normal)"),
                                (
                                    core::libff::GpuTextureCompression::Rgba8,
                                    "RGBA8 (Uncompressed)",
                                ),
                            ];
                            col.child(
                                self.kv_row(
                                    self.text("GPU 压缩", "Block format"),
                                    self.dropdown(
                                        "trial-gpu-comp",
                                        self.text(
                                            "GPU 块压缩格式 (DDS / KTX2)",
                                            "GPU block compression",
                                        ),
                                        comp_choices.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                        comp_choices
                                            .iter()
                                            .position(|(c, _)| *c == s.gpu_texture.compression)
                                            .unwrap_or(1),
                                        self.busy(),
                                        window,
                                        cx,
                                        move |this, idx, _, cx| {
                                            if let Some((c, _)) = comp_choices.get(idx) {
                                                this.current_mut().gpu_texture.compression = *c;
                                                cx.notify();
                                            }
                                        },
                                    ),
                                    cx,
                                ),
                            )
                            .child(
                                ui_button::compact_switch(
                                    "trial-gpu-mipmaps",
                                    s.gpu_texture.generate_mipmaps,
                                    self.text(
                                        "自动生成完整 Mipmap 链",
                                        "Generate full Mipmap chain",
                                    ),
                                    window,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        let v = !this.current().gpu_texture.generate_mipmaps;
                                        this.current_mut().gpu_texture.generate_mipmaps = v;
                                        cx.notify();
                                    },
                                )),
                            )
                        });
                    panel = panel.child(self.collapsible_param_card(
                        "sec-image-pro",
                        self.text("专业管线 · 游戏纹理 / GPU", "Pro · Game Texture / GPU"),
                        tex_summary,
                        tex_modified,
                        tex_body,
                        window,
                        cx,
                    ));
                }
                if self.mode == Mode::Media && s.format == Format::Gif {
                    let gif_modes = [
                        (
                            core::GifPalette::Diff,
                            self.text("高清动态 (Diff)", "HD Diff"),
                        ),
                        (
                            core::GifPalette::Full,
                            self.text("全局色板 (Full)", "Global Full"),
                        ),
                        (
                            core::GifPalette::Single,
                            self.text("逐帧色板 (Single)", "Per-frame"),
                        ),
                    ];
                    panel = panel
                        .child(
                            self.param_card_resettable(
                                self.text("GIF 调色板优化", "GIF palette engine"),
                                s.gif_palette != core::GifPalette::Diff,
                                "trial-reset-gif-palette",
                                |this, _, _| {
                                    this.current_mut().gif_palette = core::GifPalette::Diff;
                                },
                                cx,
                            )
                            .child(
                                self.kv_row(
                                    self.text("色板策略", "Palette"),
                                    self.dropdown(
                                        "trial-gif-palette",
                                        self.text("GIF 调色板优化", "GIF palette engine"),
                                        gif_modes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                        gif_modes
                                            .iter()
                                            .position(|(v, _)| *v == s.gif_palette)
                                            .unwrap_or(0),
                                        self.busy(),
                                        window,
                                        cx,
                                        move |this, idx, _, cx| {
                                            if let Some((v, _)) = gif_modes.get(idx) {
                                                this.current_mut().gif_palette = *v;
                                                cx.notify();
                                            }
                                        },
                                    ),
                                    cx,
                                ),
                            ),
                        )
                        .child(self.picture_section(&s, false, window, cx));
                }
                if self.mode == Mode::Audio || (self.mode == Mode::Media && s.format.audio_only()) {
                    panel = panel.child(self.audio_subtitles_section(&s, true, window, cx));
                }

                if self.mode != Mode::Image && !s.format.audio_only() && s.format != Format::Gif {
                    let mut enc_body = div().flex().flex_col().gap(Space::CONTROL).min_w_0();
                    if s.format != Format::Webm && !s.stream_copy {
                        use ffcraft_core::VideoCodec::*;
                        let codecs = [
                            (
                                H264,
                                self.text("H.264 (AVC) · 通用高兼容", "H.264 (AVC) · Universal"),
                                "H.264 (AVC)",
                            ),
                            (
                                H265,
                                self.text("H.265 (HEVC) · 高压缩率", "H.265 (HEVC) · Compact"),
                                "H.265 (HEVC)",
                            ),
                            (
                                Vp9,
                                self.text("VP9 · 网页与开源格式", "VP9 · Web & open"),
                                "VP9",
                            ),
                            (
                                Av1,
                                self.text("AV1 · 次世代极致压缩", "AV1 · Next-gen"),
                                "AV1",
                            ),
                        ];
                        let codec_idx = codecs
                            .iter()
                            .position(|(c, _, _)| *c == s.codec)
                            .unwrap_or(0);
                        let hw_choices = [
                            (
                                core::HardwareAccel::Software,
                                self.text("CPU 软件编码 · 画质最佳", "CPU software · Best quality"),
                                self.text("CPU 软件", "CPU"),
                            ),
                            (
                                core::HardwareAccel::Auto,
                                self.text("自动 GPU 硬件加速", "Auto GPU hardware accel"),
                                self.text("自动 GPU", "Auto GPU"),
                            ),
                            (
                                core::HardwareAccel::Nvenc,
                                self.text("NVIDIA NVENC 硬件编码", "NVIDIA NVENC"),
                                "NVENC",
                            ),
                            (
                                core::HardwareAccel::Amf,
                                self.text("AMD AMF 硬件编码", "AMD AMF"),
                                "AMF",
                            ),
                        ];
                        let cur_hw = match s.hw_accel {
                            core::HardwareAccel::MediaFoundation
                            | core::HardwareAccel::VideoToolbox => core::HardwareAccel::Auto,
                            other => other,
                        };
                        let hw_idx = hw_choices
                            .iter()
                            .position(|(hw, _, _)| *hw == cur_hw)
                            .unwrap_or(0);
                        enc_body = enc_body
                            .child(self.kv_row_help(
                                self.text("视频编码", "Video codec"),
                                codecs[codec_idx].2,
                                parameter_help::codec_help(s.codec),
                                self.dropdown_inner(
                                    "trial-software-codec",
                                    self.text("视频编码器", "Video codec"),
                                    codecs.iter().map(|(_, l, _)| (*l).to_owned()).collect(),
                                    Some(codecs[codec_idx].2.to_owned()),
                                    codec_idx,
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, _, cx| {
                                        if let Some((codec, _, _)) = codecs.get(idx) {
                                            let settings = this.current_mut();
                                            settings.codec = *codec;
                                            settings.two_pass &= settings.supports_two_pass();
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ))
                            .child(self.kv_row_help(
                                self.text("硬件加速", "Acceleration"),
                                self.text("编码加速", "Acceleration"),
                                parameter_help::HW_ACCEL,
                                self.dropdown_inner(
                                    "trial-hw-accel",
                                    self.text("硬件加速", "Hardware acceleration"),
                                    hw_choices.iter().map(|(_, l, _)| (*l).to_owned()).collect(),
                                    Some(hw_choices[hw_idx].2.to_owned()),
                                    hw_idx,
                                    self.busy(),
                                    window,
                                    cx,
                                    move |this, idx, _, cx| {
                                        if let Some((hw, _, _)) = hw_choices.get(idx) {
                                            let settings = this.current_mut();
                                            settings.hw_accel = *hw;
                                            if *hw != core::HardwareAccel::Software {
                                                settings.ten_bit = false;
                                            }
                                            settings.two_pass &= settings.supports_two_pass();
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            ));
                    }
                    let mut opts_row = div().flex().flex_wrap().gap(Space::CARD).child(
                        div()
                            .child(checkbox(
                                "trial-stream-copy",
                                self.text("流复制 (转封装)", "Stream copy"),
                                s.stream_copy,
                                self.busy(),
                                cx.listener(|this, checked: &bool, window, cx| {
                                    this.apply_editor(cx);
                                    if this.editor_error.is_some() {
                                        return;
                                    }
                                    let s = this.current_mut();
                                    s.stream_copy = *checked;
                                    if s.stream_copy {
                                        s.goal = Goal::Quality(23);
                                        s.max_height = 0;
                                        s.max_width = 0;
                                        s.fps = 0;
                                        s.crop = core::Crop::default();
                                        s.auto_crop = false;
                                        s.aspect_ratio = core::AspectRatio::Original;
                                        s.rotation = core::Rotation::None;
                                        s.flip_h = false;
                                        s.flip_v = false;
                                        s.deinterlace = core::Deinterlace::Off;
                                        s.denoise = core::Denoise::Off;
                                        s.sharpen = core::Sharpen::Off;
                                        s.deband = false;
                                        s.grayscale = false;
                                        s.brightness = 0.;
                                        s.contrast = 1.;
                                        s.saturation = 1.;
                                        s.blur_region = None;
                                        s.video_fade_in = 0.;
                                        s.video_fade_out = 0.;
                                        s.subtitle_burn_in.clear();
                                        if s.subtitles == core::Subtitles::BurnFirst {
                                            s.subtitles = core::Subtitles::None;
                                        }
                                        s.watermark_path.clear();
                                        s.text_watermark.clear();
                                        s.alpha_split = core::libff::AlphaSplitMode::None;
                                        s.vfr_to_cfr = false;
                                        s.hdr_tonemap = core::libff::HdrToneMap::Off;
                                        s.builtin_look = core::libff::BuiltinLook::None;
                                        s.lut_path.clear();
                                        s.speed = 1.0;
                                        s.two_pass = false;
                                    }
                                    this.load_editor(window, cx);
                                    cx.notify();
                                }),
                                window,
                                cx,
                            ))
                            .parameter_help(
                                self.text("复制视频流（转封装）", "Copy video stream (remux)"),
                                parameter_help::REMUX,
                                cx,
                            ),
                    );
                    if matches!(s.format, Format::Mp4 | Format::Mov) {
                        opts_row = opts_row.child(
                            div()
                                .child(checkbox(
                                    "trial-web-optimize",
                                    self.text("Web 快起 (faststart)", "Web faststart"),
                                    s.web_optimize,
                                    self.busy(),
                                    cx.listener(|this, checked: &bool, _, cx| {
                                        this.current_mut().web_optimize = *checked;
                                        cx.notify();
                                    }),
                                    window,
                                    cx,
                                ))
                                .parameter_help(
                                    self.text("Web 快速起播", "Web optimized"),
                                    parameter_help::WEB_OPTIMIZE,
                                    cx,
                                ),
                        );
                    }
                    enc_body = enc_body
                        .child(opts_row)
                        .when(s.stream_copy, |el| {
                            el.child(self.inline_preflight_hint(
                                false,
                                self.text(
                                    "已启用流复制：缩放、裁切、滤镜、倍速等画面重编码项已自动跳过",
                                    "Stream copy active: scaling, filters, crop & speed are bypassed",
                                ),
                                cx,
                            ))
                        })
                        .when(!s.stream_copy && s.format == Format::Webm, |el| {
                            el.child(self.inline_preflight_hint(
                                false,
                                self.text(
                                    "WebM 容器自动使用 VP9 编码与 Opus/Vorbis 音轨",
                                    "WebM automatically uses VP9 video & Opus/Vorbis audio",
                                ),
                                cx,
                            ))
                        });
                    let codec_name = match s.codec {
                        ffcraft_core::VideoCodec::H264 => "H.264",
                        ffcraft_core::VideoCodec::H265 => "H.265",
                        ffcraft_core::VideoCodec::Vp9 => "VP9",
                        ffcraft_core::VideoCodec::Av1 => "AV1",
                    };
                    let hw_name = match s.hw_accel {
                        core::HardwareAccel::Software => "CPU",
                        core::HardwareAccel::Auto
                        | core::HardwareAccel::MediaFoundation
                        | core::HardwareAccel::VideoToolbox => self.text("自动 GPU", "Auto GPU"),
                        core::HardwareAccel::Nvenc => "NVENC",
                        core::HardwareAccel::Amf => "AMF",
                    };
                    let enc_summary = if s.stream_copy {
                        self.text("流复制 (无损)", "Stream copy").into()
                    } else if s.format == Format::Webm {
                        "VP9".into()
                    } else {
                        format!("{codec_name} · {hw_name}")
                    };
                    let enc_modified = s.stream_copy
                        || s.codec != ffcraft_core::VideoCodec::H264
                        || s.hw_accel != core::HardwareAccel::Software
                        || !s.web_optimize;
                    panel = panel.child(self.collapsible_param_card(
                        "sec-media-codec",
                        self.text("编码器与硬件加速", "Codec & acceleration"),
                        enc_summary,
                        enc_modified,
                        enc_body,
                        window,
                        cx,
                    ));

                    // P1/P3 Professional Video Pipeline: Alpha Split, HDR ToneMap, Cinema Look / 3D LUT & VFR->CFR
                    let has_lut = !s.lut_path.trim().is_empty();
                    let pro_vid_modified = s.alpha_split.is_active()
                        || s.vfr_to_cfr
                        || s.hdr_tonemap.is_active()
                        || s.builtin_look.is_active()
                        || has_lut;
                    let pro_vid_summary = if !pro_vid_modified {
                        self.text("标准", "Standard").to_owned()
                    } else {
                        let mut parts = Vec::new();
                        match s.alpha_split {
                            core::libff::AlphaSplitMode::LeftColorRightAlpha => {
                                parts.push(self.text("左彩右灰", "L/R Alpha"))
                            }
                            core::libff::AlphaSplitMode::TopColorBottomAlpha => {
                                parts.push(self.text("上彩下灰", "T/B Alpha"))
                            }
                            core::libff::AlphaSplitMode::RestoreLeftColorRightAlpha
                            | core::libff::AlphaSplitMode::RestoreTopColorBottomAlpha => {
                                parts.push(self.text("还原透明", "Restore Alpha"))
                            }
                            core::libff::AlphaSplitMode::PreserveAlphaVp9 => {
                                parts.push("VP9 Alpha")
                            }
                            core::libff::AlphaSplitMode::None => {}
                        }
                        if s.hdr_tonemap.is_active() {
                            parts.push("HDR→SDR");
                        }
                        if s.builtin_look.is_active() {
                            parts.push("Look");
                        }
                        if has_lut {
                            parts.push("3D LUT");
                        }
                        if s.vfr_to_cfr {
                            parts.push("CFR");
                        }
                        parts.join(" · ")
                    };
                    let alpha_modes = [
                        (core::libff::AlphaSplitMode::None, self.text("关闭", "Off")),
                        (
                            core::libff::AlphaSplitMode::LeftColorRightAlpha,
                            self.text("左彩右灰", "L/R Split"),
                        ),
                        (
                            core::libff::AlphaSplitMode::TopColorBottomAlpha,
                            self.text("上彩下灰", "T/B Split"),
                        ),
                        (
                            core::libff::AlphaSplitMode::RestoreLeftColorRightAlpha,
                            self.text("还原透明", "Restore"),
                        ),
                        (
                            core::libff::AlphaSplitMode::PreserveAlphaVp9,
                            self.text("VP9 透明", "VP9 Alpha"),
                        ),
                    ];
                    let hdr_modes = [
                        (core::libff::HdrToneMap::Off, self.text("关闭", "Off")),
                        (core::libff::HdrToneMap::AcesFilmic, "ACES"),
                        (core::libff::HdrToneMap::Hable, "Hable"),
                        (core::libff::HdrToneMap::Reinhard, "Reinhard"),
                    ];
                    let look_modes = [
                        (core::libff::BuiltinLook::None, self.text("原片", "None")),
                        (
                            core::libff::BuiltinLook::CinemaWarm,
                            self.text("电影暖调", "Warm"),
                        ),
                        (
                            core::libff::BuiltinLook::CoolTeal,
                            self.text("清冷青橙", "Teal"),
                        ),
                        (core::libff::BuiltinLook::LogToRec709, "Log→709"),
                        (
                            core::libff::BuiltinLook::MonochromeFilm,
                            self.text("胶片黑白", "Mono"),
                        ),
                    ];
                    let lut_label = if has_lut {
                        PathBuf::from(s.lut_path.trim())
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("LUT.cube")
                            .to_owned()
                    } else {
                        self.text("未加载 .cube 3D LUT", "No .cube 3D LUT")
                            .to_owned()
                    };
                    let pro_vid_body = div()
                        .flex()
                        .flex_col()
                        .gap(Space::CONTROL)
                        .min_w_0()
                        .child(self.kv_row(
                            self.text("透明管线", "Alpha VFX"),
                            self.dropdown(
                                "trial-alpha-split",
                                self.text("透明通道特效管线 (RGB + Alpha)", "Alpha channel VFX pipeline"),
                                alpha_modes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                alpha_modes
                                    .iter()
                                    .position(|(m, _)| *m == s.alpha_split)
                                    .unwrap_or(0),
                                self.busy(),
                                window,
                                cx,
                                move |this, idx, _, cx| {
                                    if let Some((m, _)) = alpha_modes.get(idx) {
                                        this.current_mut().alpha_split = *m;
                                        if *m == core::libff::AlphaSplitMode::PreserveAlphaVp9
                                            || *m
                                                == core::libff::AlphaSplitMode::RestoreLeftColorRightAlpha
                                        {
                                            this.current_mut().format = Format::Webm;
                                            this.current_mut().codec = core::VideoCodec::Vp9;
                                        }
                                        cx.notify();
                                    }
                                },
                            ),
                            cx,
                        ))
                        .child(self.kv_row(
                            self.text("HDR 映射", "HDR→SDR"),
                            self.dropdown(
                                "trial-hdr-tonemap",
                                self.text("HDR → SDR 电影色调映射", "HDR -> SDR filmic tone mapping"),
                                hdr_modes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                hdr_modes
                                    .iter()
                                    .position(|(m, _)| *m == s.hdr_tonemap)
                                    .unwrap_or(0),
                                self.busy(),
                                window,
                                cx,
                                move |this, idx, _, cx| {
                                    if let Some((m, _)) = hdr_modes.get(idx) {
                                        this.current_mut().hdr_tonemap = *m;
                                        cx.notify();
                                    }
                                },
                            ),
                            cx,
                        ))
                        .child(self.kv_row(
                            self.text("色彩风格", "Cinema Look"),
                            self.dropdown(
                                "trial-cinema-look",
                                self.text("电影色彩风格 (Look) · 实时对比", "Cinema Look (live split preview)"),
                                look_modes.iter().map(|(_, l)| (*l).to_owned()).collect(),
                                look_modes
                                    .iter()
                                    .position(|(m, _)| *m == s.builtin_look)
                                    .unwrap_or(0),
                                self.busy(),
                                window,
                                cx,
                                move |this, idx, _, cx| {
                                    if let Some((m, _)) = look_modes.get(idx) {
                                        this.current_mut().builtin_look = *m;
                                        cx.notify();
                                    }
                                },
                            ),
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(Space::TIGHT)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .caption()
                                        .truncate()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(lut_label),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .child(
                                            ui_button::compact_action(
                                                "trial-browse-lut",
                                                Treatment::Secondary,
                                                cx,
                                            )
                                            .h(px(24.))
                                            .px(px(8.))
                                            .caption()
                                            .label(self.text("载入 .cube", "Load .cube"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let prompt = cx.prompt_for_paths(
                                                    PathPromptOptions {
                                                        files: true,
                                                        directories: false,
                                                        multiple: false,
                                                        prompt: Some(
                                                            this.text(
                                                                "选择 .cube 3D LUT 文件",
                                                                "Select .cube 3D LUT file",
                                                            )
                                                            .into(),
                                                        ),
                                                    },
                                                );
                                                cx.spawn(async move |weak, cx| {
                                                    if let Ok(Ok(Some(paths))) = prompt.await
                                                        && let Some(first) = paths.into_iter().next()
                                                    {
                                                        let _ = weak.update(cx, |this, cx| {
                                                            this.current_mut().lut_path =
                                                                core::display_path(&first);
                                                            cx.notify();
                                                        });
                                                    }
                                                })
                                                .detach();
                                            })),
                                        )
                                        .when(has_lut, |row| {
                                            row.child(
                                                ui_button::button("trial-clear-lut")
                                                    .ghost()
                                                    .h(px(24.))
                                                    .px(px(6.))
                                                    .caption()
                                                    .label(self.text("清除", "Clear"))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.current_mut().lut_path.clear();
                                                        this.current_mut().lut_intensity = 1.0;
                                                        this.load_editor(window, cx);
                                                        cx.notify();
                                                    })),
                                            )
                                        }),
                                ),
                        )
                        .children(
                            motion::collapse_progress(
                                "trial-lut-intensity-collapse",
                                has_lut,
                                window,
                                cx,
                            )
                            .map(|(prog, alpha, measure)| {
                                let lut_presets = [
                                    (25u32, "25%"),
                                    (50, "50%"),
                                    (75, "75%"),
                                    (100, "100%"),
                                ];
                                let cur_lut_pct = (s.lut_intensity * 100.0).round() as u32;
                                motion::wrap_collapse(
                                    has_lut,
                                    prog,
                                    alpha,
                                    &measure,
                                    px(8.),
                                    self.kv_combo_number(
                                        self.text("LUT 强度", "LUT mix"),
                                        "trial-lut-intensity",
                                        self.text("3D LUT 混合强度 (%)", "3D LUT intensity (%)"),
                                        lut_presets
                                            .iter()
                                            .map(|(_, l)| (*l).to_owned())
                                            .collect(),
                                        lut_presets.iter().position(|(v, _)| *v == cur_lut_pct),
                                        LUT_INTENSITY,
                                        "%",
                                        window,
                                        cx,
                                        move |this, idx, _, _| {
                                            if let Some((v, _)) = lut_presets.get(idx) {
                                                this.current_mut().lut_intensity =
                                                    *v as f32 / 100.0;
                                            }
                                        },
                                    ),
                                )
                            }),
                        )
                        .child(
                            ui_button::compact_switch(
                                "trial-vfr-to-cfr",
                                s.vfr_to_cfr,
                                self.text(
                                    "强制恒定帧率 (VFR → CFR 防剪辑脱同步)",
                                    "Lock constant frame rate (VFR -> CFR)",
                                ),
                                window,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let v = !this.current().vfr_to_cfr;
                                this.current_mut().vfr_to_cfr = v;
                                cx.notify();
                            })),
                        );
                    panel = panel.child(self.collapsible_param_card(
                        "sec-media-pro",
                        self.text("专业管线 · 透明 / 调色 / CFR", "Pro · Alpha / LUT / CFR"),
                        pro_vid_summary,
                        pro_vid_modified,
                        pro_vid_body,
                        window,
                        cx,
                    ));
                }

                let trim_modified = s.trim_start > 0.05
                    || s.trim_end.is_some()
                    || s.clear_metadata
                    || (s.speed - 1.0).abs() > 0.005;
                let mut trim_body = div().flex().flex_col().gap(Space::CONTROL).min_w_0();
                if self.mode != Mode::Image {
                    trim_body = trim_body.child(
                        div()
                            .flex()
                            .gap(Space::CONTROL)
                            .min_w_0()
                            .child(self.compact_field(
                                TRIM_START,
                                self.text("起点 (秒/时:分:秒)", "Start (s or h:m:s)"),
                                window,
                                cx,
                            ))
                            .child(self.compact_field(
                                TRIM_END,
                                self.text("终点 (留空至片尾)", "End (blank=end)"),
                                window,
                                cx,
                            )),
                    );
                    if !s.stream_copy {
                        let speeds = [
                            (50u16, "0.5×"),
                            (75, "0.75×"),
                            (100, "1×"),
                            (125, "1.25×"),
                            (150, "1.5×"),
                            (200, "2×"),
                        ];
                        let cur_speed = (s.speed * 100.0).round() as u16;
                        let speed_match = ((s.speed * 100.0) - f64::from(cur_speed))
                            .abs()
                            .lt(&0.5)
                            .then(|| speeds.iter().position(|(v, _)| *v == cur_speed))
                            .flatten();
                        trim_body = trim_body.child(self.kv_combo_number(
                            self.text("播放倍速", "Speed"),
                            "trial-playback-speed",
                            self.text("播放倍速 (0.25–4.0×)", "Playback speed (0.25–4.0×)"),
                            speeds.iter().map(|(_, l)| (*l).to_owned()).collect(),
                            speed_match,
                            SPEED,
                            "×",
                            window,
                            cx,
                            move |this, idx, _, _| {
                                if let Some((v, _)) = speeds.get(idx) {
                                    this.current_mut().speed = f64::from(*v) / 100.0;
                                }
                            },
                        ));
                        if s.audio == Audio::Copy
                            && (s.speed - 1.0).abs() > 0.005
                            && self.mode == Mode::Media
                            && !s.format.audio_only()
                            && s.format != Format::Gif
                        {
                            trim_body = trim_body.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(div().flex_1().min_w_0().child(
                                        self.inline_preflight_hint(
                                            true,
                                            self.text(
                                                "倍速不能与「复制音轨」同用，需改为音频转码",
                                                "Speed change conflicts with Copy Audio; switch to Transcode",
                                            ),
                                            cx,
                                        ),
                                    ))
                                    .child(
                                        ui_button::compact_action(
                                            "trial-fix-speed-audio-copy",
                                            Treatment::Secondary,
                                            cx,
                                        )
                                        .h(px(24.))
                                        .px(px(7.))
                                        .caption()
                                        .label(self.text("改转码", "Fix"))
                                        .disabled(self.busy())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.current_mut().audio = Audio::Transcode;
                                            this.load_editor(window, cx);
                                            cx.notify();
                                        })),
                                    ),
                            );
                        }
                    }
                }
                if self.mode == Mode::Media {
                    trim_body = trim_body
                        .child(checkbox(
                            "trial-keep-chapters",
                            self.text("保留章节标记 (Chapters)", "Preserve chapters"),
                            s.keep_chapters,
                            self.busy(),
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.current_mut().keep_chapters = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        ))
                        .when(s.video_encoding(), |el| {
                            el.child(checkbox(
                                "trial-colorspace-bt709",
                                self.text(
                                    "BT.709 SDR 色彩兼容（HDR 转换）",
                                    "Convert to BT.709 SDR colorspace",
                                ),
                                s.colorspace_bt709,
                                self.busy(),
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.current_mut().colorspace_bt709 = *checked;
                                    cx.notify();
                                }),
                                window,
                                cx,
                            ))
                        });
                }
                trim_body = trim_body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .child(
                            div()
                                .child(checkbox(
                                    "trial-clear-metadata",
                                    self.text("清除元数据", "Strip metadata"),
                                    s.clear_metadata,
                                    self.busy(),
                                    cx.listener(|this, checked: &bool, _, cx| {
                                        let settings = this.current_mut();
                                        settings.clear_metadata = *checked;
                                        cx.notify();
                                    }),
                                    window,
                                    cx,
                                ))
                                .parameter_help(
                                    self.text("清除元数据", "Strip metadata"),
                                    parameter_help::METADATA,
                                    cx,
                                ),
                        )
                        .when_some(self.selected, |el, sel_id| {
                            el.child(
                                ui_button::compact_action(
                                    "trial-open-meta-inspector",
                                    Treatment::Secondary,
                                    cx,
                                )
                                .caption()
                                .label(self.text("查看/脱敏", "Inspect"))
                                .tooltip(self.text(
                                    "打开类 ExifTool 隐私元数据检查与选择性清除面板",
                                    "Inspect GPS/camera/lens tags & selectively scrub metadata",
                                ))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.open_details_on_tab(
                                            sel_id,
                                            DetailTab::Metadata,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                        }),
                );
                let trim_summary = if self.mode == Mode::Image {
                    if s.clear_metadata {
                        self.text("清除元数据", "Strip metadata").into()
                    } else {
                        self.text("保留元数据", "Keep metadata").into()
                    }
                } else {
                    let mut parts = Vec::new();
                    if s.trim_start > 0.05 || s.trim_end.is_some() {
                        parts.push(self.text("已裁剪", "Trimmed").into());
                    }
                    if (s.speed - 1.0).abs() > 0.005 {
                        parts.push(format!("{:.2}×", s.speed));
                    }
                    if s.clear_metadata {
                        parts.push(self.text("清元数据", "Strip meta").into());
                    }
                    if parts.is_empty() {
                        self.text("原片 · 1×", "Full · 1×").into()
                    } else {
                        parts.join(" · ")
                    }
                };
                let trim_key = match self.mode {
                    Mode::Image => "sec-image-opts",
                    Mode::Audio => "sec-audio-trim",
                    _ => "sec-media-trim",
                };
                panel = panel.child(self.collapsible_param_card(
                    trim_key,
                    if self.mode == Mode::Image {
                        self.text("输出选项", "Output options")
                    } else {
                        self.text("时间裁剪、倍速与选项", "Trim, speed & options")
                    },
                    trim_summary,
                    trim_modified,
                    trim_body,
                    window,
                    cx,
                ));
            }
        } else if active_tab == ParamTab::Picture {
            if s.stream_copy {
                panel = panel.child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                        "param-streamcopy-picture-hint",
                        self.text(
                            "流复制（转封装）模式下无法缩放、裁剪或旋转画面。",
                            "Scaling, cropping, and rotation are unavailable during stream copy.",
                        ),
                    )),
                );
            } else {
                panel = panel.child(self.picture_section(&s, false, window, cx));
            }
        } else if active_tab == ParamTab::Filters {
            if s.stream_copy {
                panel = panel.child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                            "param-streamcopy-filters-hint",
                            self.text(
                                "流复制（转封装）模式下不应用视频滤镜。",
                                "Video filters are unavailable during stream copy.",
                            ),
                        )),
                );
            } else {
                panel = panel.child(self.filters_section(&s, window, cx));
            }
        } else if active_tab == ParamTab::Video {
            if s.stream_copy {
                panel = panel.child(
                    div()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(selectable_text(
                            "param-streamcopy-video-hint",
                            self.text(
                                "流复制模式下保留原始视频编码，无需配置编码器参数。",
                                "Stream copy keeps the original video stream without re-encoding.",
                            ),
                        )),
                );
            } else {
                panel = panel.child(self.video_advanced_section(&s, window, cx));
            }
        } else if active_tab == ParamTab::Audio {
            panel = panel.child(self.audio_subtitles_section(&s, false, window, cx));
        }

        // modified_strip carries its own pb(Space::CARD) inside the animated height wrapper
        // so removing it at the end of collapse never snaps a parent flex gap.
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when_some(modified_strip, |el, strip| el.child(strip))
            .child(panel)
    }

    fn parameter_content_column(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(Space::CARD)
            .child(self.parameter_inspector_header(window, cx))
            .child(self.parameter_inspector_body(window, cx))
    }
    fn row_status(&self, row: &Row) -> String {
        match &row.state {
            RowState::Ready => self.text("待处理", "Ready").into(),
            RowState::Queued => self.text("排队中", "Queued").into(),
            RowState::Running if row.info.duration > 0.0 => format!(
                "{} {:.0}%",
                self.text("执行中", "Running"),
                row.progress * 100.
            ),
            RowState::Running => self.text("执行中", "Running").into(),
            RowState::Finished(Outcome::Completed {
                warning: Some(_), ..
            }) => self.text("完成（警告）", "Completed (warning)").into(),
            RowState::Finished(Outcome::Completed { .. }) => {
                self.text("已完成", "Completed").into()
            }
            RowState::Finished(Outcome::Failed(_)) => self.text("失败", "Failed").into(),
            RowState::Finished(Outcome::Cancelled) => self.text("已取消", "Cancelled").into(),
        }
    }
    fn status_badge(&self, row: &Row, detail: bool, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let color = match &row.state {
            RowState::Queued | RowState::Ready | RowState::Finished(Outcome::Cancelled) => {
                theme.muted_foreground
            }
            RowState::Running => theme.info,
            RowState::Finished(Outcome::Completed {
                warning: Some(_), ..
            }) => theme.warning,
            RowState::Finished(Outcome::Completed { .. }) => theme.success,
            RowState::Finished(Outcome::Failed(_)) => theme.danger,
        };
        let foreground = theme.foreground.blend(color.opacity(0.32));
        let status = self.row_status(row);
        div()
            .id(("trial-row-status", row.id))
            .role(Role::Status)
            .accessibility_id(if detail {
                format!("trial.details.{}.status", row.id)
            } else {
                format!("trial.row.{}.status", row.id)
            })
            .aria_label(status.clone())
            .flex()
            .items_center()
            .gap(Space::TIGHT)
            .px(Space::CONTROL)
            .py(Space::TIGHT)
            .rounded_full()
            .bg(color.opacity(0.16))
            .caption()
            .text_color(foreground)
            .whitespace_nowrap()
            .min_w_0()
            .child(div().size(px(6.)).rounded_full().bg(color))
            .child(div().min_w_0().text_ellipsis().child(status))
    }
    fn playback_button(&self, row: &Row, detail: bool, cx: &Context<Self>) -> Div {
        let row_id = row.id;
        let owner = cx.weak_entity();
        let label = self.text("软件内播放预览", "Play preview inside FFCraft");
        let id = if detail { "details-play" } else { "row-play" };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                ui_button::button((id, row_id))
                    .icon(IconName::Play)
                    .accessibility_id(format!("trial.{id}.{row_id}"))
                    .accessibility_label(label)
                    .tooltip(label)
                    .secondary()
                    .rounded_full()
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ = owner.update(cx, |this, cx| {
                            this.open_source_in_theater(row_id, window, cx);
                        });
                    }),
            )
    }

    fn thumbnail(&self, row: &Row, cx: &Context<Self>) -> Div {
        self.thumbnail_sized(row, "trial-row-thumb", 44., true, cx)
    }

    fn thumbnail_sized(
        &self,
        row: &Row,
        id_prefix: &'static str,
        size_px: f32,
        show_play: bool,
        cx: &Context<Self>,
    ) -> Div {
        let fallback_icon = if row.info.is_pdf {
            IconName::FileText
        } else if row.info.has_video {
            IconName::FileVideoCamera
        } else {
            IconName::FileMusic
        };
        let is_pdf_thumb = row.info.is_pdf;
        let icon_sz = (size_px * 0.44).clamp(16., 24.);
        let inner_px = (size_px - 2.).max(1.);
        let media = if let Some(source) = row.thumbnail.clone() {
            div().size_full().p(px(1.)).child(
                img(source)
                    .id((id_prefix, row.id))
                    .w(px(inner_px))
                    .h(px(inner_px))
                    .rounded(px(6.))
                    .object_fit(if is_pdf_thumb {
                        ObjectFit::Contain
                    } else {
                        ObjectFit::Cover
                    })
                    .with_loading(move || {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ui_button::image_icon().size(px(icon_sz)))
                            .into_any_element()
                    })
                    .with_fallback(move || {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(fallback_icon).size(px(icon_sz)))
                            .into_any_element()
                    }),
            )
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(fallback_icon).size(px(icon_sz)))
        };
        let is_processing = matches!(row.state, RowState::Running | RowState::Queued);
        let resolve_progress = match row.state {
            RowState::Running => row.progress as f32,
            RowState::Queued => 0.03,
            _ => 1.0,
        };
        let elapsed_secs = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.run_started)
            .as_secs_f32();
        div()
            .relative()
            .size(px(size_px))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(Radius::CONTROL)
            .border_1()
            .border_color(cx.theme().border.opacity(0.75))
            .bg(cx.theme().background.opacity(0.55))
            .child(media)
            .when(is_processing, |el| {
                el.child(crate::ai_effects::dot_noise_resolve_overlay(
                    crate::ai_effects::DotNoiseStyle {
                        progress: resolve_progress,
                        elapsed_secs,
                        seed: row.id,
                        radius: 6.0,
                        dark: cx.theme().mode.is_dark(),
                        accent: cx.theme().primary,
                        reduce_motion: cx.reduce_motion(),
                    },
                ))
            })
            .when(
                show_play && !is_processing && self.mode != Mode::Image && self.mode != Mode::Pdf,
                |el| el.child(self.playback_button(row, false, cx)),
            )
    }
    fn run_turns(&self, cx: &App) -> f32 {
        if cx.reduce_motion() || (self.running.is_empty() && !self.ai_assistant.running) {
            return 0.;
        }
        cx.background_executor()
            .now()
            .saturating_duration_since(self.run_started)
            .as_secs_f32()
            / 1.3
    }

    fn run_breath(&self, cx: &App) -> f32 {
        (1. - (self.run_turns(cx) * std::f32::consts::PI).cos()) * 0.5
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_section(SettingsSection::Appearance, window, cx);
    }

    pub(in crate::workspace) fn open_mcp_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_mcp_overview(cx);
        self.open_settings_section(SettingsSection::Cli, window, cx);
    }

    fn open_settings_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let defaults = [self.value(OUTPUT, cx), self.value(PATTERN, cx)];
        let panel = cx.new(|panel_cx| {
            SettingsPanel::new(
                owner,
                self.english,
                section,
                defaults,
                self.options.font.clone(),
                window,
                panel_cx,
            )
        });
        self.show_sheet(sheet::Content::Settings(panel), window, cx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    Cli,
    Appearance,
    Language,
    Activity,
    Tasks,
    Output,
    About,
}

struct SettingsPanel {
    owner: WeakEntity<TrialWorkspace>,
    english: bool,
    section: SettingsSection,
    section_started: Instant,
    background_focus: FocusHandle,
    search: Entity<InputState>,
    output: [Entity<InputState>; 2],
    font_input: Entity<InputState>,
    feedback: UiMessage,
    logs: Vec<PathBuf>,
    log_preview: Option<(PathBuf, String)>,
    read_log: Option<Task<()>>,
    _search_subscription: Subscription,
    _workspace_subscription: Option<Subscription>,
}

impl SettingsPanel {
    fn new(
        owner: WeakEntity<TrialWorkspace>,
        english: bool,
        section: SettingsSection,
        defaults: [String; 2],
        font: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if english {
                "Search settings"
            } else {
                "搜索设置"
            })
        });
        let search_subscription = cx.subscribe_in(&search, window, |_, _, event, _, cx| {
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                cx.notify();
            }
        });
        let font_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(font, window, cx);
            input
        });
        let output = defaults.map(|value| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value, window, cx);
                input
            })
        });
        let workspace_subscription = owner.upgrade().map(|entity| {
            cx.observe(&entity, |this, _, cx| {
                if matches!(
                    this.section,
                    SettingsSection::Activity | SettingsSection::Cli
                ) || !this.search.read(cx).value().is_empty()
                {
                    cx.notify();
                }
            })
        });
        Self {
            owner,
            english,
            section,
            section_started: cx.background_executor().now() - Duration::from_secs(1),
            search,
            background_focus: cx.focus_handle(),
            _search_subscription: search_subscription,
            output,
            font_input,
            feedback: UiMessage::default(),
            logs: crate::activity::log_files().unwrap_or_default(),
            log_preview: None,
            read_log: None,
            _workspace_subscription: workspace_subscription,
        }
    }

    fn matches_query(query: &str, labels: &[&str]) -> bool {
        query.is_empty()
            || labels
                .iter()
                .any(|label| label.to_lowercase().contains(query))
    }

    fn select_section(&mut self, section: SettingsSection, _: &mut Window, cx: &mut Context<Self>) {
        if section != self.section {
            self.section_started = cx.background_executor().now();
        }
        self.section = section;
        self.feedback = UiMessage::default();
        if section == SettingsSection::Activity {
            self.refresh_logs();
        } else if section == SettingsSection::Cli {
            let _ = self.owner.update(cx, |ws, cx| ws.refresh_mcp_overview(cx));
        }
        cx.notify();
    }

    fn appearance_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = self
            .owner
            .upgrade()
            .and_then(|owner| owner.read(cx).theme_override);
        let choices = [
            (None, "trial-theme-system", "跟随系统", "System"),
            (Some(ThemeMode::Dark), "trial-theme-dark", "深色", "Dark"),
            (Some(ThemeMode::Light), "trial-theme-light", "浅色", "Light"),
        ];
        let buttons = choices
            .into_iter()
            .map(|(mode, id, zh, en)| (mode, ui_button::button(id).label(self.label(zh, en))))
            .collect();
        div()
            .relative()
            .flex()
            .flex_col()
            .justify_between()
            .gap(Space::CONTROL)
            .p(Space::CARD)
            .rounded(Radius::PANEL)
            .border_1()
            .border_color(cx.theme().border.opacity(0.62))
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(Space::TIGHT)
                    .min_w_0()
                    .child(
                        div()
                            .body_text()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.english { "Theme" } else { "主题" }),
                    )
                    .child(
                        div()
                            .caption()
                            .text_color(cx.theme().muted_foreground)
                            .child(selectable_text(
                                "settings-appearance-desc",
                                if self.english {
                                    "Choose the appearance used by the workspace"
                                } else {
                                    "选择工作区使用的外观"
                                },
                            )),
                    ),
            )
            .child(self.draggable_segments(
                ("trial-theme-indicator", 3),
                buttons,
                selected,
                window,
                cx,
                |this, mode, window, cx| {
                    let _ = this
                        .owner
                        .update(cx, |workspace, cx| workspace.set_theme(mode, window, cx));
                    cx.notify();
                },
            ))
    }

    fn language_content(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.draggable_segments(
            ("trial-language", 2),
            vec![
                (false, ui_button::button("trial-language-zh").label("中文")),
                (
                    true,
                    ui_button::button("trial-language-en").label("English"),
                ),
            ],
            self.english,
            window,
            cx,
            |this, english, window, cx| {
                this.english = english;
                gpui_kit::component::set_locale(if english { "en" } else { "zh-CN" });
                let _ = crate::activity::save_preference(
                    "language",
                    if english { b"en" } else { b"zh" },
                );
                let _ = this.owner.update(cx, |workspace, cx| {
                    workspace.english = english;
                    workspace.sync_input_placeholders(window, cx);
                    workspace.apply_editor(cx);
                    cx.notify();
                });
                let label = this.label("搜索设置", "Search settings");
                this.search
                    .update(cx, |input, cx| input.set_placeholder(label, window, cx));
                cx.refresh_windows();
                cx.notify();
            },
        )
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().to_string().to_lowercase();
        let search_focus = self.search.read(cx).focus_handle(cx);
        let focused = search_focus.is_focused(window);
        let emphasis = motion::value(
            "settings-search-focus",
            if focused { 1. } else { 0. },
            motion::ROW,
            window,
            cx,
        );
        let context_opacity = 1. - 0.18 * emphasis;
        use SettingsSection::*;
        let sections = [
            (
                Appearance,
                "trial-settings-appearance",
                IconName::Sun,
                "外观",
                "Appearance",
                "theme 主题 dark 深色 light 浅色 system 跟随系统 字体 缩放 font scale zoom",
            ),
            (
                Language,
                "trial-settings-language",
                IconName::Globe,
                "语言",
                "Language",
                "中文 english 英文",
            ),
            (
                Output,
                "trial-settings-output",
                IconName::Folder,
                "输出命名与路径",
                "Output naming & folder",
                "路径 目录 自动命名 filename path template",
            ),
            (
                Tasks,
                "trial-settings-tasks",
                IconName::Info,
                "任务与通知",
                "Tasks & notifications",
                "确认 完成 失败 中断 系统提示 confirm completed failed cancelled notifications",
            ),
            (
                Activity,
                "trial-settings-activity",
                IconName::FolderOpen,
                "活动日志",
                "Activity log",
                "系统信息 处理记录 标准 详细 system information processing standard detailed",
            ),
            (
                Cli,
                "trial-settings-cli",
                IconName::SquareTerminal,
                "AI / MCP 与 CLI",
                "AI / MCP & CLI",
                "mcp ai agent claude cursor windsurf codex 终端 terminal 命令行 cli libff automation 自动化 商业化 pro",
            ),
            (
                About,
                "trial-settings-about",
                IconName::Info,
                "关于",
                "About",
                "作者 author brealin ffcraft",
            ),
        ];
        let visible: Vec<_> = sections
            .iter()
            .filter(|(_, _, _, zh, en, keywords)| Self::matches_query(&query, &[zh, en, keywords]))
            .collect();
        let selected = visible
            .iter()
            .position(|item| item.0 == self.section)
            .unwrap_or(0);
        let active = visible.get(selected).copied();
        let search_label = if self.english {
            "Search settings"
        } else {
            "搜索设置"
        };
        let mut sidebar = div()
            .w(px(216.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(Space::CONTROL)
            .p(Space::CARD)
            .rounded(Radius::PANEL)
            .bg(Surface::Chrome.background(cx))
            .border_1()
            .border_color(cx.theme().border.opacity(0.62))
            .relative()
            .child(
                input_field(
                    &self.search,
                    "trial-settings-search",
                    Input::new(&self.search)
                        .id("trial-settings-search")
                        .accessibility_id("trial.settings.search")
                        .aria_label(search_label)
                        .prefix(IconName::Search)
                        .cleanable(true),
                    true,
                    window,
                    cx,
                )
                .on_mouse_down_out(cx.listener(
                    move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                        if event.button == MouseButton::Left && search_focus.is_focused(window) {
                            this.background_focus.focus(window, cx);
                        }
                    },
                )),
            )
            .child(
                div()
                    .px(Space::CONTROL)
                    .pt_2()
                    .pb_1()
                    .opacity(context_opacity)
                    .caption()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.english { "SETTINGS" } else { "设置" }),
            );
        if !visible.is_empty() {
            let nav_items: Vec<_> = visible
                .iter()
                .map(|&&(section, id, icon, zh, en, _)| (section, id, icon, self.label(zh, en)))
                .collect();
            sidebar = sidebar.child(
                self.vertical_nav_list(
                    "trial-settings-section-indicator",
                    nav_items,
                    visible[selected].0,
                    window,
                    cx,
                    Self::select_section,
                )
                .opacity(context_opacity),
            );
        }
        let section_t = if cx.reduce_motion() {
            1.0
        } else {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(self.section_started)
                .as_secs_f32();
            let t = motion::ease_enter(elapsed / 0.185);
            if t < 1.0 {
                window.request_animation_frame();
            }
            t
        };
        let section_alpha = (0.25 + 0.75 * section_t) * context_opacity;
        let section_scroll_id = match active.map(|item| item.0) {
            Some(Appearance) => "settings-scroll-appearance",
            Some(Language) => "settings-scroll-language",
            Some(Output) => "settings-scroll-output",
            Some(Tasks) => "settings-scroll-tasks",
            Some(Activity) => "settings-scroll-activity",
            Some(Cli) => "settings-scroll-cli",
            Some(About) => "settings-scroll-about",
            None => "settings-scroll-empty",
        };
        let settings_scroll = scroll_handle(section_scroll_id, window, cx);
        let mut content = div()
            .id("trial-settings-content")
            .track_scroll(&settings_scroll)
            .flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .gap(Space::CARD)
            .p(Space::SECTION)
            .overflow_y_scroll();
        if let Some(&(section, _, _, zh, en, _)) = active {
            content = content.child(div().heading().child(if self.english { en } else { zh }));
            content = match section {
                Appearance => content.child(self.appearance_content(window, cx)).child(self.typography_content(window,cx)),
                Tasks => content.child(self.task_content(window,cx)),
                Language => content.child(self.language_content(window,cx)),
                Output => content.child(self.output_content(window, cx)),
                Activity => content.child(self.activity_content(window, cx)),
                Cli => content.child(self.cli_content(window, cx)),
                About => content
                    .child(div().heading().child(concat!("FFCraft ", env!("CARGO_PKG_VERSION"))))
                    .child(selectable_text(
                        "settings-about-desc",
                        if self.english {
                            "A desktop tool for converting and compressing video, audio and images with the built-in libff engine."
                        } else {
                            "使用内置 libff 引擎转换和压缩视频、音频与图片的桌面工具。"
                        },
                    ))
                    .child(selectable_text(
                        "settings-about-author",
                        if self.english {
                            "Author · brealin"
                        } else {
                            "作者 · brealin"
                        },
                    )),
            };
            if !self.feedback.text(self.english).is_empty() {
                content = content.child(div().caption().child(selectable_text(
                    "settings-feedback-text",
                    self.feedback.text(self.english).to_owned(),
                )));
            }
        } else {
            content = content.child(if self.english {
                "No matching settings"
            } else {
                "没有匹配的设置"
            });
        }
        div()
            .track_focus(&self.background_focus)
            .flex()
            .w_full()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(sidebar)
            .child(div().w(px(1.)).m_3().bg(cx.theme().border.opacity(0.6)))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(content.opacity(section_alpha))
                    .child(scroll_edges(
                        settings_scroll.clone(),
                        Surface::Sheet
                            .background(cx)
                            .as_solid()
                            .unwrap_or(cx.theme().colors.list),
                    ))
                    .vertical_scrollbar(&settings_scroll),
            )
    }
}

impl TrialWorkspace {
    fn open_input_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sheet(sheet::Content::Summary, window, cx);
    }

    fn summary_content(&self, cx: &App) -> Div {
        let rows = self.rows.iter().filter(|r| r.mode == self.mode);
        let mut count = 0;
        let mut included = 0;
        let mut duration = 0.;
        let mut bytes = 0_u64;
        let mut video = 0;
        let mut folders = HashSet::new();
        for row in rows {
            count += 1;
            included += usize::from(row.included);
            duration += row.info.duration;
            bytes = bytes.saturating_add(row.info.bytes);
            video += usize::from(row.info.has_video);
            if let Some(folder) = &row.folder {
                folders.insert(folder);
            }
        }
        let tr = |zh, en| self.text(zh, en);
        let image = self.mode == Mode::Image;
        let grid = div()
            .grid()
            .grid_cols(2)
            .gap(Space::CONTROL)
            .child(Self::detail_item(
                tr("输入文件", "Input files"),
                count.to_string(),
                cx,
            ))
            .child(Self::detail_item(
                tr("参与处理", "Included"),
                included.to_string(),
                cx,
            ))
            .child(Self::detail_item(
                tr("源文件总大小", "Total source size"),
                file_size(bytes),
                cx,
            ))
            .child(Self::detail_item(
                tr("文件夹任务", "Source folders"),
                folders.len().to_string(),
                cx,
            ));
        if image {
            grid.child(Self::detail_item(
                tr("图片", "Images"),
                count.to_string(),
                cx,
            ))
        } else if self.mode == Mode::Pdf {
            let total_pages: usize = self
                .rows
                .iter()
                .filter(|r| r.mode == Mode::Pdf)
                .map(|r| r.info.pdf_pages.max(usize::from(!r.info.is_pdf)))
                .sum();
            grid.child(Self::detail_item(
                tr("PDF / 图片", "PDF / Images"),
                count.to_string(),
                cx,
            ))
            .child(Self::detail_item(
                tr("总页数", "Total pages"),
                total_pages.to_string(),
                cx,
            ))
        } else {
            grid.child(Self::detail_item(
                tr("视频 / 纯音频", "Video / audio only"),
                format!("{video} / {}", count - video),
                cx,
            ))
            .child(Self::detail_item(
                tr("累计时长", "Total duration"),
                timecode(duration),
                cx,
            ))
        }
    }

    fn media_summary(&self, row: &Row) -> String {
        let mut fields = Vec::new();
        if row.info.is_pdf {
            fields.push(if self.english {
                format!("{} pages", row.info.pdf_pages)
            } else {
                format!("{} 页", row.info.pdf_pages)
            });
            if !row.info.pdf_version.is_empty() {
                fields.push(format!("PDF {}", row.info.pdf_version));
            }
            if row.info.width > 0 && row.info.height > 0 {
                fields.push(format!("{}×{} pt", row.info.width, row.info.height));
            }
            fields.push(file_size(row.info.bytes));
            return fields.join("  ·  ");
        }
        if row.info.has_video {
            fields.push(format!("{} × {}", row.info.width, row.info.height));
        }
        for codec in [&row.info.video_codec, &row.info.audio_codec] {
            if !codec.is_empty() {
                fields.push(codec.to_uppercase());
            }
        }
        if row.info.duration > 0. {
            fields.push(timecode(row.info.duration));
        }
        fields.push(file_size(row.info.bytes));
        fields.join("  ·  ")
    }

    fn file_name_view(
        &self,
        row: &Row,
        detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = row.id;
        let editing = self.editing_name == Some(id);
        let location = if detail {
            "trial-details-rename"
        } else {
            "trial-card-rename"
        };
        let amount = motion::value(
            (location, id.to_string()),
            f32::from(editing),
            motion::ROW,
            window,
            cx,
        );
        let emphasis = focus_emphasis(
            (
                if detail {
                    "details-rename-focus"
                } else {
                    "row-rename-focus"
                },
                id.to_string(),
            ),
            editing && self.name_input.read(cx).focus_handle(cx).is_focused(window),
            window,
            cx,
        );
        let rest = if detail { 24. } else { 20. };
        let height = motion::value(
            (
                if detail {
                    "details-name-height"
                } else {
                    "row-name-height"
                },
                id.to_string(),
            ),
            if editing && self.name_error.is_some() {
                52.
            } else if editing {
                32.
            } else {
                rest
            },
            motion::ROW,
            window,
            cx,
        );
        let shell = div()
            .relative()
            .min_w_0()
            .w_full()
            .h(px(height))
            .overflow_hidden();
        let filename = row
            .input
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let name_id = if detail {
            "trial-details-name"
        } else {
            "trial-row-name"
        };
        let name = div().absolute().inset_0().opacity(1. - amount).child(
            div()
                .id((name_id, id))
                .role(Role::Label)
                .accessibility_id(format!("{name_id}.{id}"))
                .aria_label(filename.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .child(filename)
                .on_click(
                    cx.listener(move |this, e: &gpui_kit::ClickEvent, window, cx| {
                        if e.click_count() == 2 {
                            cx.stop_propagation();
                            this.edit_name(id, window, cx);
                        }
                    }),
                ),
        );
        let shell = shell.when(!editing || amount < 1., |el| el.child(name));
        if editing {
            let input = Input::new(&self.name_input)
                .id("trial-file-name-edit")
                .accessibility_id("trial.file-name-edit")
                .aria_label(self.text(
                    "重命名源文件（保留扩展名）",
                    "Rename source file (keep extension)",
                ));
            shell.child(
                div()
                    .relative()
                    .opacity(amount)
                    .capture_action(cx.listener(
                        |this, _: &gpui_kit::component::input::Escape, window, cx| {
                            this.editing_name = None;
                            if let Some(details) = &this.details {
                                details.heading_focus.focus(window, cx);
                            } else {
                                this.focus.focus(window, cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        },
                    ))
                    .child(field_surface(
                        location,
                        input.appearance(false).w_full().min_w_0(),
                        true,
                        emphasis,
                        cx,
                    ))
                    .when_some(self.name_error.clone(), |el, error| {
                        el.child(div().caption().text_color(cx.theme().danger).child(error))
                    }),
            )
        } else if amount > 0. {
            // Keep only the surface during exit so the released editor cannot intercept focus.
            let stem = row
                .input
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let snapshot = div()
                .h(px(32.))
                .flex()
                .items_center()
                .px(Space::CONTROL)
                .child(stem);
            shell.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(amount)
                    .child(field_surface(location, snapshot, false, emphasis, cx)),
            )
        } else {
            shell
        }
    }

    fn reveal_button(
        &self,
        id: &'static str,
        row: u64,
        path: &std::path::Path,
        output: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Button {
        let label = if output {
            self.text("定位导出文件", "Show exported file")
        } else {
            self.text("定位源文件", "Show source file")
        };
        let path = path.to_owned();
        ui_button::button((id, row))
            .ghost()
            .compact()
            .h(px(24.))
            .icon(IconName::FolderOpen)
            .accessibility_id(format!("{id}.{row}"))
            .accessibility_label(label)
            .tooltip(format!("{label} · {}", core::display_path(&path)))
            .when(!compact, |button| {
                button
                    .secondary()
                    .border_1()
                    .rounded(Radius::CONTROL)
                    .px(px(8.))
                    .caption()
                    .label(label)
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                #[cfg(not(windows))]
                cx.reveal_path(&path);
                #[cfg(windows)]
                {
                    let path = path.clone();
                    cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move { ffcraft_windows_process::reveal_file(&path) })
                            .await;
                        if let Err(error) = result {
                            let _ = this.update(cx, |this, cx| {
                                this.notice = UiMessage::translated(
                                    format!("定位文件失败：{error}"),
                                    format!("Could not show file: {error}"),
                                );
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }
            }))
    }

    fn detail_path(label: &'static str, value: String, app: &App) -> Div {
        div()
            .p(Space::CONTROL)
            .rounded(Radius::CONTROL)
            .bg(app.theme().background.opacity(0.42))
            .child(
                div()
                    .caption()
                    .text_color(app.theme().muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .body_text()
                    .whitespace_normal()
                    .child(selectable_text(stable_hint_id("detail-path", label), value)),
            )
    }
    fn detail_item(label: &'static str, value: String, app: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .min_w_0()
            .p(Space::CONTROL)
            .rounded(Radius::CONTROL)
            .bg(app.theme().background.opacity(0.42))
            .child(
                div()
                    .caption()
                    .text_color(app.theme().muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .body_text()
                    .min_w_0()
                    .whitespace_normal()
                    .child(selectable_text(stable_hint_id("detail-item", label), value)),
            )
    }
    pub(super) fn open_details(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.open_details_on_tab(id, DetailTab::Overview, window, cx);
    }

    pub(super) fn open_details_on_tab(
        &mut self,
        id: u64,
        tab: DetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        gpui_kit::base::apply_system_reduce_motion(cx);
        let row_ref = self.rows.iter().find(|r| r.id == id);
        let origin_focus = row_ref
            .and_then(|r| r.geometry.focus.get())
            .cloned()
            .unwrap_or_else(|| self.focus.clone());
        let source_rect = row_ref.map(|r| r.geometry.frame.get()).filter(|rect| {
            rect.size.width > gpui_kit::px(4.)
                && rect.size.height > gpui_kit::px(4.)
                && self.detail_row_visible(id, window)
        });
        let modal_focus = cx.focus_handle();
        let heading_focus = cx.focus_handle();
        heading_focus.focus(window, cx);
        TextSelection::clear(window, cx);
        self.detail_tab = tab;
        self.detail_tab_started = cx.background_executor().now() - Duration::from_secs(1);
        self.detail_tab_dir = 1;
        self.details = Some(DetailsMotion {
            id,
            started: cx.background_executor().now(),
            from: 0.,
            closing: false,
            reduce_motion: cx.reduce_motion(),
            source_rect,
            origin_focus,
            modal_focus,
            heading_focus,
            selection_scope: TextSelectionScopeId::new(),
        });
        self.inspect_row_metadata(id, window, cx);
        cx.notify();
    }

    pub(super) fn detail_row_visible(&self, id: u64, window: &Window) -> bool {
        let Some(index) = self
            .filtered_queue()
            .1
            .iter()
            .position(|&i| self.rows[i].id == id)
        else {
            return false;
        };
        let scroll = self.queue_scroll.0.borrow().base_handle.clone();
        let viewport = scroll.bounds();
        let top = viewport.top() + scroll.offset().y + px(QUEUE_SLOT_HEIGHT) * index;
        let slot = Rect::new(
            point(viewport.left(), top),
            size(viewport.size.width, px(QUEUE_SLOT_HEIGHT)),
        );
        slot.intersects(&viewport)
            && slot.intersects(&Rect::new(Default::default(), window.viewport_size()))
    }

    pub(super) fn close_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        gpui_kit::base::apply_system_reduce_motion(cx);
        let Some(id) = self.details.as_ref().map(|s| s.id) else {
            return;
        };
        let fresh_rect = self
            .rows
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.geometry.frame.get())
            .filter(|rect| {
                rect.size.width > gpui_kit::px(4.)
                    && rect.size.height > gpui_kit::px(4.)
                    && self.detail_row_visible(id, window)
            });
        let reduce_motion = cx.reduce_motion();
        let Some(state) = self.details.as_mut() else {
            return;
        };
        if state.closing {
            return;
        }
        let now = cx.background_executor().now();
        state.from = state.progress(now);
        state.started = now;
        state.closing = true;
        state.reduce_motion = reduce_motion;
        state.source_rect = fresh_rect;
        self.cancel_meta_inspector_tasks();
        cx.notify();
    }

    fn details_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let state = self.details.as_ref()?;
        let id = state.id;
        let now = cx.background_executor().now();
        let progress = state.progress(now);
        if state.closing && progress <= 0. {
            let state = self.details.take()?;
            TextSelection::clear(window, cx);
            if self.detail_row_visible(id, window) {
                state.origin_focus.focus(window, cx);
                if !cx.reduce_motion() {
                    self.details_landing_echo = Some((id, now));
                }
            } else {
                self.focus.focus(window, cx);
            }
            cx.notify();
            return None;
        }
        if progress < 1. || state.closing {
            window.request_animation_frame();
        }
        let Some(row) = self.rows.iter().find(|row| row.id == id) else {
            self.details = None;
            return None;
        };
        let alpha = 1.0_f32;
        let english = self.english;
        let path = core::display_path(&row.input);
        let thumbnail = row.thumbnail.clone();
        let info = row.info.clone();
        let included = if row.included {
            if english { "Included" } else { "已选中" }
        } else if english {
            "Excluded"
        } else {
            "已排除"
        };
        let scope = if row.folder.is_some() {
            if english {
                "Shared folder"
            } else {
                "文件夹共享"
            }
        } else if english {
            "Selected file"
        } else {
            "当前文件"
        };
        let (status_label, status_track) = self.progress_elements(row, true, window, cx);
        let label_slot = status_label.w_full().h(px(24.)).flex_shrink_0();
        let track_slot = status_track.w_full().h(px(4.)).flex_shrink_0();
        let output =
            if let RowState::Finished(Outcome::Completed { output, bytes, .. }) = &row.state {
                Some((output.clone(), *bytes))
            } else {
                None
            };
        let result = match &row.state {
            RowState::Finished(Outcome::Completed { warning, .. }) => warning.clone(),
            RowState::Finished(Outcome::Failed(error)) => Some(error.clone()),
            RowState::Finished(Outcome::Cancelled) => Some(self.text("已取消", "Cancelled").into()),
            _ => None,
        };
        let title = if english {
            "Media & Privacy Details"
        } else {
            "媒体详情与隐私审查"
        };
        let path_label = self.text("源文件位置", "Source location");
        let report_for_row = self
            .meta_inspector
            .report
            .as_ref()
            .filter(|_| self.meta_inspector.target_id == Some(id))
            .cloned();
        let sensitive_count = report_for_row.as_ref().map_or(0, |r| r.sensitive_count);
        let has_gps = report_for_row.as_ref().is_some_and(|r| r.has_gps);

        let editor = self
            .file_name_view(row, true, window, cx)
            .text_size(px(15.))
            .line_height(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .into_any_element();
        let detail_scroll_key: (&'static str, u64) = (
            "detail-scroll",
            (id << 1) | u64::from(matches!(self.detail_tab, DetailTab::Metadata)),
        );
        let detail_scroll = window
            .use_keyed_state(detail_scroll_key, cx, |_, _| gpui_kit::ScrollHandle::new())
            .read(cx)
            .clone();

        // Smooth localized tab switch motion inside dialog body
        let dtab_elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.detail_tab_started)
            .as_secs_f32();
        let dtab_dur = if cx.reduce_motion() { 0.110 } else { 0.160 };
        let dtab_t = motion::ease_enter((dtab_elapsed / dtab_dur).clamp(0.0, 1.0));
        if dtab_t < 1.0 {
            window.request_animation_frame();
        }
        let dtab_shift = if cx.reduce_motion() {
            px(0.)
        } else {
            px(5.0 * f32::from(self.detail_tab_dir) * (1.0 - dtab_t))
        };
        let dtab_opacity = 0.86 + 0.14 * dtab_t;

        let active_detail_tab = self.detail_tab;
        let tab_items = vec![
            (
                DetailTab::Overview,
                ui_button::button("dtab-overview")
                    .label(self.text("专业媒体信息", "Technical Details")),
            ),
            (
                DetailTab::Metadata,
                ui_button::button("dtab-meta").child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(5.))
                        .child(self.text("隐私与元数据", "Privacy & Metadata"))
                        .when(sensitive_count > 0, |el| {
                            let badge_bg = if has_gps {
                                cx.theme().danger
                            } else {
                                cx.theme().warning
                            };
                            el.child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded_full()
                                    .text_size(px(10.))
                                    .line_height(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(badge_bg)
                                    .text_color(gpui_kit::white())
                                    .child(sensitive_count.to_string()),
                            )
                        }),
                ),
            ),
        ];
        let tab_bar = self.draggable_segments(
            ("trial-detail-tabs", 2),
            tab_items,
            active_detail_tab,
            window,
            cx,
            |this, tab, window, cx| {
                if this.detail_tab != tab {
                    this.detail_tab_dir = if tab == DetailTab::Metadata { 1 } else { -1 };
                    this.detail_tab = tab;
                    this.detail_tab_started = cx.background_executor().now();
                    if tab == DetailTab::Metadata
                        && let Some(det_id) = this.details.as_ref().map(|d| d.id)
                    {
                        this.inspect_row_metadata(det_id, window, cx);
                    }
                    cx.notify();
                }
            },
        );

        let image = row.mode == Mode::Image;
        let is_pdf = row.info.is_pdf;
        let bg = cx.theme().background;
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let card_color = Surface::Sheet.background(cx);
        let sub_bg = cx.theme().muted.opacity(0.32);
        let fallback = if info.has_video {
            IconName::FileVideoCamera
        } else {
            IconName::FileMusic
        };
        let row_missing_image = thumbnail.is_none();
        let swapped_orient = report_for_row
            .as_ref()
            .and_then(|r| r.orientation)
            .is_some_and(|o| matches!(o, 5..=8));
        let (thumb_src_w, thumb_src_h) = if swapped_orient {
            (info.height, info.width)
        } else {
            (info.width, info.height)
        };
        let inner_w = 180.0_f32;
        let inner_h = 128.0_f32;
        let (disp_w, disp_h) = if (is_pdf || image) && thumb_src_w > 0 && thumb_src_h > 0 {
            let sw = thumb_src_w as f32;
            let sh = thumb_src_h as f32;
            let scale = (inner_w / sw).min(inner_h / sh);
            ((sw * scale).max(1.0), (sh * scale).max(1.0))
        } else {
            (inner_w, inner_h)
        };
        let is_processing = matches!(row.state, RowState::Running | RowState::Queued);
        if is_processing && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let resolve_progress = match row.state {
            RowState::Running => row.progress as f32,
            RowState::Queued => 0.03,
            _ => 1.0,
        };
        let resolve_elapsed = now
            .saturating_duration_since(self.run_started)
            .as_secs_f32();
        let dark = cx.theme().mode.is_dark();
        let preview = div()
            .relative()
            .w(px(184.))
            .h(px(132.))
            .p(px(1.))
            .rounded(Radius::PANEL)
            .border_1()
            .border_color(border)
            .bg(bg)
            .overflow_hidden()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .when_some(thumbnail.clone(), |el, source| {
                el.child(
                    img(source)
                        .w(px(disp_w))
                        .h(px(disp_h))
                        .rounded(Radius::CONTROL)
                        .object_fit(if is_pdf || image {
                            ObjectFit::Fill
                        } else {
                            ObjectFit::Cover
                        })
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(fallback).size(px(28.)))
                                .into_any_element()
                        }),
                )
            })
            .when(row_missing_image, |el| {
                el.child(Icon::new(fallback).size(px(30.)))
            })
            .when(is_processing, |el| {
                let pct = (resolve_progress * 100.0).round() as u32;
                let badge_label = if matches!(row.state, RowState::Queued) {
                    self.text("排队中", "Queued").to_owned()
                } else if english {
                    format!("Resolving {pct}%")
                } else {
                    format!("处理中 {pct}%")
                };
                el.child(crate::ai_effects::dot_noise_resolve_overlay(
                    crate::ai_effects::DotNoiseStyle {
                        progress: resolve_progress,
                        elapsed_secs: resolve_elapsed,
                        seed: id,
                        radius: 9.0,
                        dark,
                        accent: cx.theme().primary,
                        reduce_motion: cx.reduce_motion(),
                    },
                ))
                .child(
                    div()
                        .absolute()
                        .right(px(6.))
                        .bottom(px(6.))
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(if dark {
                            gpui_kit::Hsla::from(gpui_kit::rgb(0x0f141e)).opacity(0.84)
                        } else {
                            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff)).opacity(0.90)
                        })
                        .border_1()
                        .border_color(cx.theme().primary.opacity(0.45))
                        .text_size(scaled_px(10.5))
                        .line_height(scaled_px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if dark {
                            cx.theme().sidebar_primary_foreground
                        } else {
                            cx.theme().primary
                        })
                        .child(badge_label),
                )
            });

        let summary = self.media_summary(row);
        let drawer_filename = row
            .input
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let drawer_summary = summary.clone();
        let drawer_thumb = self.thumbnail(row, cx);
        let metadata_line = div()
            .w_full()
            .caption()
            .text_color(muted)
            .child(selectable_text(("detail-summary-line", id), summary));

        let meta_sticky_footer = if active_detail_tab == DetailTab::Metadata {
            self.detail_metadata_footer(id, window, cx)
        } else {
            None
        };

        let tab_body = if active_detail_tab == DetailTab::Metadata {
            self.detail_metadata_tab(id, row, window, cx)
        } else {
            let app = &**cx;
            let section_card = |heading: &'static str| {
                div()
                    .flex()
                    .flex_col()
                    .gap(Space::CONTROL)
                    .p(Space::CARD)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(border.opacity(0.65))
                    .bg(sub_bg)
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(heading),
                    )
            };

            let mut overview_body = div().flex().flex_col().gap(Space::CARD).w_full().min_w_0();

            // 1. Hero row: thumbnail + name/status/paths
            overview_body = overview_body.child(
                div()
                    .flex()
                    .gap(Space::CARD)
                    .min_w_0()
                    .child(
                        div()
                            .relative()
                            .w(px(184.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(Space::TIGHT)
                            .child(preview)
                            .child(label_slot)
                            .child(track_slot)
                            .when(!image && !is_pdf && !state.closing, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .w_full()
                                        .h(px(132.))
                                        .child(self.playback_button(row, true, cx)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .gap(Space::TIGHT)
                            .child(editor)
                            .child(metadata_line)
                            .child(
                                div()
                                    .opacity(alpha)
                                    .flex()
                                    .items_center()
                                    .gap(Space::TIGHT)
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(Self::detail_path(path_label, path, app)),
                                    )
                                    .child(self.reveal_button(
                                        "trial.reveal-source",
                                        id,
                                        &row.input,
                                        false,
                                        true,
                                        cx,
                                    )),
                            )
                            .when_some(output, |el, (out_path, out_bytes)| {
                                let (delta_text, pct) =
                                    format_size_delta(row.info.bytes, out_bytes);
                                let cmp_path = out_path.clone();
                                el.child(
                                    div()
                                        .opacity(alpha)
                                        .flex()
                                        .items_center()
                                        .gap(Space::TIGHT)
                                        .child(div().min_w_0().flex_1().child(Self::detail_path(
                                            self.text("导出位置", "Export location"),
                                            core::display_path(&out_path),
                                            app,
                                        )))
                                        .when(out_bytes > 0, |r| {
                                            r.child(
                                                div()
                                                    .caption()
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded_full()
                                                    .bg(if pct < 0 {
                                                        cx.theme().success.opacity(0.14)
                                                    } else if pct > 5 {
                                                        cx.theme().warning.opacity(0.16)
                                                    } else {
                                                        cx.theme().muted.opacity(0.6)
                                                    })
                                                    .text_color(if pct < 0 {
                                                        cx.theme().success
                                                    } else if pct > 5 {
                                                        cx.theme().warning
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    })
                                                    .flex_none()
                                                    .child(delta_text),
                                            )
                                        })
                                        .when(row.mode != Mode::Pdf, |r| {
                                            r.child(
                                                ui_button::compact_action(
                                                    ("trial-details-compare", id),
                                                    Treatment::Secondary,
                                                    cx,
                                                )
                                                .h(px(24.))
                                                .px(px(7.))
                                                .caption()
                                                .label(self.text("对比回放", "Compare"))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.open_compare_in_theater(
                                                            id,
                                                            cmp_path.clone(),
                                                            out_bytes,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            )
                                        })
                                        .child(self.reveal_button(
                                            "trial.details.reveal-output",
                                            id,
                                            &out_path,
                                            true,
                                            true,
                                            cx,
                                        )),
                                )
                            }),
                    ),
            );

            // 2. Quick privacy warning banner if GPS / sensitive EXIF detected
            if let Some(meta) = report_for_row.as_ref()
                && meta.sensitive_count > 0
            {
                let accent = if meta.has_gps {
                    cx.theme().danger
                } else {
                    cx.theme().warning
                };
                let banner_msg = if let Some(gps) = meta.gps_summary.as_deref() {
                    if english {
                        format!(
                            "Sensitive GPS location ({gps}) and {} privacy tags detected.",
                            meta.sensitive_count
                        )
                    } else {
                        format!(
                            "检测到高敏 GPS 经纬度（{gps}）及共 {} 项隐私元数据。",
                            meta.sensitive_count
                        )
                    }
                } else if english {
                    format!(
                        "{} privacy metadata tags detected (camera, lens, timestamp, or author).",
                        meta.sensitive_count
                    )
                } else {
                    format!(
                        "检测到 {} 项敏感元数据（设备型号、镜头、拍摄时间或作者信息）。",
                        meta.sensitive_count
                    )
                };
                overview_body = overview_body.child(
                    div()
                        .opacity(alpha)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::CONTROL)
                        .px(Space::CARD)
                        .py(Space::CONTROL)
                        .rounded(Radius::CONTROL)
                        .border_1()
                        .border_color(accent.opacity(0.45))
                        .bg(accent.opacity(0.08))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::TIGHT)
                                .min_w_0()
                                .flex_1()
                                .child(div().size(px(8.)).rounded_full().flex_none().bg(accent))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .caption()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(accent)
                                        .whitespace_normal()
                                        .child(selectable_text(
                                            ("detail-privacy-banner", id),
                                            banner_msg,
                                        )),
                                ),
                        )
                        .child(
                            ui_button::compact_action(
                                "detail-jump-privacy",
                                Treatment::Secondary,
                                cx,
                            )
                            .flex_shrink_0()
                            .caption()
                            .label(self.text("查看并脱敏 →", "Inspect & scrub →"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.detail_tab_dir = 1;
                                this.detail_tab = DetailTab::Metadata;
                                this.detail_tab_started = cx.background_executor().now();
                                cx.notify();
                            })),
                        ),
                );
            }

            // 3. Container / General Overview Card
            let mut general_grid = div().grid().grid_cols(3).gap(Space::CONTROL).min_w_0();
            let format_display = if !info.format_long_name.is_empty() {
                info.format_long_name.clone()
            } else if !info.format_name.is_empty() {
                info.format_name.to_uppercase()
            } else {
                row.input
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("—")
                    .to_ascii_uppercase()
            };
            general_grid = general_grid
                .child(Self::detail_item(
                    self.text("容器 / 格式", "Format"),
                    format_display,
                    app,
                ))
                .child(Self::detail_item(
                    self.text("文件大小", "File size"),
                    file_size(info.bytes),
                    app,
                ))
                .child(Self::detail_item(
                    self.text("处理范围", "Scope"),
                    format!("{included} · {scope}"),
                    app,
                ));
            if !image && !is_pdf {
                let overall_kbps = if info.overall_bit_rate > 0 {
                    format!("{:.0} kb/s", info.overall_bit_rate as f64 / 1000.0)
                } else if info.duration > 0. {
                    format!("{:.0} kb/s", info.bytes as f64 * 0.008 / info.duration)
                } else {
                    "—".into()
                };
                general_grid = general_grid
                    .child(Self::detail_item(
                        self.text("总时长", "Duration"),
                        timecode(info.duration),
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("平均总码率", "Overall bitrate"),
                        overall_kbps,
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("流与章节", "Streams & chapters"),
                        format!(
                            "{}A / {}S / {} Ch",
                            info.audio_tracks.len(),
                            info.subtitle_tracks.len(),
                            info.chapter_count
                        ),
                        app,
                    ));
            }
            overview_body = overview_body.child(
                section_card(self.text("容器与总体概览", "Container & Overview"))
                    .opacity(alpha)
                    .child(general_grid),
            );

            // 4. PDF Details OR Video/Image Stream Details
            if is_pdf {
                let w_mm = f64::from(info.width) * 25.4 / 72.0;
                let h_mm = f64::from(info.height) * 25.4 / 72.0;
                let pdf_grid = div()
                    .grid()
                    .grid_cols(2)
                    .gap(Space::CONTROL)
                    .min_w_0()
                    .child(Self::detail_item(
                        self.text("总页数", "Pages"),
                        row.info.pdf_pages.to_string(),
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("PDF 规范版本", "PDF version"),
                        if row.info.pdf_version.is_empty() {
                            "PDF".into()
                        } else {
                            format!("PDF {}", row.info.pdf_version)
                        },
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("首页物理尺寸", "First page dimensions"),
                        format!(
                            "{} × {} pt ({:.0} × {:.0} mm)",
                            info.width, info.height, w_mm, h_mm
                        ),
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("内嵌图像对象", "Embedded images"),
                        row.info.pdf_embedded_images.to_string(),
                        app,
                    ));
                overview_body = overview_body.child(
                    section_card(self.text("PDF 文档结构", "PDF Document"))
                        .opacity(alpha)
                        .child(pdf_grid),
                );
            } else if info.has_video {
                let mut vgrid = div().grid().grid_cols(3).gap(Space::CONTROL).min_w_0();
                vgrid = vgrid
                    .child(Self::detail_item(
                        self.text("分辨率", "Dimensions"),
                        format!("{} × {}", info.width, info.height),
                        app,
                    ))
                    .child(Self::detail_item(
                        if image {
                            self.text("图像编码", "Image codec")
                        } else {
                            self.text("视频编码", "Video codec")
                        },
                        if info.video_codec.is_empty() {
                            "—".into()
                        } else {
                            info.video_codec.to_uppercase()
                        },
                        app,
                    ))
                    .child(Self::detail_item(
                        self.text("像素格式 / 色深", "Pixel format / Depth"),
                        if info.video_pixel_format.is_empty() {
                            if info.has_alpha {
                                self.text("含透明通道 (RGBA)", "RGBA (Alpha)").into()
                            } else {
                                "—".into()
                            }
                        } else if info.video_bit_depth > 0 {
                            format!("{} ({}-bit)", info.video_pixel_format, info.video_bit_depth)
                        } else {
                            info.video_pixel_format.clone()
                        },
                        app,
                    ));
                if !image {
                    vgrid = vgrid
                        .child(Self::detail_item(
                            self.text("帧率", "Frame rate"),
                            if info.fps > 0.01 {
                                format!("{:.3} fps", info.fps)
                            } else {
                                "—".into()
                            },
                            app,
                        ))
                        .child(Self::detail_item(
                            self.text("视频流码率", "Video bitrate"),
                            if info.video_bit_rate > 0 {
                                format!("{:.0} kb/s", info.video_bit_rate as f64 / 1000.0)
                            } else {
                                "—".into()
                            },
                            app,
                        ))
                        .child(Self::detail_item(
                            self.text("总帧数 / SAR", "Frames / SAR"),
                            format!(
                                "{} · {}",
                                if info.video_frames > 0 {
                                    info.video_frames.to_string()
                                } else {
                                    "—".into()
                                },
                                if info.video_sar.is_empty() {
                                    "1:1"
                                } else {
                                    &info.video_sar
                                }
                            ),
                            app,
                        ));
                    let color_parts: Vec<&str> = [
                        info.video_color_space.as_str(),
                        info.video_color_primaries.as_str(),
                        info.video_color_transfer.as_str(),
                        info.video_color_range.as_str(),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                    if !color_parts.is_empty() {
                        vgrid = vgrid.child(Self::detail_item(
                            self.text("色彩空间 / HDR 曲线", "Colorimetry / Transfer"),
                            color_parts.join(" · "),
                            app,
                        ));
                    }
                } else {
                    if !info.icon_sizes.is_empty() {
                        let list = info
                            .icon_sizes
                            .iter()
                            .map(|s| format!("{s}px"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        vgrid = vgrid.child(Self::detail_item(
                            self.text("图标集包含尺寸", "Icon pack sizes"),
                            list,
                            app,
                        ));
                    }
                    if let Some(meta) = report_for_row.as_ref() {
                        if let Some(cam) = meta.camera_summary.as_deref() {
                            vgrid = vgrid.child(Self::detail_item(
                                self.text("拍摄设备与参数", "Camera & Exposure"),
                                cam.to_owned(),
                                app,
                            ));
                        }
                        if meta.has_icc_profile {
                            vgrid = vgrid.child(Self::detail_item(
                                self.text("色彩配置", "Color profile"),
                                self.text("内嵌 ICC 配置文件", "Embedded ICC Profile")
                                    .into(),
                                app,
                            ));
                        }
                    }
                }
                overview_body = overview_body.child(
                    section_card(if image {
                        self.text("图像技术参数", "Image Technical Details")
                    } else {
                        self.text("视频流技术参数", "Video Stream Details")
                    })
                    .opacity(alpha)
                    .child(vgrid),
                );
            }

            // 5. Audio Tracks List
            if !info.audio_tracks.is_empty() {
                let mut tracks_col = div().flex().flex_col().gap(Space::TIGHT).min_w_0();
                for tr in &info.audio_tracks {
                    let layout = tr.channel_layout.as_deref().unwrap_or(match tr.channels {
                        1 => "Mono",
                        2 => "Stereo",
                        6 => "5.1",
                        8 => "7.1",
                        _ => "Multi",
                    });
                    let mut desc = vec![
                        tr.codec.to_uppercase(),
                        format!("{} ({} ch)", layout, tr.channels),
                        format!("{} Hz", tr.sample_rate),
                    ];
                    if let Some(sf) = tr.sample_format.as_deref() {
                        desc.push(sf.to_owned());
                    }
                    if tr.bit_rate > 0 {
                        desc.push(format!("{:.0} kb/s", tr.bit_rate as f64 / 1000.0));
                    }
                    if let Some(lang) = tr.language.as_deref() {
                        desc.push(lang.to_owned());
                    }
                    if let Some(t) = tr.title.as_deref().filter(|s| !s.is_empty()) {
                        desc.push(t.to_owned());
                    }
                    tracks_col = tracks_col.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(Space::CONTROL)
                            .px(Space::CONTROL)
                            .py(px(6.))
                            .rounded(Radius::CONTROL)
                            .bg(app.theme().background.opacity(0.42))
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(muted)
                                    .child(format!("#{}", tr.index)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .body_text()
                                    .whitespace_normal()
                                    .child(selectable_text(
                                        ("detail-audio-track", tr.index),
                                        desc.join(" · "),
                                    )),
                            ),
                    );
                }
                overview_body = overview_body.child(
                    section_card(self.text("音频轨道详情", "Audio Streams"))
                        .opacity(alpha)
                        .child(tracks_col),
                );
            }

            // 6. Subtitles & Chapters
            if !info.subtitle_tracks.is_empty() || !info.chapters.is_empty() {
                let mut extra_col = div().flex().flex_col().gap(Space::TIGHT).min_w_0();
                for st in &info.subtitle_tracks {
                    let label = format!(
                        "Sub #{} · {}{}{}",
                        st.index,
                        st.codec.to_uppercase(),
                        st.language
                            .as_deref()
                            .map(|l| format!(" · {l}"))
                            .unwrap_or_default(),
                        st.title
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .map(|t| format!(" · {t}"))
                            .unwrap_or_default(),
                    );
                    extra_col = extra_col.child(
                        div()
                            .px(Space::CONTROL)
                            .py(px(5.))
                            .rounded(Radius::CONTROL)
                            .bg(app.theme().background.opacity(0.42))
                            .caption()
                            .child(selectable_text(("detail-sub-track", st.index), label)),
                    );
                }
                for (idx, ch) in info.chapters.iter().take(24).enumerate() {
                    let ch_title = if ch.title.is_empty() {
                        format!("Chapter {}", idx + 1)
                    } else {
                        ch.title.clone()
                    };
                    extra_col = extra_col.child(
                        div()
                            .px(Space::CONTROL)
                            .py(px(5.))
                            .rounded(Radius::CONTROL)
                            .bg(app.theme().background.opacity(0.42))
                            .caption()
                            .child(selectable_text(
                                ("detail-chapter-row", idx),
                                format!(
                                    "Ch #{} · {} – {} · {}",
                                    idx + 1,
                                    timecode(ch.start_seconds),
                                    timecode(ch.end_seconds),
                                    ch_title
                                ),
                            )),
                    );
                }
                overview_body = overview_body.child(
                    section_card(self.text("字幕与章节标记", "Subtitles & Chapters"))
                        .opacity(alpha)
                        .child(extra_col),
                );
            }

            // 7. Result / Warning / Error if any
            if let Some(res_text) = result {
                overview_body = overview_body.child(
                    Self::detail_item(self.text("任务状态说明", "Execution note"), res_text, app)
                        .opacity(alpha),
                );
            }

            overview_body
        };

        let view = window.viewport_size();
        let width = px(780.).min(view.width - px(32.));
        let height = px(640.).min(view.height - px(40.));
        let target_rect = Rect::new(
            point((view.width - width) * 0.5, (view.height - height) * 0.5),
            size(width, height),
        );
        let title_focus = state.modal_focus.clone();
        let reduce_motion = cx.reduce_motion();
        let source_rect = (!reduce_motion).then_some(state.source_rect).flatten();
        let full_details_body = div()
            .w(width)
            .h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            // Fixed uniform top header (18px panel_heading, NEVER changes font size or height!)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(Space::CONTROL)
                    .px(px(18.))
                    .pt(px(16.))
                    .pb(Space::CONTROL)
                    .border_b_1()
                    .border_color(border.opacity(0.55))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(Space::CONTROL)
                            .child(
                                div()
                                    .id("trial-details-title")
                                    .role(Role::Heading)
                                    .aria_label(title)
                                    .track_focus(&state.heading_focus)
                                    .panel_heading()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(Space::TIGHT)
                                    .child(
                                        ui_button::compact_action(
                                            "trial-details-copy-report",
                                            Treatment::Secondary,
                                            cx,
                                        )
                                        .caption()
                                        .icon(IconName::Copy)
                                        .label(self.text("复制报告", "Copy report"))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if let Some(txt) = this
                                                    .rows
                                                    .iter()
                                                    .find(|r| r.id == id)
                                                    .map(|r| this.format_professional_report(r))
                                                {
                                                    cx.write_to_clipboard(
                                                        gpui_kit::ClipboardItem::new_string(txt),
                                                    );
                                                    this.notice = UiMessage::translated(
                                                        "已复制专业媒体与元数据报告",
                                                        "Copied technical & metadata report",
                                                    );
                                                    cx.notify();
                                                }
                                            }),
                                        ),
                                    )
                                    .child(
                                        ui_button::button("trial-details-close")
                                            .ghost()
                                            .icon(IconName::Close)
                                            .accessibility_id("trial.details.close")
                                            .accessibility_label(if english {
                                                "Close"
                                            } else {
                                                "关闭"
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_details(window, cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(tab_bar),
            )
            // Scrollable body viewport with visible vertical scrollbar hugging the right outer edge
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("trial-details-body")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&detail_scroll)
                            .px(px(18.))
                            .py(px(14.))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .left(dtab_shift)
                                    .opacity(dtab_opacity)
                                    .child(tab_body),
                            ),
                    )
                    .child(scroll_edges(
                        detail_scroll.clone(),
                        Surface::Sheet
                            .background(cx)
                            .as_solid()
                            .unwrap_or(cx.theme().colors.list),
                    ))
                    .vertical_scrollbar(&detail_scroll),
            )
            .when_some(meta_sticky_footer, |el, footer| el.child(footer));

        let editing_name = self.editing_name == Some(id);
        let owner = cx.weak_entity();
        let in_drawer_travel = source_rect.is_some() && progress < 0.995;
        let popup_container = if let Some(src) = source_rect.filter(|_| in_drawer_travel) {
            // True card-drawer pull-out & slide-back: the modal frame itself glides out of the
            // exact source card slot into center stage (and collapses all the way back into the
            // slot on close). Inner detail content fades out BEFORE the drawer narrows while the
            // real adaptive card face (thumbnail + title + summary) takes over seamlessly so text
            // is NEVER chopped or truncated mid-flight.
            let pull_x = motion::ease_decelerate(progress);
            let cur_x = motion::px_lerp(src.origin.x, target_rect.origin.x, pull_x);
            let cur_y = motion::px_lerp(src.origin.y, target_rect.origin.y, progress);
            let cur_w = motion::px_lerp(src.size.width, target_rect.size.width, progress);
            let cur_h = motion::px_lerp(src.size.height, target_rect.size.height, progress);
            let cur_radius = gpui_kit::px(7.0 + (10.0 - 7.0) * progress);
            let card_face_alpha = ((0.58 - progress) / 0.34).clamp(0.0, 1.0);
            let detail_alpha = if state.closing {
                ((progress - 0.50) / 0.38).clamp(0.0, 1.0)
            } else {
                ((progress - 0.30) / 0.44).clamp(0.0, 1.0)
            };
            let rim_highlight = (1.0 - progress).powf(0.8);
            let drawer_border = border.blend(cx.theme().primary.opacity(0.45 * rim_highlight));
            let drawer_box = div()
                .occlude()
                .absolute()
                .left(cur_x)
                .top(cur_y)
                .w(cur_w)
                .h(cur_h)
                .rounded(cur_radius)
                .bg(card_color)
                .border_1()
                .border_color(drawer_border)
                .shadow_lg()
                .overflow_hidden()
                .when(detail_alpha > 0.01, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(width)
                            .h(height)
                            .opacity(detail_alpha)
                            .child(full_details_body),
                    )
                })
                .when(card_face_alpha > 0.01, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .px(px(12.))
                            .py(px(10.))
                            .opacity(card_face_alpha)
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(Space::CONTROL)
                                    .min_w_0()
                                    .child(drawer_thumb)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .text_size(scaled_px(13.5))
                                                    .line_height(scaled_px(18.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .truncate()
                                                    .child(drawer_filename),
                                            )
                                            .child(
                                                div()
                                                    .text_size(scaled_px(11.5))
                                                    .line_height(scaled_px(15.))
                                                    .text_color(muted)
                                                    .truncate()
                                                    .child(drawer_summary),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(cx.theme().primary.opacity(0.22)),
                            ),
                    )
                });
            let details_scope = if self.sheet.is_some() {
                state.selection_scope
            } else {
                TextSelectionScopeId::default()
            };
            div()
                .absolute()
                .inset_0()
                .child(drawer_box.text_selection_scope(details_scope))
        } else {
            let details_scope = if self.sheet.is_some() {
                state.selection_scope
            } else {
                TextSelectionScopeId::default()
            };
            let lift_y = if reduce_motion {
                gpui_kit::px(0.)
            } else {
                gpui_kit::px(14. * (1. - progress))
            };
            let settled_popup = div()
                .relative()
                .top(lift_y)
                .occlude()
                .w(width)
                .h(height)
                .rounded(Radius::PANEL)
                .bg(card_color)
                .border_1()
                .border_color(border)
                .shadow_lg()
                .overflow_hidden()
                .opacity(if source_rect.is_some() { 1.0 } else { progress })
                .child(full_details_body)
                .text_selection_scope(details_scope);
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(settled_popup)
        };
        let popup_container = popup_container.capture_action(cx.listener(
            |_, _: &gpui_kit::component::input::Copy, window, cx| {
                let text = TextSelection::selected_text(window, cx);
                let text = text.trim();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    cx.stop_propagation();
                }
            },
        ));
        Some(
            gpui_kit::base::Dialog::new(cx)
                .focus_handle(title_focus)
                .backdrop(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(cx.theme().overlay.opacity(progress)),
                )
                .popup(popup_container)
                .request_close(move |confirm, window, cx| {
                    if !(confirm && editing_name) {
                        let _ = owner.update(cx, |this, cx| this.close_details(window, cx));
                    }
                })
                .into_any_element(),
        )
    }

    fn detail_metadata_footer(
        &self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.meta_inspector.target_id != Some(id) || self.meta_inspector.loading {
            return None;
        }
        let report = self.meta_inspector.report.as_ref()?;
        if report.entries.is_empty() {
            return None;
        }
        let english = self.english;
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let keep_orient = self.meta_inspector.preserve_orientation;
        let keep_icc = self.meta_inspector.preserve_icc;
        let is_protected_entry = |e: &core::libff::MetadataEntry| {
            (keep_orient && e.id.ends_with(":ifd0:0x0112"))
                || (keep_icc && matches!(e.id.as_str(), "jpeg:icc" | "png:iccp" | "webp:iccp"))
        };
        let selected_count = report
            .entries
            .iter()
            .filter(|e| {
                e.removable
                    && !is_protected_entry(e)
                    && self.meta_inspector.selected_ids.contains(&e.id)
            })
            .count();
        let total_removable = report
            .entries
            .iter()
            .filter(|e| e.removable && !is_protected_entry(e))
            .count();

        let mut footer = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .px(px(18.))
            .py(px(11.))
            .border_t_1()
            .border_color(border.opacity(0.65))
            .bg(cx.theme().muted.opacity(0.24));

        if let Some(err) = self.meta_inspector.scrub_error.as_deref() {
            footer = footer.child(
                div()
                    .px(Space::CONTROL)
                    .py(px(5.))
                    .rounded(Radius::CONTROL)
                    .bg(cx.theme().danger.opacity(0.10))
                    .caption()
                    .text_color(cx.theme().danger)
                    .whitespace_normal()
                    .child(selectable_text("meta-scrub-error", err.to_owned())),
            );
        }
        if let Some(res) = self.meta_inspector.scrub_result.as_ref() {
            let clean_path = core::strip_windows_verbatim(std::path::Path::new(&res.output));
            let display_out = core::display_path(&clean_path);
            footer = footer.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .px(Space::CONTROL)
                    .py(px(5.))
                    .rounded(Radius::CONTROL)
                    .bg(cx.theme().success.opacity(0.12))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .caption()
                            .text_color(cx.theme().success)
                            .whitespace_normal()
                            .child(selectable_text(
                                "meta-scrub-result",
                                if english {
                                    format!(
                                        "Scrubbed {} tags ({} → {}) → {display_out}",
                                        res.removed_count,
                                        file_size(res.bytes_before),
                                        file_size(res.bytes_after),
                                    )
                                } else {
                                    format!(
                                        "已无损清除 {} 项元数据（{} → {}），已导出至 {display_out}",
                                        res.removed_count,
                                        file_size(res.bytes_before),
                                        file_size(res.bytes_after),
                                    )
                                },
                            )),
                    )
                    .child(self.reveal_button(
                        "meta.reveal-scrubbed",
                        id,
                        &clean_path,
                        true,
                        true,
                        cx,
                    )),
            );
        }

        // Protection checkboxes + clear primary/secondary execution buttons
        footer = footer
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(Space::CARD)
                            .child(checkbox(
                                "meta-keep-orient",
                                self.text("保护方向 (Orientation)", "Keep Orientation"),
                                self.meta_inspector.preserve_orientation,
                                false,
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.meta_inspector.preserve_orientation = *checked;
                                    if *checked {
                                        this.meta_inspector
                                            .selected_ids
                                            .retain(|id_s| !id_s.ends_with(":ifd0:0x0112"));
                                    }
                                    cx.notify();
                                }),
                                window,
                                cx,
                            ))
                            .child(checkbox(
                                "meta-keep-icc",
                                self.text("保护 ICC 色彩", "Keep ICC Profile"),
                                self.meta_inspector.preserve_icc,
                                false,
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.meta_inspector.preserve_icc = *checked;
                                    if *checked {
                                        this.meta_inspector.selected_ids.retain(|id_s| {
                                            !matches!(
                                                id_s.as_str(),
                                                "jpeg:icc" | "png:iccp" | "webp:iccp"
                                            )
                                        });
                                    }
                                    cx.notify();
                                }),
                                window,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(if english {
                                format!("Selected {selected_count} / {total_removable}")
                            } else {
                                format!("待清除 {selected_count} / {total_removable} 项")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .child(div().caption().text_color(muted).child(self.text(
                        "脱敏始终生成新副本，永不修改源文件",
                        "Always writes a new copy; source file stays untouched",
                    )))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .flex_shrink_0()
                            .child(
                                action("meta-apply-settings", Treatment::Secondary, cx)
                                    .h(px(30.))
                                    .px(px(12.))
                                    .caption()
                                    .label(self.text("应用到此文件参数", "Apply to file"))
                                    .disabled(selected_count == 0)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_selected_metadata_to_settings(id, cx);
                                    })),
                            )
                            .child(
                                action("meta-export-clean", Treatment::Primary, cx)
                                    .h(px(30.))
                                    .px(px(12.))
                                    .caption()
                                    .label(if self.meta_inspector.scrubbing {
                                        self.text("正在脱敏导出...", "Scrubbing...")
                                    } else if !report.supports_lossless_strip {
                                        self.text("请通过转码清除", "Use convert to strip")
                                    } else {
                                        self.text("无损导出脱敏副本", "Export scrubbed copy")
                                    })
                                    .disabled(
                                        selected_count == 0
                                            || self.meta_inspector.scrubbing
                                            || !report.supports_lossless_strip,
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.scrub_row_metadata_lossless(id, window, cx);
                                    })),
                            ),
                    ),
            );
        Some(footer)
    }

    fn detail_metadata_tab(
        &self,
        id: u64,
        _row: &Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let english = self.english;
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let sub_bg = cx.theme().muted.opacity(0.28);

        let mut root = div()
            .flex()
            .flex_col()
            .gap(Space::CONTROL)
            .w_full()
            .min_w_0();

        if self.meta_inspector.target_id != Some(id) || self.meta_inspector.loading {
            return root.child(
                div()
                    .p(Space::PANEL)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(border.opacity(0.6))
                    .bg(sub_bg)
                    .body_text()
                    .text_color(muted)
                    .child(self.text(
                        "正在深度扫描 EXIF / GPS / XMP / PDF / 容器敏感元数据...",
                        "Scanning EXIF / GPS / XMP / PDF / container metadata...",
                    )),
            );
        }

        if let Some(err) = self.meta_inspector.error.as_deref() {
            return root.child(
                div()
                    .p(Space::PANEL)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(cx.theme().danger.opacity(0.5))
                    .bg(cx.theme().danger.opacity(0.08))
                    .body_text()
                    .text_color(cx.theme().danger)
                    .child(selectable_text("meta-inspector-error", err.to_owned())),
            );
        }

        let Some(report) = self.meta_inspector.report.as_ref() else {
            return root;
        };

        // 1. Compact Privacy Risk Summary Strip (pure read-only information, zero button look-alikes)
        let risk_color = if report.has_gps || report.high_risk_count > 0 {
            cx.theme().danger
        } else if report.sensitive_count > 0 {
            cx.theme().warning
        } else {
            cx.theme().success
        };
        let risk_title = if report.has_gps {
            if english {
                format!(
                    "High Risk · GPS Coordinates Exposed ({} sensitive tags)",
                    report.sensitive_count
                )
            } else {
                format!(
                    "高隐私风险 · 含精确 GPS 定位（共 {} 项敏感信息）",
                    report.sensitive_count
                )
            }
        } else if report.sensitive_count > 0 {
            if english {
                format!("{} Sensitive Metadata Tags Found", report.sensitive_count)
            } else {
                format!(
                    "检测到 {} 项设备、时间或作者隐私元数据",
                    report.sensitive_count
                )
            }
        } else {
            self.text(
                "未检出敏感隐私信息（安全）",
                "No sensitive privacy metadata detected",
            )
            .into()
        };

        let mut summary_strip = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(Space::CARD)
            .py(px(9.))
            .rounded(Radius::CONTROL)
            .border_1()
            .border_color(risk_color.opacity(0.40))
            .bg(risk_color.opacity(0.07))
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
                            .gap(px(7.))
                            .min_w_0()
                            .flex_1()
                            .child(div().size(px(7.)).rounded_full().flex_none().bg(risk_color))
                            .child(
                                div()
                                    .body_text()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(risk_color)
                                    .truncate()
                                    .child(risk_title),
                            ),
                    )
                    .when(report.supports_lossless_strip, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .caption()
                                .text_color(cx.theme().success)
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.text("支持无损按项脱敏", "Lossless scrub ready")),
                        )
                    }),
            );
        let mut detail_parts = Vec::new();
        if let Some(gps) = report.gps_summary.as_deref() {
            detail_parts.push(format!("{}: {gps}", self.text("经纬度", "GPS")));
        }
        if let Some(cam) = report.camera_summary.as_deref() {
            detail_parts.push(format!("{}: {cam}", self.text("设备", "Camera")));
        }
        if !detail_parts.is_empty() {
            summary_strip =
                summary_strip.child(div().caption().text_color(muted).whitespace_normal().child(
                    selectable_text("meta-summary-detail", detail_parts.join("  ·  ")),
                ));
        }
        root = root.child(summary_strip);

        if report.entries.is_empty() {
            return root.child(
                div()
                    .p(Space::PANEL)
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(border.opacity(0.55))
                    .bg(sub_bg)
                    .caption()
                    .text_color(muted)
                    .child(selectable_text(
                        "meta-empty-hint",
                        self.text(
                            "该文件当前不包含可识别的 EXIF / GPS / XMP / PDF / 容器标签。",
                            "No EXIF / GPS / XMP / PDF / container metadata tags were found in this file.",
                        ),
                    )),
            );
        }

        // 2. Category Checklist Bar (true multi-select Checkboxes + lightweight Ghost quick links)
        let keep_orient = self.meta_inspector.preserve_orientation;
        let keep_icc = self.meta_inspector.preserve_icc;
        let is_protected_entry = |e: &core::libff::MetadataEntry| {
            (keep_orient && e.id.ends_with(":ifd0:0x0112"))
                || (keep_icc && matches!(e.id.as_str(), "jpeg:icc" | "png:iccp" | "webp:iccp"))
        };

        let mut cat_checks = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(Space::CONTROL)
            .min_w_0();
        for cat in core::libff::MetadataCategory::ALL {
            let matching_ids: Vec<String> = report
                .entries
                .iter()
                .filter(|e| e.category == cat && e.removable && !is_protected_entry(e))
                .map(|e| e.id.clone())
                .collect();
            if matching_ids.is_empty() {
                continue;
            }
            let selected_in_cat = matching_ids
                .iter()
                .filter(|id_s| self.meta_inspector.selected_ids.contains(*id_s))
                .count();
            let all_on = selected_in_cat == matching_ids.len();
            let label = format!(
                "{} ({}/{})",
                if english {
                    cat.label_en()
                } else {
                    cat.label_zh()
                },
                selected_in_cat,
                matching_ids.len()
            );
            let ids_toggle = matching_ids.clone();
            let cat_phase = motion::value(
                ("meta-cat-check", (cat as usize).to_string()),
                f32::from(all_on),
                motion::ROW,
                window,
                cx,
            );
            let cat_scale = 1. - 0.08 * (std::f32::consts::TAU * cat_phase).sin();
            let theme = cx.theme();
            let cat_ring = theme.ring;
            let cat_surface = theme.muted.blend(theme.primary.opacity(cat_phase));
            let cat_mark = Icon::default()
                .data(include_bytes!("../assets/glisse/check.svg"))
                .size(px(15. * cat_scale))
                .text_color(theme.primary_foreground);
            let cat_hover = cx.theme().background.opacity(0.62);
            let cat_on_change = cx.listener(move |this, checked: &bool, _, cx| {
                if *checked {
                    for k in &ids_toggle {
                        this.meta_inspector.selected_ids.insert(k.clone());
                    }
                } else {
                    for k in &ids_toggle {
                        this.meta_inspector.selected_ids.remove(k);
                    }
                }
                cx.notify();
            });
            cat_checks = cat_checks.child(
                gpui_kit::base::Checkbox::new(("meta-cat-cb", cat as usize))
                    .checked(all_on)
                    .accessibility_label(label.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(7.))
                    .py(px(4.))
                    .rounded(Radius::CONTROL)
                    .bg(cx.theme().background.opacity(0.40))
                    .border_1()
                    .border_color(border.opacity(0.45))
                    .hover(move |st| st.bg(cat_hover))
                    .focus_visible(move |s| s.border_color(cat_ring))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(18.))
                            .flex_none()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(theme.border.blend(theme.primary.opacity(cat_phase)))
                            .bg(cat_surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().opacity(cat_phase).child(cat_mark)),
                    )
                    .child(
                        div()
                            .caption()
                            .text_color(if selected_in_cat > 0 {
                                cx.theme().foreground
                            } else {
                                muted
                            })
                            .child(label),
                    )
                    .on_change(move |state, _, window, cx| {
                        cat_on_change(
                            &matches!(state, gpui_kit::base::CheckboxState::Checked),
                            window,
                            cx,
                        );
                    }),
            );
        }

        let category_bar = div()
            .flex()
            .flex_col()
            .gap(Space::TIGHT)
            .px(Space::CARD)
            .py(px(9.))
            .rounded(Radius::CONTROL)
            .border_1()
            .border_color(border.opacity(0.55))
            .bg(sub_bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::CONTROL)
                    .child(
                        div()
                            .caption()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(self.text(
                                "勾选要清除的类别（打勾 = 导出时移除）",
                                "Select categories to strip (checked = remove)",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                ui_button::button("meta-sel-priv")
                                    .ghost()
                                    .h(px(22.))
                                    .px(px(6.))
                                    .caption()
                                    .label(self.text("仅选隐私项", "Privacy only"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(r) = this.meta_inspector.report.as_ref() {
                                            let keep_orient =
                                                this.meta_inspector.preserve_orientation;
                                            let keep_icc = this.meta_inspector.preserve_icc;
                                            this.meta_inspector.selected_ids = r
                                                .entries
                                                .iter()
                                                .filter(|e| {
                                                    e.removable
                                                        && e.risk != core::libff::PrivacyRisk::Safe
                                                        && !(keep_orient
                                                            && e.id.ends_with(":ifd0:0x0112"))
                                                        && !(keep_icc
                                                            && matches!(
                                                                e.id.as_str(),
                                                                "jpeg:icc"
                                                                    | "png:iccp"
                                                                    | "webp:iccp"
                                                            ))
                                                })
                                                .map(|e| e.id.clone())
                                                .collect();
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                ui_button::button("meta-sel-all")
                                    .ghost()
                                    .h(px(22.))
                                    .px(px(6.))
                                    .caption()
                                    .label(self.text("全选", "All"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(r) = this.meta_inspector.report.as_ref() {
                                            let keep_orient =
                                                this.meta_inspector.preserve_orientation;
                                            let keep_icc = this.meta_inspector.preserve_icc;
                                            this.meta_inspector.selected_ids = r
                                                .entries
                                                .iter()
                                                .filter(|e| {
                                                    e.removable
                                                        && !(keep_orient
                                                            && e.id.ends_with(":ifd0:0x0112"))
                                                        && !(keep_icc
                                                            && matches!(
                                                                e.id.as_str(),
                                                                "jpeg:icc"
                                                                    | "png:iccp"
                                                                    | "webp:iccp"
                                                            ))
                                                })
                                                .map(|e| e.id.clone())
                                                .collect();
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                ui_button::button("meta-sel-none")
                                    .ghost()
                                    .h(px(22.))
                                    .px(px(6.))
                                    .caption()
                                    .label(self.text("清空", "None"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.meta_inspector.selected_ids.clear();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(cat_checks);
        root = root.child(category_bar);

        // 3. Individual Metadata Entries Checklist (plenty of vertical breathing room)
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .w_full()
            .min_w_0()
            .child(
                div()
                    .px(px(2.))
                    .caption()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(if english {
                        format!(
                            "Detected Metadata Tags ({}, sorted by risk)",
                            report.entries.len()
                        )
                    } else {
                        format!(
                            "全部检出元数据明细（{} 项，高敏优先，逐条勾选）",
                            report.entries.len()
                        )
                    }),
            );

        let mut sorted_entries: Vec<&core::libff::MetadataEntry> = report.entries.iter().collect();
        sorted_entries.sort_by_key(|e| match e.risk {
            core::libff::PrivacyRisk::High => 0u8,
            core::libff::PrivacyRisk::Medium => 1u8,
            core::libff::PrivacyRisk::Low => 2u8,
            core::libff::PrivacyRisk::Safe => 3u8,
        });

        for (idx, entry) in sorted_entries.into_iter().enumerate() {
            let protected = is_protected_entry(entry);
            let is_checked = !protected && self.meta_inspector.selected_ids.contains(&entry.id);
            let entry_id = entry.id.clone();
            let dot_color = match entry.risk {
                core::libff::PrivacyRisk::High => cx.theme().danger,
                core::libff::PrivacyRisk::Medium => cx.theme().warning,
                core::libff::PrivacyRisk::Low => cx.theme().primary,
                core::libff::PrivacyRisk::Safe => muted.opacity(0.55),
            };
            let title_text = if english {
                entry.label_en.clone()
            } else {
                entry.label_zh.clone()
            };
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(Space::CONTROL)
                    .px(Space::CARD)
                    .py(px(7.))
                    .rounded(Radius::CONTROL)
                    .border_1()
                    .border_color(if is_checked {
                        dot_color.opacity(0.36)
                    } else {
                        border.opacity(0.40)
                    })
                    .bg(cx.theme().background.opacity(0.45))
                    .child(indexed_checkbox(
                        ("meta-tag-cb", idx),
                        is_checked,
                        !entry.removable || protected,
                        cx.listener(move |this, checked: &bool, _, cx| {
                            if *checked {
                                this.meta_inspector.selected_ids.insert(entry_id.clone());
                            } else {
                                this.meta_inspector.selected_ids.remove(&entry_id);
                            }
                            cx.notify();
                        }),
                        window,
                        cx,
                    ))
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
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().size(px(6.)).rounded_full().bg(dot_color))
                                    .child(
                                        div()
                                            .caption()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title_text),
                                    )
                                    .when(protected, |el| {
                                        el.child(
                                            div()
                                                .px(px(5.))
                                                .py(px(1.))
                                                .rounded(px(4.))
                                                .bg(cx.theme().success.opacity(0.14))
                                                .text_size(px(10.))
                                                .text_color(cx.theme().success)
                                                .child(self.text("受保护", "Protected")),
                                        )
                                    })
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child(selectable_text(
                                                ("meta-tag-key", idx),
                                                format!("{} · {}", entry.source, entry.key),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .body_text()
                                    .text_color(cx.theme().foreground)
                                    .whitespace_normal()
                                    .child(selectable_text(
                                        ("meta-tag-val", idx),
                                        entry.value.clone(),
                                    )),
                            ),
                    ),
            );
        }

        root.child(list)
    }
    fn include_row_button(&self, id: u64, included: bool, cx: &Context<Self>) -> Button {
        let label = if included {
            self.text(
                "已参与批处理（点击排除）",
                "Included in batch (click to exclude)",
            )
        } else {
            self.text(
                "已排除（点击参与批处理）",
                "Excluded from batch (click to include)",
            )
        };
        action(("include-row", id), Treatment::Secondary, cx)
            .size(px(26.))
            .p_0()
            .icon(if included {
                IconName::Check
            } else {
                IconName::Minus
            })
            .opacity(if included { 0.88 } else { 0.55 })
            .tooltip(label)
            .accessibility_label(label)
            .disabled(self.busy() || self.row_runs.contains_key(&id))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_row_included(id, cx);
            }))
    }
    fn remove_button(&self, id: u64, cx: &Context<Self>) -> Button {
        action(("remove", id), Treatment::Secondary, cx)
            .size(px(28.))
            .p_0()
            .icon(IconName::Close)
            .tooltip(self.text("移除任务", "Remove task"))
            .accessibility_label(self.text("移除任务", "Remove task"))
            .disabled(self.busy() || self.row_runs.contains_key(&id))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.remove(id, window, cx)
            }))
    }
    fn progress_elements(
        &self,
        row: &Row,
        detail: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Div) {
        let id = row.id;
        let has_estimated_progress = row.info.duration.is_finite() && row.info.duration > 0.0;
        let is_running = matches!(&row.state, RowState::Running);
        let is_completed = matches!(
            &row.state,
            RowState::Finished(Outcome::Completed { warning: None, .. })
        );
        let is_completed_with_warning = matches!(
            &row.state,
            RowState::Finished(Outcome::Completed {
                warning: Some(_),
                ..
            })
        );
        let is_failed = matches!(&row.state, RowState::Finished(Outcome::Failed(_)));
        let progress = motion::value(
            ("trial-row-progress", id.to_string()),
            row.progress as f32,
            motion::ROW,
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        let progress_color = match &row.state {
            RowState::Running => cx.theme().info,
            RowState::Finished(Outcome::Completed {
                warning: Some(_), ..
            }) => cx.theme().warning,
            RowState::Finished(Outcome::Completed { .. }) => cx.theme().success,
            RowState::Finished(Outcome::Failed(_)) => cx.theme().danger,
            RowState::Finished(Outcome::Cancelled) => cx.theme().muted_foreground,
            RowState::Queued | RowState::Ready => cx.theme().muted_foreground,
        };
        let show_progress = has_estimated_progress && (is_running || is_completed);
        let status_track = div()
            .h(px(4.))
            .w_full()
            .rounded_full()
            .bg(cx.theme().progress_bar.opacity(0.32));
        let status_track = if show_progress {
            status_track.child(
                div()
                    .h_full()
                    .w(relative(progress))
                    .rounded_full()
                    .bg(progress_color.opacity(0.82)),
            )
        } else if is_running || is_completed || is_completed_with_warning || is_failed {
            status_track.child(
                div()
                    .h_full()
                    .w_full()
                    .rounded_full()
                    .bg(progress_color.opacity(0.48)),
            )
        } else {
            status_track
        };
        let mut badges = div()
            .flex()
            .items_center()
            .min_w_0()
            .child(self.status_badge(row, detail, cx));
        if !detail {
            let completed = matches!(row.state, RowState::Finished(Outcome::Completed { .. }));
            let reveal = motion::value(
                ("row-reveal-output", id.to_string()),
                f32::from(completed),
                motion::ROW,
                window,
                cx,
            );
            if let RowState::Finished(Outcome::Completed { output, bytes, .. }) = &row.state {
                let (delta_text, pct) = format_size_delta(row.info.bytes, *bytes);
                let cmp_path = output.clone();
                let cmp_bytes = *bytes;
                if *bytes > 0 {
                    badges = badges.child(
                        div()
                            .ml(px(4.))
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(if pct < 0 {
                                cx.theme().success.opacity(0.14)
                            } else if pct > 5 {
                                cx.theme().warning.opacity(0.16)
                            } else {
                                cx.theme().muted.opacity(0.6)
                            })
                            .text_size(scaled_px(10.5))
                            .line_height(scaled_px(14.))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(if pct < 0 {
                                cx.theme().success
                            } else if pct > 5 {
                                cx.theme().warning
                            } else {
                                cx.theme().muted_foreground
                            })
                            .truncate()
                            .child(delta_text),
                    );
                }
                if row.mode != Mode::Pdf {
                    badges = badges.child(
                        div()
                            .ml(px(4. + (1. - reveal) * 8.))
                            .opacity(reveal)
                            .flex_none()
                            .child(
                                ui_button::button(("trial-compare-output", id))
                                    .ghost()
                                    .h(px(20.))
                                    .px(px(6.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(cx.theme().primary.opacity(0.40))
                                    .text_size(scaled_px(10.5))
                                    .text_color(cx.theme().primary)
                                    .label(self.text("对比", "Compare"))
                                    .tooltip(self.text(
                                        "在内置播放器中对比原片与成品",
                                        "Compare source vs output in built-in theater",
                                    ))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_compare_in_theater(
                                            id,
                                            cmp_path.clone(),
                                            cmp_bytes,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    );
                }
                badges = badges.child(
                    div()
                        .ml(px(4. + (1. - reveal) * 10.))
                        .rounded_full()
                        .border_1()
                        .border_color(cx.theme().success.opacity(0.42))
                        .bg(cx.theme().background.opacity(0.58))
                        .opacity(reveal)
                        .flex_none()
                        .child(self.reveal_button(
                            "trial.reveal-output",
                            id,
                            output,
                            true,
                            false,
                            cx,
                        )),
                );
            }
        }
        let label = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::CONTROL)
            .child(badges)
            .when(show_progress, |this| {
                this.child(
                    div()
                        .caption()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{:.0}%", progress * 100.)),
                )
            });
        (label, status_track)
    }
    fn queue_row(
        &self,
        index: usize,
        detail_offset: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = &self.rows[index];
        let id = row.id;
        let is_running = matches!(&row.state, RowState::Running);
        let is_completed = matches!(
            &row.state,
            RowState::Finished(Outcome::Completed { warning: None, .. })
        );
        let is_completed_with_warning = matches!(
            &row.state,
            RowState::Finished(Outcome::Completed {
                warning: Some(_),
                ..
            })
        );
        let is_failed = matches!(&row.state, RowState::Finished(Outcome::Failed(_)));
        let is_cancelled = matches!(&row.state, RowState::Finished(Outcome::Cancelled));
        let running_fill = motion::value(
            ("trial-row-running-fill", id.to_string()),
            if is_running { 1.0 } else { 0.0 },
            motion::ROW,
            window,
            cx,
        );
        let success_fill = motion::value(
            ("trial-row-success-fill", id.to_string()),
            if is_completed { 1.0 } else { 0.0 },
            motion::ROW,
            window,
            cx,
        );
        let warning_fill = motion::value(
            ("trial-row-warning-fill", id.to_string()),
            if is_completed_with_warning { 1.0 } else { 0.0 },
            motion::ROW,
            window,
            cx,
        );
        let danger_fill = motion::value(
            ("trial-row-danger-fill", id.to_string()),
            if is_failed { 1.0 } else { 0.0 },
            motion::ROW,
            window,
            cx,
        );
        let cancelled_fill = motion::value(
            ("trial-row-cancelled-fill", id.to_string()),
            if is_cancelled { 1.0 } else { 0.0 },
            motion::ROW,
            window,
            cx,
        );
        let dark = cx.theme().mode.is_dark();
        let base_surface = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x262a34))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };
        let card_background = base_surface
            .blend(
                cx.theme()
                    .success
                    .opacity((0.05 + 0.06 * self.run_breath(cx)) * running_fill),
            )
            .blend(cx.theme().success.opacity(0.04 * success_fill))
            .blend(cx.theme().warning.opacity(0.06 * warning_fill))
            .blend(cx.theme().danger.opacity(0.06 * danger_fill))
            .blend(cx.theme().muted.opacity(0.08 * cancelled_fill));
        let selected = self.selected == Some(id);
        let multi_sel = self.multi_selected.len() > 1 && self.multi_selected.contains(&id);
        let mode_row_count = self.rows.iter().filter(|r| r.mode == self.mode).count();
        let drag_title = row
            .input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| row.input.display().to_string());
        let now = cx.background_executor().now();
        let landing_echo = self
            .details_landing_echo
            .filter(|(echo_id, _)| *echo_id == id && !cx.reduce_motion())
            .and_then(|(_, started)| {
                let t = now.saturating_duration_since(started).as_secs_f32() / 0.36;
                if t < 1.0 {
                    window.request_animation_frame();
                    Some(t)
                } else {
                    None
                }
            });
        let card_background = if selected {
            card_background.blend(cx.theme().primary.opacity(if dark { 0.16 } else { 0.09 }))
        } else if multi_sel {
            card_background.blend(cx.theme().primary.opacity(if dark { 0.11 } else { 0.06 }))
        } else if dark {
            card_background.opacity(0.74)
        } else {
            card_background.opacity(0.86)
        };
        let card_background = if let Some(echo_t) = landing_echo {
            let glow = (1.0 - echo_t).powi(2);
            card_background.blend(
                cx.theme()
                    .primary
                    .opacity(if dark { 0.18 } else { 0.12 } * glow),
            )
        } else {
            card_background
        };
        let metadata = self.media_summary(row);
        let diff_badge = self.row_diff_badge(row, cx);
        let (status_label, status_track) = self.progress_elements(row, false, window, cx);
        let (dy, opacity) = self
            .row_shifts
            .get(&id)
            .map(|shift| shift.sample(now, cx.reduce_motion()))
            .unwrap_or((px(0.), 1.));
        let moving = dy.abs() > px(0.01) || opacity < 1.;
        let origin_focus = row.geometry.focus.get_or_init(|| cx.focus_handle());
        let ring = cx.theme().ring;
        let hovered = if selected {
            card_background.blend(cx.theme().primary.opacity(0.04))
        } else {
            card_background.blend(cx.theme().foreground.opacity(0.045))
        };
        let sel_bar = motion::spring_value(
            format!("row-sel-bar-{id}"),
            f32::from(selected),
            motion::fast_spatial_spring(),
            window,
            cx,
        )
        .clamp(0., 1.);
        let bar_inset = px(10. + 42. * (1. - sel_bar));
        let drawer_pulled = self
            .details
            .as_ref()
            .filter(|d| d.id == id && !cx.reduce_motion())
            .map(|d| d.progress(now))
            .unwrap_or(0.0);
        let row_grp_id: gpui_kit::SharedString = format!("trial-qrow-grp-{id}").into();
        let card = div()
            .relative()
            .group(row_grp_id.clone())
            .track_focus(origin_focus)
            .id(("trial-row-card", id))
            .h(px(112.))
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(5.))
            .px(px(9.))
            .py(px(7.))
            .min_w_0()
            .when(drawer_pulled > 0.02, |el| {
                // Subtle recessed slot state while this card is pulled out as the details drawer.
                el.opacity(1.0 - 0.62 * drawer_pulled)
            })
            .when(!row.included && drawer_pulled <= 0.02, |el| {
                el.opacity(0.58)
            })
            .rounded(Radius::CONTROL)
            .border_1()
            .border_color(if drawer_pulled > 0.02 {
                cx.theme().primary.opacity(0.45 * drawer_pulled)
            } else if selected {
                cx.theme().primary.opacity(if dark { 0.52 } else { 0.44 })
            } else if multi_sel {
                cx.theme().primary.opacity(if dark { 0.38 } else { 0.32 })
            } else {
                cx.theme().border.opacity(if dark { 0.52 } else { 0.62 })
            })
            .when(!self.busy() && mode_row_count > 1, |el| {
                let primary_drop = cx.theme().primary;
                el.on_drag(
                    QueueRowDrag {
                        row_id: id,
                        title: drag_title,
                    },
                    |drag, _, _, cx| {
                        cx.new(|_| QueueRowDragPreview {
                            title: drag.title.clone(),
                        })
                    },
                )
                .drag_over::<QueueRowDrag>(move |style, _, _, _| {
                    style
                        .border_color(primary_drop)
                        .bg(primary_drop.opacity(0.14))
                })
                .on_drop(cx.listener(move |this, drag: &QueueRowDrag, _, cx| {
                    this.reorder_row(drag.row_id, id, cx);
                }))
            })
            .child(measure(&row.geometry.frame))
            .when_some(landing_echo, |el, echo_t| {
                let primary = cx.theme().primary;
                let eased = motion::ease_out_quad(echo_t);
                let inner_alpha = (1.0 - eased) * 0.92;
                let ripple_alpha = (1.0 - eased).powi(2) * 0.55;
                let expand = gpui_kit::px(5.0 * eased);
                el.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_rounded_rect_stroke(
                                window,
                                bounds,
                                7.0,
                                gpui_kit::px(1.75),
                                primary.opacity(inner_alpha),
                            );
                            let outer = Rect::new(
                                point(bounds.origin.x - expand, bounds.origin.y - expand),
                                size(
                                    bounds.size.width + expand * 2.,
                                    bounds.size.height + expand * 2.,
                                ),
                            );
                            paint_rounded_rect_stroke(
                                window,
                                outer,
                                7.0 + f32::from(expand),
                                gpui_kit::px(1.2),
                                primary.opacity(ripple_alpha),
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .when(sel_bar > 0.01, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(bar_inset)
                        .bottom(bar_inset)
                        .left_0()
                        .w(px(3.))
                        .rounded_full()
                        .bg(cx.theme().primary)
                        .opacity(sel_bar),
                )
            })
            .bg(card_background)
            .hover(|style| style.bg(hovered))
            .focus_visible(|style| style.border_1().border_color(ring))
            .cursor_pointer()
            .on_click(
                cx.listener(move |this, ev: &gpui_kit::ClickEvent, window, cx| {
                    this.handle_row_click(id, ev.modifiers(), window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_details(id, window, cx);
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::CONTROL)
                    .min_w_0()
                    .child(self.thumbnail(row, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(2.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(scaled_px(13.5))
                                    .line_height(scaled_px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis()
                                    .child(self.file_name_view(row, false, window, cx)),
                            )
                            .child(
                                div()
                                    .text_size(scaled_px(11.5))
                                    .line_height(scaled_px(15.))
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .relative()
                                    .child(measure(&row.geometry.metadata))
                                    .child(metadata),
                            ),
                    )
                    .child(if moving {
                        div()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(IconName::Close)
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when(!self.busy() && mode_row_count > 1, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(0.))
                                        .opacity(0.0)
                                        .group_hover(row_grp_id.clone(), |s| s.opacity(1.0))
                                        .child(
                                            ui_button::button(("trial-row-up", id))
                                                .ghost()
                                                .size(px(14.))
                                                .p_0()
                                                .text_size(scaled_px(9.5))
                                                .text_color(cx.theme().muted_foreground)
                                                .label("↑")
                                                .tooltip(self.text("上移顺序", "Move up"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.move_row_by(id, -1, cx);
                                                })),
                                        )
                                        .child(
                                            ui_button::button(("trial-row-down", id))
                                                .ghost()
                                                .size(px(14.))
                                                .p_0()
                                                .text_size(scaled_px(9.5))
                                                .text_color(cx.theme().muted_foreground)
                                                .label("↓")
                                                .tooltip(self.text("下移顺序", "Move down"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.move_row_by(id, 1, cx);
                                                })),
                                        ),
                                )
                            })
                            .child(self.include_row_button(id, row.included, cx))
                            .child(self.remove_button(id, cx))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(status_label),
                    )
                    .child(diff_badge),
            )
            .child(status_track);
        let slot = div()
            .relative()
            .h(px(QUEUE_SLOT_HEIGHT))
            .w_full()
            .px(px(2.))
            .py(px(4.));
        if moving || detail_offset > px(0.01) {
            window.request_animation_frame();
            let dy = dy + detail_offset;
            let mut card = card.w_full().opacity(opacity).into_any_element();
            return slot
                .child(
                    gpui_kit::canvas(
                        move |bounds, window, cx| {
                            card.prepaint_as_root(
                                bounds.origin + gpui_kit::point(px(0.), dy),
                                bounds.size.map(gpui_kit::AvailableSpace::Definite),
                                window,
                                cx,
                            );
                            card
                        },
                        |_, mut card, window, cx| card.paint(window, cx),
                    )
                    .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .inset_1()
                        .occlude()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_details(id, window, cx);
                            }),
                        )
                        .id(("trial-moving-target", id))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.select(id, window, cx)),
                        )
                        .child(
                            self.remove_button(id, cx)
                                .absolute()
                                .right(px(9.))
                                .top(px(20.))
                                .opacity(0.),
                        ),
                );
        }
        slot.child(card)
    }
    fn copy_button(&self, window: &mut Window, cx: &mut Context<Self>) -> Button {
        let copied = self.copy_feedback.is_some();
        let amount = motion::value(
            "trial-copy-feedback",
            if copied { 1.0 } else { 0.0 },
            motion::PANEL,
            window,
            cx,
        );
        let copy = self.text("复制", "Copy");
        let done = self.text("已复制", "Copied");
        let success = cx.theme().success;
        // Label slot morphs between the two measured-by-design widths so the text always stays
        // optically centred while the old label slides up and the new one slides in from below.
        let (copy_w, done_w) = if self.english { (31., 43.) } else { (27., 40.) };
        let label_w = copy_w + (done_w - copy_w) * amount;
        let label = |text: &'static str, offset: f32, opacity: f32| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(offset))
                .h(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .opacity(opacity)
                .child(text)
        };
        ui_button::compact_action("trial-copy-cli", Treatment::Secondary, cx)
            .border_color(if copied {
                success.opacity(0.45)
            } else {
                cx.theme().border
            })
            .accessibility_id("trial.copy-cli")
            .accessibility_label(if copied { done } else { copy })
            .tooltip(self.text("复制命令", "Copy command"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .size(px(13.))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .opacity(1.0 - amount)
                                    .child(ui_button::copy().size(px(13. - 5. * amount))),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .w(px(13. * amount))
                                    .h_full()
                                    .overflow_hidden()
                                    .text_color(success)
                                    .child(Icon::new(IconName::Check).size(px(13.))),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(label_w))
                            .h(px(16.))
                            .overflow_hidden()
                            .child(label(copy, -10. * amount, 1. - amount))
                            .child(label(done, 10. * (1. - amount), amount).text_color(success)),
                    ),
            )
            .on_click(cx.listener(|this, _, _, cx| this.copy_preview(cx)))
    }

    pub(super) fn filtered_queue(&self) -> (usize, Vec<usize>) {
        let mut visible: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.mode == self.mode)
            .map(|(i, _)| i)
            .collect();
        let count = visible.len();
        visible.retain(|&i| {
            let row = &self.rows[i];
            (!self.failed_only || matches!(row.state, RowState::Finished(Outcome::Failed(_))))
                && (self.applied_search.is_empty()
                    || row
                        .input
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&self.applied_search))
        });
        match self.queue_sort {
            QueueSort::Imported => {}
            QueueSort::Name => visible.sort_by_cached_key(|&i| {
                self.rows[i]
                    .input
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            }),
            QueueSort::Size => visible.sort_by_key(|&i| std::cmp::Reverse(self.rows[i].info.bytes)),
            QueueSort::Type => visible.sort_by_cached_key(|&i| {
                self.rows[i]
                    .input
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            }),
        }
        (count, visible)
    }
    fn row_diff_badge(&self, row: &Row, cx: &App) -> Div {
        let dark = cx.theme().mode.is_dark();
        let settings = self
            .settings
            .get(&row.scope)
            .unwrap_or_else(|| &self.defaults[&row.mode]);
        let mods = self.modified_params(settings);
        let is_folder = row.folder.is_some();
        let (custom, label) = if !mods.is_empty() {
            let first = &mods[0].label;
            let text = if mods.len() == 1 {
                format!("→ {first}")
            } else {
                format!("→ {first} · +{}", mods.len() - 1)
            };
            (true, text)
        } else {
            let default_target = if row.mode == Mode::Pdf {
                match settings.pdf.action {
                    core::PdfAction::Compress => self.text("压缩", "Compress"),
                    core::PdfAction::Merge => self.text("合并", "Merge"),
                    core::PdfAction::Split => self.text("拆分", "Split"),
                    core::PdfAction::ToImages => self.text("转图", "Images"),
                    core::PdfAction::FromImages => self.text("合 PDF", "To PDF"),
                    core::PdfAction::Rotate => self.text("旋转", "Rotate"),
                    core::PdfAction::DeletePages => self.text("删页", "Delete"),
                    core::PdfAction::ExtractImages => self.text("提图", "Extract"),
                    core::PdfAction::Watermark => self.text("水印", "Mark"),
                }
                .to_owned()
            } else {
                settings.format.extension().to_uppercase()
            };
            let prefix = if self.english { "Default" } else { "默认" };
            (false, format!("{prefix} · {default_target}"))
        };
        let (bg, fg, border_c) = if custom {
            (
                cx.theme().primary.opacity(if dark { 0.22 } else { 0.11 }),
                if dark {
                    cx.theme().sidebar_primary_foreground
                } else {
                    cx.theme().primary
                },
                cx.theme().primary.opacity(if dark { 0.38 } else { 0.24 }),
            )
        } else {
            (
                cx.theme().muted.opacity(if dark { 0.56 } else { 0.68 }),
                cx.theme().muted_foreground,
                cx.theme().border.opacity(0.45),
            )
        };
        div()
            .flex()
            .items_center()
            .gap(px(3.))
            .min_w_0()
            .flex_shrink(1.)
            .max_w(px(148.))
            .px(px(6.))
            .py(px(1.))
            .rounded_full()
            .border_1()
            .border_color(border_c)
            .bg(bg)
            .text_color(fg)
            .text_size(scaled_px(10.5))
            .line_height(scaled_px(14.))
            .font_weight(if custom {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .when(is_folder, |el| {
                el.child(Icon::new(IconName::Folder).size(px(10.)))
            })
            .child(div().min_w_0().truncate().child(label))
    }

    fn files_sidebar_panel(&self, wide: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (count, visible) = self.filtered_queue();
        let matched = visible.len();
        let queue = uniform_list(
            "trial-queue",
            matched,
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|i| {
                        let Some(&row) = visible.get(i) else {
                            return div().h(px(QUEUE_SLOT_HEIGHT)).w_full();
                        };
                        this.queue_row(row, px(0.), window, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.queue_scroll)
        .h_full()
        .w_full();
        let included_count = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode && r.included)
            .count();
        let completed_count = self
            .rows
            .iter()
            .filter(|r| {
                r.mode == self.mode
                    && !self.row_runs.contains_key(&r.id)
                    && matches!(r.state, RowState::Finished(Outcome::Completed { .. }))
            })
            .count();
        let has_failed = self.rows.iter().any(|r| {
            r.mode == self.mode
                && matches!(r.state, RowState::Finished(Outcome::Failed(_)))
                && r.included
        });
        let all_included = count > 0 && included_count == count;
        let (mode_slide_y, mode_opacity) = self.mode_content_motion(window, cx);

        let top_bar = div()
            .id("trial-input-files-actions")
            .role(Role::Group)
            .accessibility_id("trial.input-files-actions")
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::TIGHT)
            .px(Space::CARD)
            .pt(Space::CARD)
            .pb(Space::CONTROL)
            .child(
                div()
                    .id("trial-files-heading")
                    .role(Role::Heading)
                    .accessibility_id("trial.files-heading")
                    .body_text()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{} · {count}",
                        self.text("输入文件", "Input files")
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        ui_button::compact_action("trial-import", Treatment::Secondary, cx)
                            .accessibility_id("trial.import")
                            .h(px(28.))
                            .px(px(8.))
                            .caption()
                            .icon(ui_button::plus())
                            .label(self.text("添加", "Add"))
                            .tooltip(self.text("添加媒体文件", "Add media files"))
                            .disabled(self.busy())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt(false, false, window, cx)
                            })),
                    )
                    .child(
                        ui_button::compact_action("trial-import-folder", Treatment::Secondary, cx)
                            .accessibility_id("trial.import-folder")
                            .accessibility_label(self.text("添加整个文件夹", "Add folder"))
                            .h(px(28.))
                            .px(px(8.))
                            .caption()
                            .icon(IconName::Folder)
                            .tooltip(self.text("添加整个文件夹", "Add folder"))
                            .disabled(self.busy())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt(true, false, window, cx)
                            })),
                    ),
            );

        let multi_count = self.multi_selected_ids_in_mode().len();
        let pdf_merge_hint = self.mode == Mode::Pdf
            && self.current().pdf.action.combines_multiple_inputs()
            && count > 1;
        let selection_bar = (count > 0).then(|| {
            let sel_tip = if self.english {
                format!("{included_count} of {count} files selected · Ctrl/Shift+Click to multi-select, drag to reorder")
            } else {
                format!("已勾选 {included_count}/{count} 个文件 · 支持 Ctrl/Shift 多选与拖拽排序")
            };
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .px(Space::CARD)
                .pb(Space::CONTROL)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .items_center()
                        .justify_between()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .min_w_0()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .id("trial-selection-count")
                                        .caption()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(cx.theme().muted.opacity(0.72))
                                        .text_color(cx.theme().muted_foreground)
                                        .tooltip(move |window, cx| {
                                            gpui_kit::component::tooltip::Tooltip::new(
                                                sel_tip.clone(),
                                            )
                                            .build(window, cx)
                                        })
                                        .child(if self.english {
                                            format!("{included_count}/{count}")
                                        } else {
                                            format!("已选 {included_count}/{count}")
                                        }),
                                )
                                .child(
                                    ui_button::button("trial-toggle-select-all")
                                        .ghost()
                                        .h(px(22.))
                                        .px(px(6.))
                                        .caption()
                                        .label(if all_included {
                                            self.text("全不选", "None")
                                        } else {
                                            self.text("全选", "All")
                                        })
                                        .disabled(self.busy() || count == 0)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_select_all(cx)
                                        })),
                                )
                                .when(completed_count > 0, |el| {
                                    el.child(
                                        ui_button::button("trial-remove-finished")
                                            .ghost()
                                            .h(px(22.))
                                            .px(px(6.))
                                            .caption()
                                            .label(self.text("清完成", "Clear done"))
                                            .disabled(self.busy())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.remove_finished(window, cx)
                                            })),
                                    )
                                }),
                        )
                        .child(
                            ui_button::compact_action("trial-clear", Treatment::SoftDanger, cx)
                                .accessibility_id("trial.clear")
                                .h(px(22.))
                                .px(px(6.))
                                .caption()
                                .icon(ui_button::trash())
                                .label(self.text("清空", "Clear"))
                                .tooltip(self.text("清空当前模式列表", "Clear current mode"))
                                .disabled(self.busy() || count == 0)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.clear(window, cx)),
                                ),
                        ),
                )
                .when(pdf_merge_hint, |col| {
                    col.child(
                        div()
                            .px(px(7.))
                            .py(px(3.))
                            .rounded(px(6.))
                            .bg(cx.theme().primary.opacity(0.09))
                            .text_size(scaled_px(10.5))
                            .text_color(cx.theme().primary)
                            .child(self.text(
                                "拖拽队列卡片或点击 ↑/↓ 调整合并顺序",
                                "Drag cards or click ↑/↓ to set merge order",
                            )),
                    )
                })
                .when(multi_count > 1, |col| {
                    col.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(4.))
                            .px(px(7.))
                            .py(px(4.))
                            .rounded(Radius::CONTROL)
                            .bg(cx.theme().primary.opacity(0.11))
                            .border_1()
                            .border_color(cx.theme().primary.opacity(0.30))
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().primary)
                                    .child(if self.english {
                                        format!("{multi_count} selected")
                                    } else {
                                        format!("多选 {multi_count} 项")
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(
                                        ui_button::button("trial-multi-copy-params")
                                            .ghost()
                                            .h(px(21.))
                                            .px(px(6.))
                                            .caption()
                                            .label(self.text("复制参数", "Copy params"))
                                            .tooltip(self.text(
                                                "将当前右侧参数批量复制到选中项",
                                                "Copy current Inspector settings to selected rows",
                                            ))
                                            .disabled(self.busy())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.apply_settings_to_multi_selected(cx);
                                            })),
                                    )
                                    .child(
                                        ui_button::button("trial-multi-delete")
                                            .ghost()
                                            .h(px(21.))
                                            .px(px(6.))
                                            .caption()
                                            .text_color(cx.theme().danger)
                                            .label(self.text("批量删", "Delete"))
                                            .disabled(self.busy())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.remove_multi_selected(window, cx);
                                            })),
                                    )
                                    .child(
                                        ui_button::button("trial-multi-clear")
                                            .ghost()
                                            .h(px(21.))
                                            .px(px(5.))
                                            .caption()
                                            .label("×")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.clear_multi_selection(cx);
                                            })),
                                    ),
                            ),
                    )
                })
        });
        let filter_bar = (count > 0).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(Space::CARD)
                .pb(Space::CONTROL)
                .child(input_field(
                    &self.queue_search,
                    "trial-queue-search",
                    Input::new(&self.queue_search)
                        .id("trial-queue-search")
                        .accessibility_id("trial.queue-search")
                        .aria_label(self.text("搜索文件路径", "Search file paths"))
                        .prefix(IconName::Search),
                    true,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.sort_control(window, cx)),
                        )
                        .child(checkbox(
                            "trial-failed-only",
                            self.text("仅失败", "Failed"),
                            self.failed_only,
                            false,
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.failed_only = *checked;
                                cx.notify();
                            }),
                            window,
                            cx,
                        )),
                )
        });

        let queue_box = div()
            .id("trial-file-selection")
            .role(Role::Group)
            .accessibility_id("trial.file-selection")
            .when(wide, |el| el.flex_1().min_h_0())
            .when(!wide, |el| {
                el.h(if count == 0 { px(188.) } else { px(300.) })
            })
            .relative()
            .overflow_hidden()
            .mx(Space::CONTROL)
            .when(count > 0, |region| region.occlude())
            .p(px(4.))
            .rounded(Radius::CONTROL)
            .bg(Surface::QueueWell.background(cx))
            .border_1()
            .border_color(cx.theme().border.opacity(0.45))
            .child(queue)
            .child({
                let ready = self.can_drop_files();
                let accent = cx.theme().ring;
                let idle_dash_color = cx.theme().muted_foreground.opacity(0.42);
                div()
                    .absolute()
                    .inset_0()
                    .id("trial-file-drop-target")
                    .on_drop(cx.listener(Self::accept_drop))
                    .group("file-drop-region")
                    .when(ready, |region| {
                        region.drag_over::<gpui_kit::ExternalPaths>(move |style, _, _, _| {
                            style.text_color(accent)
                        })
                    })
                    .child(
                        div()
                            .absolute()
                            .inset(Space::CONTROL)
                            .id("trial-file-drop-outline")
                            .group("file-drop-outline")
                            .rounded(Radius::CONTROL)
                            .when(count == 0, |outline| {
                                outline.child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, window, _| {
                                            paint_marching_dashed_rounded_rect(
                                                window,
                                                bounds,
                                                DashStroke {
                                                    radius: 7.0,
                                                    stroke_width: gpui_kit::px(1.25),
                                                    dash_len: 7.0,
                                                    gap_len: 5.5,
                                                    phase_px: 0.0,
                                                    color: idle_dash_color,
                                                },
                                            );
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                            })
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(Space::TIGHT)
                            .px(Space::CARD)
                            .text_color(cx.theme().muted_foreground)
                            .when(count == 0, |outline| {
                                outline
                                    .child(Icon::new(IconName::FolderOpen).size(px(26.)))
                                    .child(div().body_text().font_weight(FontWeight::MEDIUM).child(
                                        self.text("拖入文件或文件夹", "Drop files or folders"),
                                    ))
                                    .child(
                                        div()
                                            .caption()
                                            .text_color(cx.theme().muted_foreground.opacity(0.8))
                                            .child(self.text(
                                                "支持拖到窗口任意位置",
                                                "Drop anywhere in the window",
                                            )),
                                    )
                            }),
                    )
            })
            .when(count > 0 && matched == 0, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.text("没有匹配文件", "No matching files")),
                )
            })
            .child(scroll_edges(
                self.queue_scroll.0.borrow().base_handle.clone(),
                Surface::QueueWell
                    .background(cx)
                    .as_solid()
                    .unwrap_or(cx.theme().sidebar),
            ))
            .vertical_scrollbar(&self.queue_scroll);

        let total_mode_bytes: u64 = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode)
            .fold(0_u64, |acc, r| acc.saturating_add(r.info.bytes));
        let summary_pill_text = if count > 0 {
            format!(
                "{} {count} · {}",
                self.text("当前输入", "Input"),
                file_size(total_mode_bytes)
            )
        } else if self.imported > 0 || self.skipped > 0 {
            format!(
                "{} {} · {} {}",
                self.text("导入", "In"),
                self.imported,
                self.text("跳过", "Skip"),
                self.skipped
            )
        } else {
            self.text("当前输入 · 0", "Input · 0").to_owned()
        };
        let bottom_summary = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::TIGHT)
            .px(Space::CONTROL)
            .py(px(6.))
            .child(
                ui_button::button("trial-workflow-summary")
                    .ghost()
                    .h(px(26.))
                    .px(px(8.))
                    .rounded(Radius::CONTROL)
                    .accessibility_id("trial.workflow-summary")
                    .accessibility_label(self.text("查看当前输入摘要", "View input summary"))
                    .tooltip(self.text(
                        "查看当前输入摘要（文件数、总大小、累计时长与来源文件夹）",
                        "View input summary (file count, total size, duration & folders)",
                    ))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_input_summary(window, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .min_w_0()
                            .child(
                                Icon::new(IconName::Info)
                                    .size(px(12.5))
                                    .flex_none()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                div()
                                    .caption()
                                    .truncate()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(summary_pill_text),
                            ),
                    ),
            )
            .when(has_failed, |el| {
                el.child(
                    ui_button::compact_action("trial-retry-failed", Treatment::Warning, cx)
                        .accessibility_id("trial.retry-failed")
                        .h(px(24.))
                        .px(px(8.))
                        .caption()
                        .label(self.text("重试失败", "Retry failed"))
                        .disabled(self.busy())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_matching(
                                |r| matches!(r.state, RowState::Finished(Outcome::Failed(_))),
                                window,
                                cx,
                            )
                        })),
                )
            });

        div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(Surface::Chrome.background(cx))
            .when(wide, |el| el.h_full().min_h_0().overflow_hidden())
            .when(!wide, |el| {
                el.rounded(Radius::PANEL)
                    .border_1()
                    .border_color(cx.theme().border)
            })
            .child(top_bar)
            .when_some(selection_bar, |el, bar| el.child(bar))
            .when_some(filter_bar, |el, bar| el.child(bar))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .when(wide, |el| el.flex_1().min_h_0())
                    .top(mode_slide_y)
                    .opacity(mode_opacity)
                    .child(queue_box),
            )
            .child(bottom_summary)
    }

    fn active_target_banner(
        &self,
        wide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let dark = cx.theme().mode.is_dark();
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let selected_row = self
            .selected
            .and_then(|id| self.rows.iter().find(|r| r.id == id && r.mode == self.mode));

        // Crisp 180ms anchor pulse whenever switching target file (zero outer chrome flicker).
        let sw_t = if cx.reduce_motion() {
            1.0
        } else {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(self.target_switched)
                .as_secs_f32();
            let t = motion::ease_enter((elapsed / 0.180).clamp(0.0, 1.0));
            if t < 1.0 {
                window.request_animation_frame();
            }
            t
        };
        let shift_x = if cx.reduce_motion() {
            px(0.)
        } else {
            px(5.0 * (1.0 - sw_t))
        };
        let content_alpha = 0.78 + 0.22 * sw_t;
        let pulse_glow = (1.0 - sw_t).clamp(0.0, 1.0);

        let banner_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1d2028))
                .blend(cx.theme().primary.opacity(0.06 * pulse_glow))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf8fafd))
                .blend(cx.theme().primary.opacity(0.05 * pulse_glow))
        };

        let mut header = div()
            .id("trial-active-target-banner")
            .flex_none()
            .flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap(Space::CONTROL)
            .px(Space::PANEL)
            .py(px(11.))
            .bg(banner_bg)
            .when(!wide, |el| el.rounded_t(Radius::PANEL))
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.75));

        if let Some(row) = selected_row {
            let sel_id = row.id;
            let filename = row
                .input
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let is_folder = row.folder.is_some();
            let s = self.current();
            let mods = self.modified_params(s);
            let scope_label = if is_folder {
                self.text("文件夹共享作用域", "Folder scope")
            } else {
                self.text("仅当前文件", "Selected file only")
            };
            let scope_bg = if is_folder {
                cx.theme().warning.opacity(if dark { 0.20 } else { 0.16 })
            } else {
                cx.theme().primary.opacity(if dark { 0.22 } else { 0.12 })
            };
            let scope_fg = if is_folder {
                if dark {
                    cx.theme().warning
                } else {
                    cx.theme()
                        .foreground
                        .blend(cx.theme().warning.opacity(0.42))
                }
            } else {
                primary_fg
            };
            let meta_has_gps = self.meta_inspector.target_id == Some(sel_id)
                && self
                    .meta_inspector
                    .report
                    .as_ref()
                    .is_some_and(|r| r.has_gps);
            let can_apply_other = !is_folder
                && self
                    .rows
                    .iter()
                    .any(|r| r.id != sel_id && r.folder.is_none() && r.mode == self.mode);
            let can_run_selected = !self.busy()
                && self.editor_error.is_none()
                && row.included
                && !self.row_runs.contains_key(&sel_id);

            let sub_info = format!(
                "{}  ·  {}",
                self.media_summary(row),
                if mods.is_empty() {
                    self.text("当前使用默认参数", "Using default settings")
                        .to_owned()
                } else if is_folder {
                    if self.english {
                        format!("{} folder-shared parameter(s) customized", mods.len())
                    } else {
                        format!("文件夹已调整 {} 项参数", mods.len())
                    }
                } else if self.english {
                    format!("{} customized parameter(s)", mods.len())
                } else {
                    format!("已单独调整 {} 项参数", mods.len())
                }
            );

            header = header
                .child(
                    div()
                        .relative()
                        .left(shift_x)
                        .opacity(content_alpha)
                        .flex()
                        .items_center()
                        .gap(Space::CARD)
                        .flex_1()
                        .min_w(px(240.))
                        .child(
                            div()
                                .w(px(3.))
                                .h(px(34.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(cx.theme().primary.opacity(0.65 + 0.35 * pulse_glow)),
                        )
                        .child(self.thumbnail_sized(row, "trial-banner-thumb", 42., false, cx))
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
                                        .flex_wrap()
                                        .items_center()
                                        .gap(Space::TIGHT)
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .max_w(px(280.))
                                                .text_size(scaled_px(16.))
                                                .line_height(scaled_px(22.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate()
                                                .child(filename),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .caption()
                                                .px(px(7.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(scope_bg)
                                                .text_color(scope_fg)
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(scope_label),
                                        )
                                        .when(!row.included, |el| {
                                            el.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .caption()
                                                    .px(px(6.))
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(cx.theme().muted)
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(self.text("未参与批处理", "Excluded")),
                                            )
                                        })
                                        .when(meta_has_gps && !s.clear_metadata, |el| {
                                            el.child(
                                                div()
                                                    .id("trial-banner-gps-jump")
                                                    .flex_shrink_0()
                                                    .cursor_pointer()
                                                    .caption()
                                                    .px(px(6.))
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(cx.theme().danger.opacity(0.16))
                                                    .text_color(cx.theme().danger)
                                                    .hover(|st| {
                                                        st.bg(cx.theme().danger.opacity(0.26))
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_details_on_tab(
                                                                sel_id,
                                                                DetailTab::Metadata,
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(self.text("含 GPS 隐私", "GPS EXIF")),
                                            )
                                        })
                                        .when(s.clear_metadata, |el| {
                                            el.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .caption()
                                                    .px(px(6.))
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(cx.theme().success.opacity(0.16))
                                                    .text_color(cx.theme().success)
                                                    .child(self.text("导出脱敏", "Scrubbing")),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .caption()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(sub_info),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::TIGHT)
                        .flex_shrink_0()
                        .when(can_apply_other, |el| {
                            el.child(
                                parameter_action("trial-apply-all", cx)
                                    .parameter_help(
                                        self.text("应用到其他独立文件", "Apply to other files"),
                                        parameter_help::APPLY_ALL,
                                        cx,
                                    )
                                    .accessibility_id("trial.apply-all")
                                    .label(self.text("同步到全部", "Apply to all"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(|this, _, _, cx| this.apply_to_all(cx))),
                            )
                        })
                        .child(
                            ui_button::compact_action(
                                "trial-banner-details",
                                Treatment::Secondary,
                                cx,
                            )
                            .h(px(30.))
                            .px(px(10.))
                            .caption()
                            .icon(IconName::Info)
                            .label(self.text("详情 / 隐私", "Details & Privacy"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.open_details(sel_id, window, cx);
                                },
                            )),
                        )
                        .child(
                            action("trial-run-selected", Treatment::Secondary, cx)
                                .h(px(30.))
                                .px(px(11.))
                                .caption()
                                .icon(IconName::Play)
                                .accessibility_id("trial.run-selected")
                                .label(self.text("仅处理此项", "Run This File"))
                                .tooltip(self.text(
                                    "仅对当前选中的单个文件执行转换（批量处理请点击左下角「全部开始」）",
                                    "Process only this selected file (use Start All at bottom-left for the whole queue)",
                                ))
                                .disabled(!can_run_selected)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let selected = this.selected;
                                    this.start_matching(|r| Some(r.id) == selected, window, cx)
                                })),
                        ),
                );
        } else {
            let mode_name = match self.mode {
                Mode::Media => self.text("影音模式", "Media mode"),
                Mode::Audio => self.text("音频模式", "Audio mode"),
                Mode::Image => self.text("图片模式", "Image mode"),
                Mode::Pdf => self.text("PDF 模式", "PDF mode"),
            };
            let mode_icon: gpui_kit::AnyElement = match self.mode {
                Mode::Media => Icon::new(IconName::Play).size(px(18.)).into_any_element(),
                Mode::Audio => Icon::new(IconName::Mic).size(px(18.)).into_any_element(),
                Mode::Image => ui_button::image_icon().size(px(18.)).into_any_element(),
                Mode::Pdf => Icon::new(IconName::FileText)
                    .size(px(18.))
                    .into_any_element(),
            };
            header = header
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::CARD)
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .size(px(40.))
                                .rounded(Radius::CONTROL)
                                .bg(cx.theme().primary.opacity(0.14))
                                .text_color(primary_fg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(mode_icon),
                        )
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
                                        .gap(Space::TIGHT)
                                        .child(
                                            div()
                                                .text_size(scaled_px(16.))
                                                .line_height(scaled_px(22.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(self.text(
                                                    "默认处理参数",
                                                    "Default parameters",
                                                )),
                                        )
                                        .child(
                                            div()
                                                .caption()
                                                .px(px(7.))
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(cx.theme().muted)
                                                .text_color(cx.theme().muted_foreground)
                                                .child(mode_name),
                                        ),
                                )
                                .child(
                                    div()
                                        .caption()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(self.text(
                                            "左侧拖入或添加文件后，可针对单个文件独立调参并实时对比预览",
                                            "Drop or add files on the left to customize per-file settings and live preview",
                                        )),
                                ),
                        ),
                )
                .child(
                    action("trial-banner-add", Treatment::Secondary, cx)
                        .icon(ui_button::plus())
                        .label(self.text("添加文件", "Add files"))
                        .disabled(self.busy())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.prompt(false, false, window, cx)
                        })),
                );
        }
        header
    }

    fn output_target_card(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1c2028))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };
        let card_border = cx.theme().border.opacity(if dark { 0.85 } else { 0.80 });

        let selected_row = self
            .selected
            .and_then(|id| self.rows.iter().find(|r| r.id == id && r.mode == self.mode));
        let s = self.current();
        let preview_input_path = selected_row
            .map(|r| r.input.as_path())
            .unwrap_or_else(|| std::path::Path::new("sample.mp4"));
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let planned_name = core::output_name(preview_input_path, &self.value(PATTERN, cx), s).ok();

        let out_label = self.text(
            "输出目录（空=源目录/FFCraft-output）",
            "Output folder (empty=source/FFCraft-output)",
        );
        let output_dir_val = self.value(OUTPUT, cx);
        let pattern_val = self.value(PATTERN, cx);
        let output_has_err = self.is_field_invalid(OUTPUT) || self.is_field_invalid(PATTERN);
        let output_customized =
            !output_dir_val.trim().is_empty() || pattern_val.trim() != "{name}_FFCraft_{label}";
        let output_expanded = self.is_section_expanded("sec-output-settings") || output_has_err;
        let out_chev_t = motion::value_asymmetric(
            "sec-output-chev",
            output_expanded,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let out_chev_rot = if cx.reduce_motion() {
            if output_expanded {
                std::f32::consts::PI
            } else {
                0.
            }
        } else {
            out_chev_t * std::f32::consts::PI
        };
        let mut output_card = div()
            .id("trial-output-settings")
            .role(Role::Group)
            .accessibility_id("trial.output-settings")
            .flex()
            .flex_col()
            .p(px(12.))
            .rounded(Radius::CONTROL)
            .bg(card_bg)
            .border_1()
            .border_color(if output_has_err {
                cx.theme().danger.opacity(0.55)
            } else {
                card_border
            })
            .child(
                div()
                    .id("trial-toggle-output-opts")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::TIGHT)
                    .cursor_pointer()
                    .rounded(Radius::CONTROL)
                    .py(px(1.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_section("sec-output-settings", cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::TIGHT)
                            .min_w_0()
                            .child(Icon::new(IconName::FolderOpen).size(px(14.)))
                            .child(
                                div()
                                    .caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.text("输出目标", "Output target")),
                            )
                            .when(output_customized, |el| {
                                el.child(
                                    div()
                                        .caption()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(cx.theme().primary.opacity(if dark {
                                            0.18
                                        } else {
                                            0.11
                                        }))
                                        .text_color(primary_fg)
                                        .child(self.text("已自定义", "Custom")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .flex_shrink_0()
                            .caption()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.text("目录与命名", "Folder & naming"))
                            .child(
                                Icon::new(IconName::ChevronDown)
                                    .size(px(13.))
                                    .text_color(cx.theme().muted_foreground)
                                    .rotate(gpui_kit::radians(out_chev_rot)),
                            ),
                    ),
            )
            .when_some(planned_name, |el, name| {
                el.child(
                    div()
                        .mt(Space::CONTROL)
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(Radius::CONTROL)
                        .bg(cx.theme().muted.opacity(if dark { 0.45 } else { 0.65 }))
                        .border_1()
                        .border_color(cx.theme().border.opacity(0.65))
                        .child(
                            div()
                                .flex_shrink_0()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.text("预计输出", "Output")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .caption()
                                .font_family(cx.theme().mono_font_family.clone())
                                .whitespace_normal()
                                .child(selectable_text("trial-output-planned-name", name)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text("不覆盖原文件", "Safe")),
                        ),
                )
            });

        if let Some((out_prog, out_alpha, measure)) = motion::collapse_progress_with_hint(
            "trial-output-opts-body",
            output_expanded,
            Some(px(138.)),
            window,
            cx,
        ) {
            let output_fields = div()
                .pt(Space::CONTROL)
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::TIGHT)
                        .min_w_0()
                        .child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(out_label),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::TIGHT)
                                .min_w_0()
                                .child(
                                    div().flex_1().min_w_0().child(input_field_invalid(
                                        &self.fields[OUTPUT],
                                        "trial.output",
                                        Input::new(&self.fields[OUTPUT])
                                            .id("trial.output")
                                            .accessibility_id("trial.output")
                                            .aria_label(out_label)
                                            .disabled(self.busy()),
                                        !self.busy(),
                                        self.is_field_invalid(OUTPUT),
                                        window,
                                        cx,
                                    )),
                                )
                                .child(
                                    ui_button::compact_action(
                                        "trial-output-choose",
                                        Treatment::Secondary,
                                        cx,
                                    )
                                    .flex_shrink_0()
                                    .h(px(30.))
                                    .px(px(10.))
                                    .caption()
                                    .icon(IconName::FolderOpen)
                                    .label(self.text("目录", "Browse"))
                                    .disabled(self.busy())
                                    .on_click(cx.listener(
                                        |this, _, window, cx| this.prompt(true, true, window, cx),
                                    )),
                                ),
                        ),
                )
                .child(self.field(
                    PATTERN,
                    self.text(
                        "输出命名模板：{name}、{label}",
                        "Naming template: {name}, {label}",
                    ),
                    window,
                    cx,
                ));
            output_card = output_card.child(motion::wrap_collapse(
                output_expanded,
                out_prog,
                out_alpha,
                &measure,
                px(0.),
                output_fields,
            ));
        }

        output_card
    }

    fn center_stage_placeholder(&self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dark = cx.theme().mode.is_dark();
        let card_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1c2028))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
        };
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let (title, hint, icon_el): (&'static str, &'static str, gpui_kit::AnyElement) =
            match self.mode {
                Mode::Media => (
                    self.text("实时对比预览舞台", "Live comparison stage"),
                    self.text(
                        "拖入视频或点击添加文件，即可在软件内 60fps 播放、分屏对比画质并实时试压 5 秒",
                        "Drop or add videos for built-in 60fps playback, split comparison, and 5s test clips",
                    ),
                    Icon::new(IconName::Play).size(px(22.)).into_any_element(),
                ),
                Mode::Audio => (
                    self.text("音频波形与响度舞台", "Audio waveform & loudness stage"),
                    self.text(
                        "添加音频文件后，可在此实时预览波形对比、峰值/均值响度及内置无损听感切换",
                        "Add audio files to preview live waveforms, loudness metrics, and instant A/B listening",
                    ),
                    Icon::new(IconName::Mic).size(px(22.)).into_any_element(),
                ),
                Mode::Image => (
                    self.text("图片画质与体积对比舞台", "Image quality & size stage"),
                    self.text(
                        "添加图片后，右侧调整格式或质量时可在此实时分屏对比细节并测算真实输出体积",
                        "Add images to compare before/after details and measure real output byte size live",
                    ),
                    ui_button::image_icon().size(px(22.)).into_any_element(),
                ),
                Mode::Pdf => (
                    self.text("PDF 页面预览舞台", "PDF page preview stage"),
                    self.text(
                        "添加 PDF 或图片文件后，可在此逐页预览排版、旋转、水印及压缩效果",
                        "Add PDF or image files to preview pages, rotation, watermarks, and compression",
                    ),
                    Icon::new(IconName::FileText)
                        .size(px(22.))
                        .into_any_element(),
                ),
            };
        div()
            .w_full()
            .min_w_0()
            .min_h(px(248.))
            .p(Space::PANEL)
            .rounded(Radius::PANEL)
            .bg(card_bg)
            .border_1()
            .border_color(cx.theme().border.opacity(if dark { 0.85 } else { 0.78 }))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(Space::CARD)
            .child(
                div()
                    .size(px(46.))
                    .rounded(Radius::PANEL)
                    .bg(cx.theme().primary.opacity(if dark { 0.16 } else { 0.10 }))
                    .text_color(primary_fg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_el),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .max_w(px(380.))
                    .child(
                        div()
                            .body_text()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .caption()
                            .text_center()
                            .text_color(cx.theme().muted_foreground)
                            .child(selectable_text("trial-stage-empty-hint", hint)),
                    ),
            )
            .child(
                action("trial-stage-empty-add", Treatment::Secondary, cx)
                    .icon(ui_button::plus())
                    .label(self.text("添加文件开始预览", "Add files to preview"))
                    .disabled(self.busy())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.prompt(false, false, window, cx)),
                    ),
            )
    }

    fn developer_console_drawer(
        &self,
        docked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let cli_scroll = scroll_handle("cli-scroll-position", window, cx);
        let dark = cx.theme().mode.is_dark();
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let drawer_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x191d24))
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xfafbfd))
        };
        let console_open = self.console_open;
        let console_chev_t = motion::value_asymmetric(
            "trial-console-open-chev",
            console_open,
            motion::EXPAND,
            motion::COLLAPSE,
            window,
            cx,
        );
        let console_chev_rot = if cx.reduce_motion() {
            if console_open {
                std::f32::consts::PI
            } else {
                0.
            }
        } else {
            console_chev_t * std::f32::consts::PI
        };

        let mut drawer =
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .min_w_0()
                .bg(drawer_bg)
                .when(docked, |el| {
                    el.border_t_1()
                        .border_color(cx.theme().border.opacity(if dark { 0.90 } else { 0.85 }))
                        .px(Space::PANEL)
                        .py(px(7.))
                })
                .when(!docked, |el| {
                    el.p(px(12.))
                        .rounded(Radius::CONTROL)
                        .border_1()
                        .border_color(cx.theme().border.opacity(if dark { 0.85 } else { 0.80 }))
                })
                .child(
                    div()
                        .id("trial-command-preview-header")
                        .role(Role::Group)
                        .accessibility_id("trial.command-preview-header")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(Space::TIGHT)
                        .cursor_pointer()
                        .rounded(Radius::CONTROL)
                        .py(px(2.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.console_open = !this.console_open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::TIGHT)
                                .min_w_0()
                                .child(
                                    div()
                                        .size(px(7.))
                                        .rounded_full()
                                        .flex_none()
                                        .bg(cx.theme().success),
                                )
                                .child(
                                    div()
                                        .caption()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(self.text("开发者控制台", "Developer console")),
                                )
                                .when(!self.mcp_events.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .px(px(5.))
                                            .rounded_full()
                                            .bg(cx.theme().primary.opacity(if dark {
                                                0.20
                                            } else {
                                                0.12
                                            }))
                                            .text_color(primary_fg)
                                            .text_size(px(10.))
                                            .child(format!("MCP {}", self.mcp_events.len())),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(
                                    div()
                                        .caption()
                                        .truncate()
                                        .max_w(px(180.))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(self.text(
                                            "ffc 命令 / MCP / 终端",
                                            "ffc CLI / MCP / Terminal",
                                        )),
                                )
                                .child(
                                    Icon::new(IconName::ChevronUp)
                                        .size(px(13.))
                                        .text_color(cx.theme().muted_foreground)
                                        .rotate(gpui_kit::radians(console_chev_rot)),
                                ),
                        ),
                );

        if let Some((c_prog, c_alpha, measure)) = motion::collapse_progress_with_hint(
            "trial-console-panel-body",
            console_open,
            Some(px(224.)),
            window,
            cx,
        ) {
            let cli_t = motion::value_asymmetric(
                "trial-cli-expand-t",
                self.cli_expanded,
                motion::EXPAND,
                motion::COLLAPSE,
                window,
                cx,
            );
            let cli_h = if self.console_tab == ConsoleTab::Terminal {
                motion::px_lerp(px(92.), px(196.), cli_t)
            } else {
                motion::px_lerp(px(104.), px(216.), cli_t)
            };
            let mcp_badge =
                (!self.mcp_events.is_empty()).then(|| self.mcp_events.len().to_string());
            let tab_bar = self.underline_tabs(
                "trial-console-tabs",
                vec![
                    (
                        ConsoleTab::FftCommand,
                        "console-tab-fft",
                        self.text("ffc 命令", "ffc CLI"),
                        false,
                        None,
                    ),
                    (
                        ConsoleTab::McpLog,
                        "console-tab-mcp",
                        self.text("MCP 输出", "MCP log"),
                        false,
                        mcp_badge,
                    ),
                    (
                        ConsoleTab::Terminal,
                        "console-tab-term",
                        self.text("终端", "Terminal"),
                        false,
                        None,
                    ),
                ],
                self.console_tab,
                window,
                cx,
                |this, tab, _, cx| {
                    this.console_tab = tab;
                    if tab == ConsoleTab::McpLog {
                        this.refresh_mcp_events_async(cx);
                    }
                    cx.notify();
                },
            );

            let console_body: gpui_kit::AnyElement = match self.console_tab {
                ConsoleTab::FftCommand => div()
                    .flex()
                    .items_start()
                    .gap(Space::CONTROL)
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().success)
                            .child("ffc>"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(selectable_text("console-cli-preview", self.preview(cx))),
                    )
                    .into_any_element(),
                ConsoleTab::McpLog => {
                    if self.mcp_events.is_empty() {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .text_color(cx.theme().muted_foreground)
                            .child(selectable_text(
                                "console-mcp-empty-hint",
                                self.text(
                                    "暂无 MCP 调用记录。当 Codex / Claude / Cursor 调用 ffcraft-mcp 工具时，此处实时展示每次请求与输出摘要。",
                                    "No MCP events yet. Tool calls from Codex / Claude / Cursor via `ffcraft-mcp` appear here live.",
                                ),
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .children(self.mcp_events.iter().rev().take(40).enumerate().map(
                                |(idx, ev)| {
                                    let badge_color = if ev.ok {
                                        cx.theme().success
                                    } else {
                                        cx.theme().danger
                                    };
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(badge_color)
                                                        .child(if ev.ok {
                                                            "[OK]"
                                                        } else {
                                                            "[ERR]"
                                                        }),
                                                )
                                                .child(div().text_color(primary_fg).child(
                                                    selectable_text(
                                                        ("console-mcp-tool", idx),
                                                        ev.tool.clone(),
                                                    ),
                                                ))
                                                .child(
                                                    div()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(selectable_text(
                                                            ("console-mcp-meta", idx),
                                                            format!(
                                                                "{} · {}ms",
                                                                if ev.client.is_empty() {
                                                                    "MCP"
                                                                } else {
                                                                    &ev.client
                                                                },
                                                                ev.duration_ms
                                                            ),
                                                        )),
                                                ),
                                        )
                                        .when(!ev.output_preview.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_color(cx.theme().foreground.opacity(0.82))
                                                    .whitespace_normal()
                                                    .child(selectable_text(
                                                        ("console-mcp-out", idx),
                                                        ev.output_preview.clone(),
                                                    )),
                                            )
                                        })
                                },
                            ))
                            .into_any_element()
                    }
                }
                ConsoleTab::Terminal => div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(self.terminal_lines.iter().enumerate().map(|(idx, line)| {
                        let color = match line.kind {
                            TerminalLineKind::Command => cx.theme().success,
                            TerminalLineKind::Success => primary_fg,
                            TerminalLineKind::Error => cx.theme().danger,
                            TerminalLineKind::Info => cx.theme().muted_foreground,
                            TerminalLineKind::Output => cx.theme().foreground,
                        };
                        div()
                            .whitespace_normal()
                            .text_color(color)
                            .child(selectable_text(
                                ("console-term-line", idx),
                                line.text.clone(),
                            ))
                    }))
                    .when(self.terminal_running, |el| {
                        el.child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text("执行中…", "Running…")),
                        )
                    })
                    .into_any_element(),
            };

            let mut console_actions = div().flex().items_center().justify_end().gap(Space::TIGHT);
            match self.console_tab {
                ConsoleTab::FftCommand => {
                    console_actions = console_actions
                        .child(
                            ui_button::compact_action(
                                "trial-cli-to-term",
                                Treatment::Secondary,
                                cx,
                            )
                            .caption()
                            .label(self.text("填入终端", "Run in console"))
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.fill_terminal_with_preview(window, cx);
                                },
                            )),
                        )
                        .child(self.copy_button(window, cx));
                }
                ConsoleTab::McpLog => {
                    console_actions = console_actions
                        .child(
                            ui_button::compact_action(
                                "trial-mcp-log-refresh",
                                Treatment::Secondary,
                                cx,
                            )
                            .caption()
                            .label(self.text("刷新", "Refresh"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_mcp_events_async(cx);
                            })),
                        )
                        .child(
                            ui_button::button("trial-mcp-log-clear")
                                .ghost()
                                .h(px(26.))
                                .px(Space::CONTROL)
                                .caption()
                                .label(self.text("清空", "Clear"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_mcp_events_async(cx);
                                })),
                        );
                }
                ConsoleTab::Terminal => {
                    console_actions = console_actions.child(
                        ui_button::button("trial-term-clear")
                            .ghost()
                            .h(px(26.))
                            .px(Space::CONTROL)
                            .caption()
                            .label(self.text("清空", "Clear"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.terminal_lines.clear();
                                cx.notify();
                            })),
                    );
                }
            }
            console_actions = console_actions.child(
                ui_button::button("trial-cli-expand")
                    .ghost()
                    .h(px(26.))
                    .px(Space::CONTROL)
                    .caption()
                    .label(if self.cli_expanded {
                        self.text("常规高度", "Compact")
                    } else {
                        self.text("加高视图", "Taller")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cli_expanded = !this.cli_expanded;
                        cx.notify();
                    })),
            );

            let console_subtitle = match self.console_tab {
                ConsoleTab::FftCommand => self.text("ffc 命令结构", "ffc command"),
                ConsoleTab::McpLog => self.text("MCP 实时输出", "MCP live stream"),
                ConsoleTab::Terminal => self.text("交互命令行", "interactive console"),
            };

            let mut console_box = div()
                .rounded(Radius::CONTROL)
                .border_1()
                .border_color(cx.theme().border.opacity(0.66))
                .bg(Surface::Command.background(cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(Space::CARD)
                        .py(px(6.))
                        .border_b_1()
                        .border_color(cx.theme().border.opacity(0.52))
                        .font_family(cx.theme().mono_font_family.clone())
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(div().child("ffcraft"))
                        .child(div().child(console_subtitle)),
                )
                .child(
                    div()
                        .id("trial-cli")
                        .track_scroll(&cli_scroll)
                        .h(cli_h)
                        .overflow_y_scroll()
                        .px(Space::CARD)
                        .py(Space::CONTROL)
                        .font_family(cx.theme().mono_font_family.clone())
                        .caption()
                        .text_color(cx.theme().foreground)
                        .child(console_body),
                )
                .relative()
                .child(scroll_edges(cli_scroll, cx.theme().tab_bar_segmented));

            if self.console_tab == ConsoleTab::Terminal {
                console_box = console_box.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::TIGHT)
                        .px(Space::CONTROL)
                        .py(px(6.))
                        .border_t_1()
                        .border_color(cx.theme().border.opacity(0.56))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(cx.theme().mono_font_family.clone())
                                .caption()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().success)
                                .child("ffc>"),
                        )
                        .child(
                            div().flex_1().min_w_0().child(input_field(
                                &self.terminal_input,
                                "trial.console-input",
                                Input::new(&self.terminal_input)
                                    .id("trial.console-input")
                                    .accessibility_id("trial.console-input")
                                    .aria_label(self.text("命令行输入", "Console command input")),
                                !self.terminal_running,
                                window,
                                cx,
                            )),
                        )
                        .child(if self.terminal_running {
                            ui_button::compact_action(
                                "trial-console-stop",
                                Treatment::SoftDanger,
                                cx,
                            )
                            .label(self.text("停止", "Stop"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stop_terminal_command(cx);
                            }))
                        } else {
                            ui_button::compact_action("trial-console-run", Treatment::Primary, cx)
                                .label(self.text("运行", "Run"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let cmd = this.terminal_input.read(cx).value().to_string();
                                    this.run_terminal_command(cmd, window, cx);
                                }))
                        }),
                );
            }

            let expanded_inner = div()
                .pt(Space::TIGHT)
                .pb(if docked { px(4.) } else { px(0.) })
                .flex()
                .flex_col()
                .gap(Space::CONTROL)
                .min_w_0()
                .child(tab_bar)
                .child(console_box)
                .child(console_actions);
            drawer = drawer.child(motion::wrap_collapse(
                console_open,
                c_prog,
                c_alpha,
                &measure,
                px(0.),
                expanded_inner,
            ));
        }

        drawer
    }

    fn detail_workbench_panel(
        &self,
        wide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let work_scroll_id = match self.mode {
            Mode::Media => "work-scroll-media",
            Mode::Audio => "work-scroll-audio",
            Mode::Image => "work-scroll-image",
            Mode::Pdf => "work-scroll-pdf",
        };
        let work_scroll = scroll_handle(work_scroll_id, window, cx);
        let stage_scroll = scroll_handle("trial-stage-scroll-pos", window, cx);
        let two_column_body = wide && self.workbench_width.get() >= scaled_px(700.);

        let workbench_measured = self.workbench_width.clone();
        let panel = div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(Surface::Stage.background(cx))
            .when(wide, |el| {
                el.h_full()
                    .min_h_0()
                    .overflow_hidden()
                    .on_prepaint(move |bounds, _, _| {
                        if bounds.size.width > px(1.) {
                            workbench_measured.set(bounds.size.width);
                        }
                    })
            })
            .when(!wide, |el| {
                el.rounded(Radius::PANEL)
                    .border_1()
                    .border_color(cx.theme().border)
                    .overflow_hidden()
            })
            .child(self.active_target_banner(wide, window, cx));

        if two_column_body {
            // Scheme A: Center main stage (fixed live preview + output target + bottom docked
            // collapsible developer console drawer) | 1px draggable divider | Rightmost tinted
            // Parameters Inspector (sticky header + independent vertical scroll).
            let stage_content = div()
                .flex()
                .flex_col()
                .gap(Space::CARD)
                .px(Space::PANEL)
                .py(Space::CARD)
                .w_full()
                .min_w_0()
                .child(self.preview_stage(false, window, cx).unwrap_or_else(|| {
                    self.center_stage_placeholder(window, cx).into_any_element()
                }))
                .child(self.output_target_card(window, cx));

            let stage_bg_solid = Surface::Stage
                .background(cx)
                .as_solid()
                .unwrap_or(cx.theme().background);
            let center_stage = div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(Surface::Stage.background(cx))
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("trial-stage-scroll")
                                .track_scroll(&stage_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(stage_content),
                        )
                        .child(scroll_edges(stage_scroll.clone(), stage_bg_solid))
                        .vertical_scrollbar(&stage_scroll),
                )
                .child(self.developer_console_drawer(true, window, cx));

            let inspector_bg_solid = Surface::Files
                .background(cx)
                .as_solid()
                .unwrap_or(cx.theme().colors.list);
            let show_media_tabs = self.mode == Mode::Media
                && !self.current().format.audio_only()
                && self.current().format != Format::Gif;
            let inspector_header = div()
                .flex_none()
                .w_full()
                .px(px(14.))
                .pt(Space::CARD)
                .when(!show_media_tabs, |el| {
                    el.pb(Space::CONTROL)
                        .border_b_1()
                        .border_color(cx.theme().border.opacity(0.75))
                })
                .child(self.parameter_inspector_header(window, cx));
            let inspector_body = div()
                .px(px(14.))
                .py(Space::CARD)
                .w_full()
                .min_w_0()
                .child(self.parameter_inspector_body(window, cx));
            let right_inspector = div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(Surface::Files.background(cx))
                .child(inspector_header)
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("trial-work-scroll")
                                .track_scroll(&work_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(inspector_body),
                        )
                        .child(scroll_edges(work_scroll.clone(), inspector_bg_solid))
                        .vertical_scrollbar(&work_scroll),
                );

            panel.child(
                div().flex().flex_1().min_w_0().min_h_0().child(
                    h_resizable("trial-workbench-split")
                        .with_handle_appearance(Rc::new(|handle, window, cx| {
                            let target = match handle.state() {
                                ResizeHandleState::Idle => 0.0,
                                ResizeHandleState::Hovered => 0.70,
                                ResizeHandleState::Pressed | ResizeHandleState::Dragging => 1.0,
                            };
                            let reveal = motion::value(
                                "trial-inspector-divider-grip",
                                target,
                                motion::ROW,
                                window,
                                cx,
                            );
                            Some(
                                div()
                                    .w(px(1.))
                                    .h_full()
                                    .bg(cx.theme().border.opacity(0.90))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_none()
                                            .ml(px(-1.))
                                            .w(px(3.))
                                            .h(px(16. + 32. * reveal))
                                            .rounded_full()
                                            .bg(cx.theme().primary)
                                            .opacity(reveal),
                                    )
                                    .into_any_element(),
                            )
                        }))
                        .child(
                            resizable_panel()
                                .size_range(px(340.)..Pixels::MAX)
                                .child(center_stage),
                        )
                        .child(
                            resizable_panel()
                                .size(px(368.))
                                .size_range(px(316.)..px(480.))
                                .flex_none()
                                .child(right_inspector),
                        ),
                ),
            )
        } else {
            let body_content = div()
                .flex()
                .flex_col()
                .gap(Space::CARD)
                .px(Space::PANEL)
                .py(Space::CARD)
                .w_full()
                .min_w_0()
                .when_some(self.preview_stage(false, window, cx), |el, stage| {
                    el.child(stage)
                })
                .child(self.parameter_content_column(window, cx))
                .child(self.output_target_card(window, cx))
                .child(self.developer_console_drawer(false, window, cx));

            if wide {
                panel.child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("trial-work-scroll")
                                .track_scroll(&work_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(body_content),
                        )
                        .child(scroll_edges(
                            work_scroll.clone(),
                            Surface::Stage
                                .background(cx)
                                .as_solid()
                                .unwrap_or(cx.theme().background),
                        ))
                        .vertical_scrollbar(&work_scroll),
                )
            } else {
                panel.child(body_content)
            }
        }
    }

    #[inline(never)]
    fn workspace_body(
        &self,
        wide: bool,
        open: f32,
        layout_opacity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let spacing = Space::CARD;
        let mut body = div().flex().flex_1().min_h_0();
        if wide {
            body = body.child(
                div().flex().flex_1().min_w_0().min_h_0().child(
                    h_resizable("trial-columns")
                        .with_handle_appearance(Rc::new(|handle, window, cx| {
                            let target = match handle.state() {
                                ResizeHandleState::Idle => 0.0,
                                ResizeHandleState::Hovered => 0.70,
                                ResizeHandleState::Pressed | ResizeHandleState::Dragging => 1.0,
                            };
                            let reveal = motion::value(
                                "trial-divider-grip",
                                target,
                                motion::ROW,
                                window,
                                cx,
                            );
                            Some(
                                div()
                                    .w(px(1.))
                                    .h_full()
                                    .bg(cx.theme().border.opacity(0.85))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_none()
                                            .ml(px(-1.))
                                            .w(px(3.))
                                            .h(px(16. + 32. * reveal))
                                            .rounded_full()
                                            .bg(cx.theme().primary)
                                            .opacity(reveal),
                                    )
                                    .into_any_element(),
                            )
                        }))
                        .child(
                            resizable_panel()
                                .size(self.workflow_width.get())
                                .size_range(if open == 1. && !self.workflow_collapsed {
                                    px(124.)..px(156.)
                                } else {
                                    let width =
                                        motion::px_lerp(px(56.), self.workflow_width.get(), open);
                                    width..width
                                })
                                .flex_none()
                                .child(
                                    div()
                                        .size_full()
                                        .overflow_hidden()
                                        .when(open == 1., |nav| {
                                            let measured = self.workflow_width.clone();
                                            nav.on_prepaint(move |bounds, _, _| {
                                                measured.set(bounds.size.width)
                                            })
                                        })
                                        .child(self.navigation(wide, open, window, cx)),
                                ),
                        )
                        .child(
                            resizable_panel()
                                .size(px(324.))
                                .size_range(px(276.)..px(440.))
                                .flex_none()
                                .child(
                                    div()
                                        .size_full()
                                        .overflow_hidden()
                                        .child(self.files_sidebar_panel(wide, window, cx)),
                                ),
                        )
                        .child(
                            resizable_panel().size_range(px(540.)..Pixels::MAX).child(
                                div()
                                    .size_full()
                                    .overflow_hidden()
                                    .child(self.detail_workbench_panel(wide, window, cx)),
                            ),
                        ),
                ),
            );
        } else {
            let single_scroll = scroll_handle("single-scroll-position", window, cx);
            body = body.child(
                div()
                    .id("trial-single-scroll")
                    .track_scroll(&single_scroll)
                    .flex()
                    .gap(Space::CARD)
                    .p(spacing)
                    .w_full()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex_col()
                    .child(self.navigation(wide, open, window, cx))
                    .child(self.files_sidebar_panel(wide, window, cx).flex_none())
                    .child(self.detail_workbench_panel(wide, window, cx).flex_none()),
            );
            body = body
                .flex_col()
                .relative()
                .child(scroll_edges(single_scroll.clone(), cx.theme().background))
                .vertical_scrollbar(&single_scroll);
        }
        body.opacity(layout_opacity)
    }

    #[inline(never)]
    fn footer_mcp_status_button(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let (mcp_dot, mcp_label, mcp_tooltip) = match self.mcp_overview.summary {
            core::McpConnectionSummary::Busy => {
                let tool = self.mcp_overview.active_tool().unwrap_or("working");
                (
                    cx.theme().primary,
                    self.text("MCP · 处理中", "MCP · Busy").to_owned(),
                    if self.english {
                        format!("MCP active — running tool `{tool}`. Click for details.")
                    } else {
                        format!("MCP 活跃执行中 · 正在调用 `{tool}`，点击查看详情")
                    },
                )
            }
            core::McpConnectionSummary::Connected => {
                let count = self.mcp_overview.sessions.len();
                let label = if count <= 1 {
                    self.text("MCP · 已连接", "MCP · Connected").to_owned()
                } else if self.english {
                    format!("MCP · {count} Connected")
                } else {
                    format!("MCP · {count} 已连接")
                };
                let clients = self
                    .mcp_overview
                    .sessions
                    .iter()
                    .map(|s| s.display_client())
                    .collect::<Vec<_>>()
                    .join(", ");
                let tip = if self.english {
                    format!("MCP connected ({clients}). Click to inspect live sessions.")
                } else {
                    format!("MCP 已连接（{clients}），点击查看实时会话")
                };
                (cx.theme().success, label, tip)
            }
            core::McpConnectionSummary::Standby => {
                let cfg_n = self.mcp_overview.configured_client_count();
                let tip = if self.english {
                    format!(
                        "MCP ready on standby ({cfg_n} AI client(s) configured). Click to view details or connect."
                    )
                } else {
                    format!(
                        "MCP 待机就绪（已检测到 {cfg_n} 个已配置的 AI 客户端），点击查看连接详情"
                    )
                };
                (
                    cx.theme().warning,
                    self.text("MCP · 待机", "MCP · Standby").to_owned(),
                    tip,
                )
            }
            core::McpConnectionSummary::Disconnected => (
                cx.theme().muted_foreground,
                self.text("MCP · 未连接", "MCP · Offline").to_owned(),
                self.text(
                    "当前未连接 AI 客户端，点击查看 MCP 状态与一键接入方式",
                    "No active MCP session — click to view status and one-click AI client setup",
                )
                .to_owned(),
            ),
            core::McpConnectionSummary::Unavailable => (
                cx.theme().muted_foreground.opacity(0.65),
                self.text("MCP · 未就绪", "MCP · Unavailable").to_owned(),
                self.text(
                    "当前目录未找到 ffc.exe（发布包会自动内置），点击查看详情",
                    "ffc.exe not found beside this executable — click for details",
                )
                .to_owned(),
            ),
        };
        ui_button::status_pill("trial-mcp-status", cx)
            .accessibility_id("trial.mcp-status")
            .tooltip(mcp_tooltip)
            .on_click(cx.listener(|this, _, window, cx| {
                this.refresh_mcp_overview(cx);
                this.show_mcp_sheet(window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .caption()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().size(px(6.)).rounded_full().bg(mcp_dot))
                    .child(mcp_label),
            )
            .into_any_element()
    }

    #[inline(never)]
    fn footer_right_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let gear_progress = motion::value_curved(
            "trial-settings-gear-spin",
            self.settings_spin as f32,
            Duration::from_millis(340),
            window,
            cx,
        );
        let gear_angle = if cx.reduce_motion() {
            0.
        } else {
            gear_progress * std::f32::consts::PI
        };
        let hw_label = if self.has_hardware_encoder {
            format!("GPU · {}", self.hardware_summary)
        } else {
            self.text("CPU 软件引擎", "CPU Software").to_owned()
        };
        div()
            .flex()
            .items_center()
            .gap(Space::TIGHT)
            .flex_shrink_0()
            .child(self.footer_mcp_status_button(cx))
            .child(
                ui_button::status_pill("trial-hardware-info", cx)
                    .accessibility_id("trial.hardware-info")
                    .tooltip(self.text(
                        "点击查看 GPU 硬件编码通道与引擎加速说明",
                        "Click to view GPU hardware encoder backends & acceleration info",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_hardware_sheet(window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .caption()
                            .text_color(cx.theme().muted_foreground)
                            .child(div().size(px(6.)).rounded_full().bg(
                                if self.has_hardware_encoder {
                                    cx.theme().success
                                } else {
                                    cx.theme().muted_foreground
                                },
                            ))
                            .child(hw_label),
                    ),
            )
            .child(
                ui_button::button("trial-settings")
                    .ghost()
                    .icon(Icon::new(IconName::Settings).rotate(gpui_kit::radians(gear_angle)))
                    .accessibility_id("trial.settings")
                    .tooltip(self.text("打开设置", "Open settings"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.settings_spin = this.settings_spin.wrapping_add(1);
                        this.open_settings(window, cx);
                    })),
            )
    }

    #[inline(never)]
    fn workspace_footer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let status = self.footer_status();
        let running = !self.running.is_empty();
        let ready_count = self
            .rows
            .iter()
            .filter(|r| r.mode == self.mode && r.included && !self.row_runs.contains_key(&r.id))
            .count();
        let can_start = ready_count > 0;
        let failed_count = self.failed_rows_in_mode().len();
        let start_label: String = if running && !can_start {
            self.text("处理中", "Processing").to_owned()
        } else if ready_count > 1 {
            if self.english {
                format!("Start All ({ready_count})")
            } else {
                format!("全部开始 ({ready_count})")
            }
        } else {
            self.text("全部开始", "Start All").to_owned()
        };
        if running && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let start_disabled = self.busy() || self.editor_error.is_some() || (running && !can_start);
        let dark = cx.theme().mode.is_dark();
        let status_hover = if dark {
            gpui_kit::white().opacity(0.06)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.06)
        };
        let has_notice = !self.notice.text(self.english).is_empty();

        // Middle status / diagnostics region with strict overflow boundary so long text
        // NEVER collides with right-hand MCP/GPU status pills.
        let status_region: gpui_kit::AnyElement = if let Some(err) = self.editor_error.clone() {
            let tip = if self.english {
                format!("{err} — Click to inspect & locate field")
            } else {
                format!("{err} — 点击查看错误详情并定位到出错参数")
            };
            div()
                .id("trial-editor-error")
                .accessibility_id("trial.editor-error")
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded(Radius::CONTROL)
                .bg(cx.theme().danger.opacity(if dark { 0.14 } else { 0.09 }))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.36))
                .hover(|s| s.bg(cx.theme().danger.opacity(if dark { 0.22 } else { 0.14 })))
                .cursor_pointer()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.show_diagnostics_sheet(window, cx);
                }))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(6.))
                        .rounded_full()
                        .bg(cx.theme().danger),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .caption()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.theme().danger)
                        .child(err),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .caption()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().danger)
                        .child(self.text("定位 ›", "Locate ›")),
                )
                .into_any_element()
        } else if failed_count > 0 {
            let fail_summary = if self.english {
                format!("{failed_count} failed · {status}")
            } else {
                format!("{failed_count} 项失败 · {status}")
            };
            let tip = self
                .text(
                    "点击查看失败原因并一键定位到出错文件",
                    "Click to inspect failed tasks and jump to the file",
                )
                .to_owned();
            div()
                .id("trial-footer-failed-status")
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .rounded(Radius::CONTROL)
                .bg(cx.theme().danger.opacity(if dark { 0.13 } else { 0.08 }))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.34))
                .hover(|s| s.bg(cx.theme().danger.opacity(if dark { 0.20 } else { 0.13 })))
                .cursor_pointer()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.show_diagnostics_sheet(window, cx);
                }))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(6.))
                        .rounded_full()
                        .bg(cx.theme().danger),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .caption()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(cx.theme().danger)
                        .child(fail_summary),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .caption()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().danger)
                        .child(self.text("详情 ›", "Details ›")),
                )
                .into_any_element()
        } else {
            let full_tip = if has_notice {
                if self.english {
                    format!("{} — Click to view full message", self.notice.text(true))
                } else {
                    format!("{} — 点击查看完整状态详情", self.notice.text(false))
                }
            } else {
                status.clone()
            };
            div()
                .id("trial-footer-status-btn")
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(4.))
                .rounded(Radius::CONTROL)
                .when(has_notice, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(status_hover))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_diagnostics_sheet(window, cx);
                        }))
                })
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(full_tip.clone()).build(window, cx)
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .caption()
                        .text_color(cx.theme().muted_foreground)
                        .child(status.clone()),
                )
                .when(has_notice, |el| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(cx.theme().muted_foreground.opacity(0.85))
                            .child(self.text("详情 ›", "Details ›")),
                    )
                })
                .into_any_element()
        };

        div()
            .id("trial-footer")
            .role(Role::Status)
            .accessibility_id("trial.footer")
            .aria_label(status)
            .flex_shrink_0()
            .relative()
            .px(Space::CARD)
            .py(px(10.))
            .bg(Surface::Chrome.background(cx))
            .border_t_1()
            .border_color(cx.theme().status_bar_border)
            .flex()
            .items_center()
            .overflow_hidden()
            .gap(Space::CONTROL)
            .child(
                action("trial-start", Treatment::Primary, cx)
                    .flex_shrink_0()
                    .accessibility_id("trial.start")
                    .accessibility_label(start_label.clone())
                    .when(!running, |button| {
                        button.icon(IconName::Play).label(start_label.clone())
                    })
                    .when(running, |button| {
                        let ring_color = if start_disabled {
                            cx.theme().ring
                        } else {
                            cx.theme().primary_foreground
                        };
                        let label_color = if start_disabled {
                            cx.theme().foreground
                        } else {
                            cx.theme().primary_foreground
                        };
                        button
                            .child(broken_ring(
                                self.run_turns(cx),
                                self.run_breath(cx),
                                ring_color,
                            ))
                            .child(div().text_color(label_color).child(start_label.clone()))
                    })
                    .disabled(start_disabled)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.start(&StartBatch, window, cx)),
                    ),
            )
            .child(
                action("trial-cancel", Treatment::Secondary, cx)
                    .flex_shrink_0()
                    .accessibility_id("trial.cancel")
                    .icon(IconName::Close)
                    .label(self.text("取消", "Cancel"))
                    .disabled(!self.work_in_flight())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel(&CancelWork, window, cx)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .pr(Space::TIGHT)
                    .flex()
                    .items_center()
                    .child(status_region),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(1.))
                    .h(px(18.))
                    .bg(cx.theme().border.opacity(0.65)),
            )
            .child(self.footer_right_controls(window, cx))
            .into_any_element()
    }
    fn note_external_file_drag(
        &mut self,
        event: &gpui_kit::DragMoveEvent<gpui_kit::ExternalPaths>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        gpui_pre_0_3_8_external_drag_mouse_mode(event, window, cx);
        if !self.can_drop_files() {
            return;
        }
        let now = cx.background_executor().now();
        if self.file_drag_seen_at.is_none() {
            self.file_drag_started_at = now;
        }
        self.file_drag_seen_at = Some(now);
        cx.notify();
    }

    fn window_drop_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let now = cx.background_executor().now();
        // GPUI clears `cx.has_active_drag()` immediately on FileDropEvent::Exited or drop,
        // so stationary hovering never flickers out while leaving the window fades smoothly.
        let drag_active =
            self.can_drop_files() && self.file_drag_seen_at.is_some() && cx.has_active_drag();
        if !drag_active && self.file_drag_seen_at.is_some() {
            self.file_drag_seen_at = None;
        }
        let amount = motion::value_asymmetric(
            "workspace-file-drop-overlay",
            drag_active,
            Duration::from_millis(165),
            Duration::from_millis(135),
            window,
            cx,
        );
        if !drag_active && amount <= 0.005 {
            return None;
        }
        let reduce_motion = cx.reduce_motion();
        // Keep animating marching-ants flow while drag is active (unless reduced motion) or fading.
        if (drag_active && !reduce_motion) || (amount > 0.005 && amount < 0.995) {
            window.request_animation_frame();
        }
        let dark = cx.theme().mode.is_dark();
        let primary = cx.theme().primary;
        let elapsed = now
            .saturating_duration_since(self.file_drag_started_at)
            .as_secs_f32();
        let phase_px = if reduce_motion { 0.0 } else { elapsed * 48.0 };
        // Use the exact same smooth GPU antialiased `PathBuilder::stroke` + `arc_to` pipeline as
        // the surrounding marching-ants border (`turns` moving continuously along a 30px circle),
        // keeping the center FolderOpen icon completely crisp with zero integer pixel stepping.
        let orbital_turns = if reduce_motion { 0.0 } else { elapsed * 0.38 };
        let lift_y = if reduce_motion {
            gpui_kit::px(0.)
        } else {
            gpui_kit::px(12. * (1. - amount))
        };
        let veil_bg = if dark {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x10141d)).opacity(0.76 * amount)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0xf2f6fc)).opacity(0.80 * amount)
        };
        let card_bg = Surface::Sheet.background(cx);
        let mode_badge = match self.mode {
            Mode::Media => self.text("影音模式", "Media"),
            Mode::Audio => self.text("音频模式", "Audio"),
            Mode::Image => self.text("图片模式", "Image"),
            Mode::Pdf => self.text("PDF 模式", "PDF"),
        };

        Some(
            div()
                .id("trial-window-drop-overlay")
                .accessibility_id("trial.window-drop-overlay")
                .absolute()
                .inset_0()
                .bg(veil_bg)
                .on_drag_move(cx.listener(Self::note_external_file_drag))
                .on_drop(cx.listener(Self::accept_drop))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let inset = gpui_kit::px(14.);
                            let frame = Rect::new(
                                point(bounds.origin.x + inset, bounds.origin.y + inset),
                                size(
                                    (bounds.size.width - inset * 2.).max(gpui_kit::px(10.)),
                                    (bounds.size.height - inset * 2.).max(gpui_kit::px(10.)),
                                ),
                            );
                            // Soft inner ambient tint along the full-window drop target
                            window.paint_quad(
                                gpui_kit::fill(
                                    frame,
                                    primary.opacity((if dark { 0.09 } else { 0.06 }) * amount),
                                )
                                .corner_radii(gpui_kit::px(14.)),
                            );
                            // Marching-ants animated rounded dashed border around the whole window
                            paint_marching_dashed_rounded_rect(
                                window,
                                frame,
                                DashStroke {
                                    radius: 14.0,
                                    stroke_width: gpui_kit::px(2.4),
                                    dash_len: 12.0,
                                    gap_len: 8.0,
                                    phase_px,
                                    color: primary.opacity(0.92 * amount),
                                },
                            );
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .relative()
                        .top(lift_y)
                        .opacity(amount)
                        .px(px(28.))
                        .py(px(22.))
                        .rounded(Radius::PANEL)
                        .bg(card_bg)
                        .border_1()
                        .border_color(primary.opacity(if dark { 0.55 } else { 0.45 }))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(Space::CONTROL)
                        .child(
                            div()
                                .relative()
                                .size(px(66.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, window, _| {
                                            let center = bounds.center();
                                            let r = px(30.);
                                            let on_ring = |turn: f32| {
                                                let angle = turn * std::f32::consts::TAU;
                                                point(
                                                    center.x + r * angle.cos(),
                                                    center.y + r * angle.sin(),
                                                )
                                            };
                                            let mut path = gpui_kit::PathBuilder::stroke(px(2.1));
                                            for dash in 0..8 {
                                                let from = orbital_turns + dash as f32 / 8.;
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
                                                    primary.opacity(
                                                        (if dark { 0.88 } else { 0.82 }) * amount,
                                                    ),
                                                );
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                                .child(
                                    div()
                                        .size(px(48.))
                                        .rounded_full()
                                        .bg(primary.opacity(if dark { 0.20 } else { 0.12 }))
                                        .border_1()
                                        .border_color(primary.opacity(0.36))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::FolderOpen)
                                                .size(px(24.))
                                                .text_color(if dark {
                                                    cx.theme().sidebar_primary_foreground
                                                } else {
                                                    primary
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .panel_heading()
                                .text_color(cx.theme().foreground)
                                .child(self.text(
                                    "松开即可导入到 FFCraft",
                                    "Drop files anywhere to import",
                                )),
                        )
                        .child(
                            div()
                                .caption()
                                .text_color(cx.theme().muted_foreground)
                                .child(self.text(
                                    "整个窗口均为投放区 · 支持多个媒体文件或整个文件夹",
                                    "Full-window drop zone · Supports multiple files or folders",
                                )),
                        )
                        .child(
                            div()
                                .px(px(10.))
                                .py(px(2.))
                                .rounded_full()
                                .bg(primary.opacity(if dark { 0.18 } else { 0.10 }))
                                .border_1()
                                .border_color(primary.opacity(0.30))
                                .caption()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if dark {
                                    cx.theme().sidebar_primary_foreground
                                } else {
                                    primary
                                })
                                .child(mode_badge),
                        ),
                )
                .into_any_element(),
        )
    }
}
/// Compatibility for pinned GPUI pre 0.3.8, scoped to external path drags on this window.
/// GPUI classifies input modality before translating FileDrop into mouse events,
/// leaving hover-based drop handlers disabled after keyboard input. Replay only
/// the first external move while still in keyboard mode; subsequent moves already
/// use mouse mode.
fn gpui_pre_0_3_8_external_drag_mouse_mode(
    event: &gpui_kit::DragMoveEvent<gpui_kit::ExternalPaths>,
    window: &mut Window,
    cx: &mut App,
) {
    if window.last_input_was_keyboard() {
        window.dispatch_event(gpui_kit::PlatformInput::MouseMove(event.event.clone()), cx);
    }
}

impl Render for TrialWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_preview(window, cx);
        let details = self.details_panel(window, cx);
        let sheet = self.render_sheet(window, cx);
        // `gpui-component`'s `WindowState::prepare()` activates `TextSelectionScopeId::default()`
        // on every Root render when no component-owned modal is open. Keep the topmost surface
        // (sheet / details / workspace) in `default()` and park occluded background surfaces in a
        // non-default scope so drag selection never wipes on repaint or leaks behind modals.
        let workspace_scope = if let Some(sheet) = self.sheet.as_ref() {
            sheet.selection_scope()
        } else if let Some(details) = self.details.as_ref() {
            details.selection_scope
        } else {
            TextSelectionScopeId::default()
        };
        let drop_overlay = self.window_drop_overlay(window, cx);
        let wide_amount = motion::value(
            "workspace-breakpoint",
            f32::from(window.viewport_size().width >= px(1180.)),
            Duration::from_millis(220),
            window,
            cx,
        );
        let wide = wide_amount >= 0.5;
        let layout_opacity = (wide_amount * 2. - 1.).abs();
        let open = motion::value(
            "workflow-open",
            f32::from(!self.workflow_collapsed),
            Duration::from_millis(200),
            window,
            cx,
        );
        let body = self.workspace_body(wide, open, layout_opacity, window, cx);
        let footer = self.workspace_footer(window, cx);
        let workspace = div()
            .id("trial-workspace")
            .key_context("TrialWorkspace")
            .track_focus(&self.focus)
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
            .on_action(cx.listener(Self::import_files))
            .on_drag_move(cx.listener(Self::note_external_file_drag))
            .on_drop(cx.listener(Self::accept_drop))
            .on_action(cx.listener(Self::start))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::focus_param_search))
            .on_action(|_: &NextFocus, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousFocus, window, cx| window.focus_prev(cx))
            .flex()
            .flex_col()
            .size_full()
            .bg(Surface::Canvas.background(cx))
            .text_color(cx.theme().foreground)
            .child(self.header(cx))
            .child(body)
            .child(footer)
            .text_selection_scope(workspace_scope);
        div()
            .relative()
            .size_full()
            .on_drag_move(cx.listener(Self::note_external_file_drag))
            .on_drop(cx.listener(Self::accept_drop))
            .child(workspace)
            .children(details)
            .children(sheet)
            .children(drop_overlay)
    }
}
