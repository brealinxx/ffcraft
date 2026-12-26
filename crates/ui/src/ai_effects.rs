//! Custom GPUI visual effects for FFCraft:
//! 1. **Google-style flowing border** — the composer frame carries a continuous blue / red /
//!    yellow / green spectrum that drifts around the full rounded perimeter (corners included),
//!    with a soft stacked glow that brightens around two travelling highlights.
//! 2. **Masked Gradient Sweep Across Text** — per-glyph UTF-8 `StyledText` spotlight sheen for
//!    agent thinking states, live execution progress, and status transitions.
//! 3. **Dot Noise Wakes, Then Resolves Into the Image** — procedural twinkling dot-matrix field
//!    over processing media thumbnails that organically resolves away as progress approaches 100%.

use gpui_kit::{
    Bounds, HighlightStyle, Hsla, IntoElement, PathBuilder, Pixels, Point, Rgba, Styled,
    StyledText, Window, canvas, fill, linear_color_stop, linear_gradient, point, px, rgb, size,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Range;

type Rect = Bounds<Pixels>;

/// Parameters driving the composer's flowing spectrum border.
#[derive(Clone, Copy)]
pub(crate) struct WavyShimmerStyle {
    /// Continuous clock phase in turns (e.g. elapsed seconds / period).
    pub phase: f32,
    /// Energy level in `0.0..=1.0` (`0.0` calm idle, `0.65` focused, `1.0` actively running).
    pub energy: f32,
    /// Corner radius of the inner composer surface (in logical px).
    pub radius: f32,
    /// Padding around the inner surface reserved for the soft outer glow.
    pub pad: f32,
    /// Current theme polarity.
    pub dark: bool,
    /// Honors system reduce-motion setting.
    pub reduce_motion: bool,
    /// Subtle structural border fallback blended into the inner hairline.
    pub border: Hsla,
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn mix_color(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let ra = a.to_rgb();
    let rb = b.to_rgb();
    Hsla::from(Rgba {
        r: lerp_f32(ra.r, rb.r, t),
        g: lerp_f32(ra.g, rb.g, t),
        b: lerp_f32(ra.b, rb.b, t),
        a: lerp_f32(ra.a, rb.a, t),
    })
}

fn rounded_radius(rect: Rect, radius: f32) -> f32 {
    let w = f32::from(rect.size.width).max(1.0);
    let h = f32::from(rect.size.height).max(1.0);
    radius.clamp(0.0, (w.min(h) * 0.5).max(0.0))
}

fn rounded_perimeter_len(rect: Rect, radius: f32) -> f32 {
    let w = f32::from(rect.size.width).max(1.0);
    let h = f32::from(rect.size.height).max(1.0);
    let r = rounded_radius(rect, radius);
    (2.0 * ((w - 2.0 * r).max(0.0) + (h - 2.0 * r).max(0.0)) + TAU * r).max(1.0)
}

/// Samples a point `(x, y)` and $C^1$-continuous unit outward normal `(nx, ny)` along a rounded
/// rectangle's perimeter for arc-length-normalized coordinate `u ∈ [0, 1)` (clockwise from the
/// start of the top edge).
fn sample_rounded_rect_normal(rect: Rect, radius: f32, u: f32) -> (f32, f32, f32, f32) {
    let x0 = f32::from(rect.origin.x);
    let y0 = f32::from(rect.origin.y);
    let w = f32::from(rect.size.width).max(1.0);
    let h = f32::from(rect.size.height).max(1.0);
    let x1 = x0 + w;
    let y1 = y0 + h;
    let r = rounded_radius(rect, radius);
    let top_len = (w - 2.0 * r).max(0.0);
    let right_len = (h - 2.0 * r).max(0.0);
    let arc_len = FRAC_PI_2 * r;
    let perimeter = rounded_perimeter_len(rect, radius);
    let mut s = u.rem_euclid(1.0) * perimeter;

    if s <= top_len {
        return (x0 + r + s, y0, 0.0, -1.0);
    }
    s -= top_len;
    if s <= arc_len && r > 0.01 {
        let a = -FRAC_PI_2 + (s / arc_len) * FRAC_PI_2;
        let (sa, ca) = a.sin_cos();
        return (x1 - r + r * ca, y0 + r + r * sa, ca, sa);
    }
    s -= arc_len;
    if s <= right_len {
        return (x1, y0 + r + s, 1.0, 0.0);
    }
    s -= right_len;
    if s <= arc_len && r > 0.01 {
        let a = (s / arc_len) * FRAC_PI_2;
        let (sa, ca) = a.sin_cos();
        return (x1 - r + r * ca, y1 - r + r * sa, ca, sa);
    }
    s -= arc_len;
    if s <= top_len {
        return (x1 - r - s, y1, 0.0, 1.0);
    }
    s -= top_len;
    if s <= arc_len && r > 0.01 {
        let a = FRAC_PI_2 + (s / arc_len) * FRAC_PI_2;
        let (sa, ca) = a.sin_cos();
        return (x0 + r + r * ca, y1 - r + r * sa, ca, sa);
    }
    s -= arc_len;
    if s <= right_len {
        return (x0, y1 - r - s, -1.0, 0.0);
    }
    s -= right_len;
    if r > 0.01 {
        let a = PI + (s / arc_len.max(0.001)).clamp(0.0, 1.0) * FRAC_PI_2;
        let (sa, ca) = a.sin_cos();
        (x0 + r + r * ca, y0 + r + r * sa, ca, sa)
    } else {
        (x0, y0, 0.0, -1.0)
    }
}

#[derive(Clone, Copy)]
struct RoundedPerimeter {
    rect: Rect,
    radius: f32,
    outset: f32,
}

impl RoundedPerimeter {
    fn sample(self, u: f32) -> Point<Pixels> {
        let (x, y, nx, ny) = sample_rounded_rect_normal(self.rect, self.radius, u);
        point(px(x + nx * self.outset), px(y + ny * self.outset))
    }

    fn length(self) -> f32 {
        rounded_perimeter_len(self.rect, self.radius) + TAU * self.outset
    }

    /// Strokes the whole closed outline, sampled every ~2.5 px of arc length so the rounded
    /// corners stay perfectly round instead of being chamfered by a coarse polyline.
    fn paint_closed(self, window: &mut Window, stroke_width: f32, color: Hsla) {
        let steps = (self.length() / 2.5).clamp(96.0, 1200.0) as usize;
        let mut path = PathBuilder::stroke(px(stroke_width));
        path.move_to(self.sample(0.0));
        for i in 1..steps {
            path.line_to(self.sample(i as f32 / steps as f32));
        }
        path.close();
        if let Ok(built) = path.build() {
            window.paint_path(built, color);
        }
    }
}

/// Google brand spectrum (blue → red → yellow → green), tuned per theme for legibility.
fn google_spectrum(dark: bool) -> [Hsla; 4] {
    if dark {
        [
            Hsla::from(rgb(0x6ea8ff)),
            Hsla::from(rgb(0xff7266)),
            Hsla::from(rgb(0xffcd4d)),
            Hsla::from(rgb(0x52c981)),
        ]
    } else {
        [
            Hsla::from(rgb(0x4285f4)),
            Hsla::from(rgb(0xea4335)),
            Hsla::from(rgb(0xfbbc04)),
            Hsla::from(rgb(0x34a853)),
        ]
    }
}

/// Smooth cyclic interpolation through the 4-colour spectrum at `t ∈ [0, 1)`.
fn spectrum_at(palette: &[Hsla; 4], t: f32) -> Hsla {
    let x = t.rem_euclid(1.0) * 4.0;
    let i = x.floor() as usize % 4;
    let f = x - x.floor();
    // Smoothstep easing keeps each brand colour readable before it blends into the next.
    let f = f * f * (3.0 - 2.0 * f);
    mix_color(palette[i], palette[(i + 1) % 4], f)
}

/// Two soft highlights travelling around the frame (opposite each other).
fn highlight_at(u: f32, phase: f32) -> f32 {
    let bump = |center: f32| {
        let d = (u - center + 0.5).rem_euclid(1.0) - 0.5;
        (-(d / 0.13).powi(2)).exp()
    };
    bump(phase * 0.5).max(bump(phase * 0.5 + 0.5) * 0.7)
}

/// Strokes one outline ring as short arc-length chunks, each painted with a linear gradient
/// between its end colours — the spectrum flows continuously through straight edges and corners.
#[allow(clippy::too_many_arguments)]
fn paint_spectrum_ring(
    window: &mut Window,
    ring: RoundedPerimeter,
    chunks: usize,
    stroke_width: f32,
    palette: &[Hsla; 4],
    phase: f32,
    alpha_at: impl Fn(f32) -> f32,
) {
    const SUB_STEPS: usize = 10;
    for i in 0..chunks {
        let u0 = i as f32 / chunks as f32;
        let u1 = (i + 1) as f32 / chunks as f32;
        let a0 = alpha_at(u0);
        let a1 = alpha_at(u1);
        if a0 <= 0.004 && a1 <= 0.004 {
            continue;
        }
        let p0 = ring.sample(u0);
        let p1 = ring.sample(u1);
        let mut path = PathBuilder::stroke(px(stroke_width));
        path.move_to(p0);
        for k in 1..=SUB_STEPS {
            path.line_to(ring.sample(u0 + (u1 - u0) * k as f32 / SUB_STEPS as f32));
        }
        let Ok(built) = path.build() else {
            continue;
        };
        let dx = f32::from(p1.x - p0.x);
        let dy = f32::from(p1.y - p0.y);
        // GPUI gradients follow CSS angles: 0° points up, 90° points right.
        let angle = (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0);
        let c0 = spectrum_at(palette, u0 - phase);
        let c1 = spectrum_at(palette, u1 - phase);
        window.paint_path(
            built,
            linear_gradient(
                angle,
                linear_color_stop(c0.opacity(a0), 0.0),
                linear_color_stop(c1.opacity(a1), 1.0),
            ),
        );
    }
}

/// Renders an absolute overlay canvas painting the composer's **flowing Google-spectrum border**:
/// a crisp 1.5 px multicolour rim on the exact rounded outline plus a soft stacked glow outside.
pub(crate) fn wavy_shimmer_border_canvas(style: WavyShimmerStyle) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let inset = style.pad.max(3.0);
            let inner_w = f32::from(bounds.size.width) - inset * 2.0;
            let inner_h = f32::from(bounds.size.height) - inset * 2.0;
            if inner_w <= 8.0 || inner_h <= 8.0 {
                return;
            }
            let rect = Rect::new(
                point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                size(px(inner_w), px(inner_h)),
            );
            let energy = style.energy.clamp(0.0, 1.0);
            let phase = if style.reduce_motion {
                0.08
            } else {
                style.phase
            };
            let palette = google_spectrum(style.dark);
            let perimeter = rounded_perimeter_len(rect, style.radius);
            let chunks = (perimeter / 34.0).clamp(36.0, 84.0) as usize;
            let theme_gain = if style.dark { 1.0 } else { 0.95 };

            // 1. Soft outer glow: stacked strokes fading outward, brighter at the highlights and
            //    with the energy level (idle whisper → focused → running bloom).
            let glow_gain = (0.28 + 0.72 * energy) * theme_gain;
            for &(outset, stroke_w, alpha) in &[
                (1.2_f32, 2.8_f32, 0.30_f32),
                (2.8, 5.2, 0.13),
                (5.0, 8.6, 0.055),
            ] {
                if outset + stroke_w * 0.5 > inset + 1.5 {
                    continue;
                }
                let ring = RoundedPerimeter {
                    rect,
                    radius: style.radius,
                    outset,
                };
                paint_spectrum_ring(window, ring, chunks, stroke_w, &palette, phase, |u| {
                    alpha * glow_gain * (0.28 + 0.72 * highlight_at(u, phase))
                });
            }

            // 2. Structural hairline so the frame keeps its shape even where the spectrum is faint.
            let rim = RoundedPerimeter {
                rect,
                radius: style.radius,
                outset: 0.0,
            };
            rim.paint_closed(window, 1.0, style.border.opacity(0.55));

            // 3. Crisp multicolour rim on the exact outline (corners included).
            let rim_base = (0.62 + 0.38 * energy) * if style.dark { 0.95 } else { 1.0 };
            paint_spectrum_ring(
                window,
                rim,
                chunks,
                1.5 + 0.3 * energy,
                &palette,
                phase,
                |u| rim_base * (0.72 + 0.28 * highlight_at(u, phase)),
            );
        },
    )
    .absolute()
    .inset_0()
}

