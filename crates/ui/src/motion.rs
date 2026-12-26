//! Unified dual-track Motion engine inspired by Google Material 3 Expressive &
//! `modern-web-guidance-src`:
//! - **Spatial Springs** (`fast_spatial_spring`, `drag_spatial_spring`, `default_spatial_spring`):
//!   physics-driven motion for positions, sliders, indicators, and modal entrances.
//! - **Effects Curves** (`value_curved`, `value_enter`, `value_asymmetric`):
//!   strictly zero-overshoot deceleration curves for opacity, color, and collapse height.
//! - Always respects `cx.reduce_motion()`.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Interpolate, Spring, Transition, TransitionId, spring, transition};
use gpui_kit::{
    App, Div, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, canvas, div, px,
};

pub const ROW: Duration = Duration::from_millis(160);
pub const PANEL: Duration = Duration::from_millis(185);
/// Desktop expand/collapse duration (~2/3 of M3E mobile 350ms, asymmetric enter/exit).
pub const EXPAND: Duration = Duration::from_millis(240);
pub const COLLAPSE: Duration = Duration::from_millis(190);

/// Fast spatial spring for compact interactive controls (sliders, active indicators, pills).
pub fn fast_spatial_spring() -> Spring {
    Spring::new(Duration::from_millis(185)).with_damping(0.84)
}

/// Tight 1:1 follow spring while actively dragging a control thumb.
pub fn drag_spatial_spring() -> Spring {
    Spring::new(Duration::from_millis(105)).with_damping(0.93)
}

pub fn ease_out_quad(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - progress) * (1.0 - progress)
}

/// Fast-start, slow-settle continuity curve (`cubic-bezier(0.32, 0.72, 0, 1)`).
pub fn ease_decelerate(progress: f32) -> f32 {
    gpui_kit::base::animation::cubic_bezier(0.32, 0.72, 0.0, 1.0)(progress.clamp(0.0, 1.0))
}

/// Google M3 Emphasized Decelerate (`cubic-bezier(0.16, 1.0, 0.3, 1.0)`) for crisp entrances.
pub fn ease_enter(progress: f32) -> f32 {
    gpui_kit::base::animation::cubic_bezier(0.16, 1.0, 0.3, 1.0)(progress.clamp(0.0, 1.0))
}

/// Google M3 Emphasized Accelerate (`cubic-bezier(0.3, 0.0, 0.8, 0.15)`) for crisp exits.
pub fn ease_exit(progress: f32) -> f32 {
    gpui_kit::base::animation::cubic_bezier(0.3, 0.0, 0.8, 0.15)(progress.clamp(0.0, 1.0))
}

/// Symmetric standard easing (`cubic-bezier(0.4, 0.0, 0.2, 1.0)`) for in-place collapses: no
/// lingering start and no snap at the end, so shrinking sections glide shut.
pub fn ease_standard(progress: f32) -> f32 {
    gpui_kit::base::animation::cubic_bezier(0.4, 0.0, 0.2, 1.0)(progress.clamp(0.0, 1.0))
}

fn policy(duration: Duration) -> Transition {
    Transition::new(duration).ease(ease_out_quad)
}

fn curved_policy(duration: Duration) -> Transition {
    Transition::new(duration).ease(ease_decelerate)
}