/// Renders text with a **Masked Gradient Sweep Across Text** — a luminous gradient beam that
/// glides smoothly across each UTF-8 character (Chinese & English) without bitmap blur.
pub(crate) fn masked_sweep_text(
    text: impl Into<String>,
    phase: f32,
    base_color: Hsla,
    accent_color: Hsla,
    dark: bool,
    reduce_motion: bool,
    continuous: bool,
) -> StyledText {
    let text = text.into();
    if text.is_empty() {
        return StyledText::new(text);
    }
    if reduce_motion {
        let len = text.len();
        return StyledText::new(text).with_highlights([(
            0..len,
            HighlightStyle {
                color: Some(base_color),
                ..Default::default()
            },
        )]);
    }

    let char_ranges: Vec<Range<usize>> = text
        .char_indices()
        .map(|(start, ch)| start..start + ch.len_utf8())
        .collect();
    let count = char_ranges.len();
    let denom = (count.saturating_sub(1)).max(1) as f32;

    let cycle = phase.rem_euclid(1.0);
    // In ambient mode, pause gently between sweeps; in active thinking mode, sweep continuously.
    let active_fraction = if continuous { 0.88 } else { 0.62 };
    let sweep_t = (cycle / active_fraction).min(1.0);
    let in_pause = cycle > active_fraction;

    let center = -0.32 + sweep_t * 1.64;
    let sigma = if count <= 10 { 0.24 } else { 0.16 };

    let peak_color = if dark {
        Hsla::from(rgb(0xf8fbff))
    } else {
        Hsla::from(rgb(0x0ea5e9))
    };
    let shoulder_tint = if dark {
        Hsla::from(rgb(0x7dd3fc))
    } else {
        accent_color
    };

    let highlights = char_ranges.into_iter().enumerate().map(|(i, range)| {
        let color = if in_pause {
            base_color
        } else {
            let u = i as f32 / denom;
            let dist = (u - center) / sigma;
            let beam = (-dist * dist).exp();
            let shoulder = (-(dist * 0.52).powi(2)).exp();
            let tinted = mix_color(base_color, shoulder_tint, shoulder * 0.58);
            let peak_weight = beam.powf(1.25) * if dark { 0.96 } else { 0.86 };
            mix_color(tinted, peak_color, peak_weight)
        };
        (
            range,
            HighlightStyle {
                color: Some(color),
                ..Default::default()
            },
        )
    });

    StyledText::new(text).with_highlights(highlights)
}

/// Parameters for the **"Dot noise wakes, then resolves into the image"** thumbnail overlay.
#[derive(Clone, Copy)]
pub(crate) struct DotNoiseStyle {
    /// Processing completion fraction `0.0..=1.0`.
    pub progress: f32,
    /// Elapsed animation time in seconds.
    pub elapsed_secs: f32,
    /// Per-file deterministic seed so each thumbnail gets a unique organic pattern.
    pub seed: u64,
    /// Corner radius matching the thumbnail container.
    pub radius: f32,
    /// Theme polarity & primary accent.
    pub dark: bool,
    pub accent: Hsla,
    pub reduce_motion: bool,
}

fn dot_hash(seed: u64, gx: u32, gy: u32) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((gx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add((gy as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 40) as f32) / ((1u64 << 24) as f32)
}

/// Renders **"Dot noise wakes, then resolves into the image"** on top of an actively processing
/// media thumbnail. Dots wake organically across the frame, shimmer along the active resolution
/// frontier, and dissolve cleanly away as `progress` approaches `1.0`.
pub(crate) fn dot_noise_resolve_overlay(style: DotNoiseStyle) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 8.0 || h <= 8.0 {
                return;
            }
            let resolve = style.progress.clamp(0.0, 1.0);
            let remaining = 1.0 - resolve;
            if remaining <= 0.005 {
                return;
            }

            // Soft frosted veil that clears smoothly as the image resolves into view.
            let veil_color = if style.dark {
                Hsla::from(rgb(0x0d1118)).opacity(0.60 * remaining.powf(1.15))
            } else {
                Hsla::from(rgb(0xf1f5fb)).opacity(0.64 * remaining.powf(1.15))
            };
            window.paint_quad(fill(bounds, veil_color).corner_radii(px(style.radius)));

            // Adaptive dot matrix density based on thumbnail size (compact queue card vs details).
            let spacing = if w >= 120.0 { 10.5_f32 } else { 6.5_f32 };
            let cols = ((w - 8.0) / spacing).floor().clamp(4.0, 22.0) as u32;
            let rows = ((h - 8.0) / spacing).floor().clamp(4.0, 16.0) as u32;
            let cell_w = w / cols as f32;
            let cell_h = h / rows as f32;
            let base_dot = if w >= 120.0 { 2.6_f32 } else { 1.85_f32 };

            let t = if style.reduce_motion {
                0.5
            } else {
                style.elapsed_secs
            };
            let cyan = Hsla::from(rgb(0x38bdf8));
            let sparkle = if style.dark {
                Hsla::from(rgb(0xe0f2fe))
            } else {
                style.accent
            };

            for gy in 0..rows {
                let ny = (gy as f32 + 0.5) / rows as f32;
                for gx in 0..cols {
                    let nx = (gx as f32 + 0.5) / cols as f32;
                    let rnd = dot_hash(style.seed, gx, gy);
                    let rnd2 = dot_hash(style.seed ^ 0xA5A5_5A5A, gx, gy);

                    // Radial + organic jitter threshold: center-outward & stochastic resolution
                    // makes the image visibly coalesce out of waking dot noise.
                    let dx = nx - 0.5;
                    let dy = ny - 0.5;
                    let radial = (dx * dx + dy * dy).sqrt() * 1.15;
                    let threshold = (rnd * 0.68 + radial * 0.32).clamp(0.04, 0.98);

                    // Smooth dissolve as `resolve` sweeps past this dot's threshold.
                    let diff = threshold - resolve;
                    if diff < -0.14 {
                        continue;
                    }
                    let visibility = ((diff + 0.14) / 0.24).clamp(0.0, 1.0);
                    let visibility = visibility * visibility * (3.0 - 2.0 * visibility);

                    // Waking pulse: dots breathe asynchronously, flaring along the active frontier.
                    let wake = if style.reduce_motion {
                        0.72
                    } else {
                        let wave = (t * (2.6 + rnd2 * 2.8) + rnd * TAU).sin();
                        0.46 + 0.54 * (0.5 + 0.5 * wave)
                    };
                    let frontier = (1.0 - (diff.abs() / 0.16).min(1.0)).powf(1.6);

                    let dot_alpha =
                        (visibility * (0.34 + 0.56 * wake) + frontier * 0.42).clamp(0.0, 0.96);
                    if dot_alpha <= 0.03 {
                        continue;
                    }

                    let dot_size = base_dot * (0.72 + 0.42 * wake + 0.35 * frontier);
                    let cx_pos = f32::from(bounds.origin.x) + (gx as f32 + 0.5) * cell_w;
                    let cy_pos = f32::from(bounds.origin.y) + (gy as f32 + 0.5) * cell_h;
                    let dot_rect = Rect::new(
                        point(px(cx_pos - dot_size * 0.5), px(cy_pos - dot_size * 0.5)),
                        size(px(dot_size), px(dot_size)),
                    );

                    let base_tint = mix_color(style.accent, cyan, rnd2 * 0.65);
                    let color = mix_color(base_tint, sparkle, frontier * 0.78).opacity(dot_alpha);
                    window.paint_quad(fill(dot_rect, color).corner_radii(px(dot_size * 0.5)));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