pub fn value<T>(
    id: impl Into<TransitionId>,
    target: T,
    duration: Duration,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: Interpolate + PartialEq + 'static,
{
    transition(id, target, policy(duration), window, cx)
}

pub fn value_curved<T>(
    id: impl Into<TransitionId>,
    target: T,
    duration: Duration,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: Interpolate + PartialEq + 'static,
{
    transition(id, target, curved_policy(duration), window, cx)
}

/// Asymmetric enter/exit progress (`0.0` closed -> `1.0` open) using M3E entrance and exit curves.
pub fn value_asymmetric(
    id: impl Into<TransitionId>,
    open: bool,
    expand_dur: Duration,
    collapse_dur: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let policy = if open {
        Transition::new(expand_dur).ease(ease_enter)
    } else {
        Transition::new(collapse_dur).ease(ease_exit)
    };
    transition(id, f32::from(open), policy, window, cx).clamp(0.0, 1.0)
}

/// Physics spring helper that collapses smoothly to the target when `reduce_motion` is active.
pub fn spring_value<T>(
    id: impl Into<TransitionId>,
    target: T,
    policy: Spring,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: gpui_kit::SpringTarget<Output = T>,
{
    if cx.reduce_motion() {
        return target;
    }
    spring(id, target, policy, window, cx)
}

/// Live-measured natural height of a collapsible section's content (updated every prepaint).
pub type CollapseMeasure = Rc<Cell<Option<Pixels>>>;

/// Evaluates enter/exit progress for a collapsible UI section.
/// Returns `None` when completely collapsed so callers can skip building hidden subtrees
/// (and skip running child springs) while closed. The returned [`CollapseMeasure`] must be
/// handed to [`wrap_collapse`], which animates towards the content's *measured* height.
pub fn collapse_progress(
    id: impl Into<TransitionId>,
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<(f32, f32, CollapseMeasure)> {
    collapse_progress_with_hint(id, open, None, window, cx)
}

/// Same as [`collapse_progress`], but seeds the initial [`CollapseMeasure`] with `initial_height_hint`
/// before the first prepaint completes so tall collapsible cards never snap from `0px` to mid-flight
/// on their very first expansion.
pub fn collapse_progress_with_hint(
    id: impl Into<TransitionId>,
    open: bool,
    initial_height_hint: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(f32, f32, CollapseMeasure)> {
    let id: TransitionId = id.into();
    let measure_key: ElementId =
        TransitionId::from((ElementId::from(id.clone()), "collapse-measure")).into();
    let measure = window
        .use_keyed_state(measure_key, cx, |_, _| CollapseMeasure::default())
        .read(cx)
        .clone();
    if open
        && measure.get().is_none()
        && let Some(hint) = initial_height_hint
    {
        measure.set(Some(hint));
    }
    let policy = if open {
        Transition::new(EXPAND).ease(ease_decelerate)
    } else {
        Transition::new(COLLAPSE).ease(ease_standard)
    };
    let progress = transition(id, f32::from(open), policy, window, cx).clamp(0.0, 1.0);
    if !open && progress <= 0.002 {
        return None;
    }
    let content_alpha = if cx.reduce_motion() {
        progress
    } else if open {
        // Content fades in once the section has opened up ~15%.
        ((progress - 0.15) / 0.85).clamp(0.0, 1.0)
    } else {
        // Content fades out during the first ~40% of the collapse, before the edge reaches it.
        ((progress - 0.4) / 0.6).clamp(0.0, 1.0)
    };
    Some((progress, content_alpha, measure))
}

/// Wraps a visible collapsible section with smooth height interpolation towards the content's
/// live-measured height and a delayed fade (equivalent to CSS `interpolate-size: allow-keywords`).
///
/// `lead_gap` is the parent's flex `gap` before this child; it is folded away while collapsed so
/// the section neither pops in nor leaves a jump when it is added or removed.
pub fn wrap_collapse(
    open: bool,
    progress: f32,
    content_alpha: f32,
    measure: &CollapseMeasure,
    lead_gap: Pixels,
    content: impl IntoElement,
) -> Div {
    let probe = {
        let measure = measure.clone();
        canvas(
            move |bounds, window, _| {
                if bounds.size.height > px(1.) {
                    let prev = measure.replace(Some(bounds.size.height));
                    let changed = prev.is_none_or(|old| {
                        (f32::from(old) - f32::from(bounds.size.height)).abs() > 0.5
                    });
                    if changed && progress < 0.999 {
                        window.request_animation_frame();
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    };
    let inner = div()
        .relative()
        .w_full()
        .min_w_0()
        .flex_none()
        .child(content)
        .child(probe);
    if open && progress >= 0.999 {
        return div().w_full().min_w_0().child(inner);
    }
    let height = measure.get().unwrap_or(px(0.));
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .h(height * progress)
        .mt(-lead_gap * (1.0 - progress))
        .overflow_hidden()
        .opacity(content_alpha)
        // Content rides down slightly with the opening edge instead of being uncovered in place.
        .child(inner.top(px(-6.0 * (1.0 - progress))))
}

pub fn px_lerp(from: Pixels, to: Pixels, progress: f32) -> Pixels {
    from.interpolate(&to, progress.clamp(0.0, 1.0))
}
