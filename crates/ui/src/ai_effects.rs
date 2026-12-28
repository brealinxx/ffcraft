//! Custom GPUI visual effects for FFCraft:
//! 1. **Google-style flowing border** — the composer frame carries a continuous blue / red /
//!    yellow / green spectrum that drifts around the full rounded perimeter (corners included),
//!    with a soft stacked glow that brightens around two travelling highlights.
//! 2. **Masked Gradient Sweep Across Text** — per-glyph UTF-8 `StyledText` spotlight sheen for
//!    agent thinking states, live execution progress, and status transitions.
//! 3. **Dot Noise Wakes, Then Resolves Into the Image** — procedural twinkling dot-matrix field
//!    over processing media thumbnails that organically resolves away as progress approaches 100%.

use gpui_kit::{
    Bounds, HighlightStyle, Hsla, IntoElement, Pixels, Rgba, Styled, StyledText, Window, canvas,
    fill, linear_color_stop, linear_gradient, point, px, quad, rgb, size, transparent_black,
};
use std::f32::consts::TAU;
use std::ops::Range;

type Rect = Bounds<Pixels>;

/// Parameters driving the composer's flowing spectrum border.
#[derive(Clone, Copy)]
pub(crate) struct WavyShimmerStyle {
    /// Continuous clock phase in turns `[0.0, 1.0)` integrated incrementally per frame.
    pub phase: f32,
    /// Energy level in `0.0..=1.0` (`0.0` calm idle, `0.68` focused, `1.0` actively running).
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

/// Paints a concentric rounded GPU quad carrying a rotating 4-colour spectrum with zero CPU path
/// tessellation. Three orthogonal rotating linear gradients keep all four brand colours vivid on
/// opposite sides without muddying the center. The opaque composer surface painted on top masks the
/// interior cleanly into a crisp rounded border + soft stacked glow.
fn paint_spectrum_quad_layer(
    window: &mut Window,
    rect: Rect,
    radius: f32,
    outset: f32,
    palette: &[Hsla; 4],
    phase: f32,
    alpha: f32,
) {
    if alpha <= 0.003 {
        return;
    }
    let layer_rect = Rect::new(
        point(rect.origin.x - px(outset), rect.origin.y - px(outset)),
        size(
            rect.size.width + px(outset * 2.0),
            rect.size.height + px(outset * 2.0),
        ),
    );
    let corner = px((radius + outset).max(0.0));
    let angle = (phase * 360.0).rem_euclid(360.0);
    let c0 = spectrum_at(palette, -phase);
    let c1 = spectrum_at(palette, 0.25 - phase);
    let c2 = spectrum_at(palette, 0.50 - phase);
    let c3 = spectrum_at(palette, 0.75 - phase);

    // Base axis: opposite colours (c0 ↔ c2)
    window.paint_quad(
        fill(
            layer_rect,
            linear_gradient(
                angle,
                linear_color_stop(c0.opacity(alpha), 0.0),
                linear_color_stop(c2.opacity(alpha), 1.0),
            ),
        )
        .corner_radii(corner),
    );
    // Orthogonal side lobe +90° (c1 fades to transparent by mid-axis so it never dulls c3)
    window.paint_quad(
        fill(
            layer_rect,
            linear_gradient(
                (angle + 90.0).rem_euclid(360.0),
                linear_color_stop(c1.opacity(alpha * 0.90), 0.0),
                linear_color_stop(c1.opacity(0.0), 0.54),
            ),
        )
        .corner_radii(corner),
    );
    // Orthogonal side lobe +270° (c3 fades to transparent by mid-axis)
    window.paint_quad(
        fill(
            layer_rect,
            linear_gradient(
                (angle + 270.0).rem_euclid(360.0),
                linear_color_stop(c3.opacity(alpha * 0.90), 0.0),
                linear_color_stop(c3.opacity(0.0), 0.54),
            ),
        )
        .corner_radii(corner),
    );
}

/// Renders an absolute overlay canvas painting the composer's **flowing Google-spectrum border**
/// purely via GPU `paint_quad` layers (zero Lyon CPU path tessellation, <0.1 ms/frame):
/// concentric soft outer glow quads + a crisp multicolour rim masked by the opaque inner surface.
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
            let theme_gain = if style.dark { 1.0 } else { 0.88 };

            // 1. Soft stacked outer glow quads (outmost → innermost), scaling smoothly with energy.
            let glow_gain = (0.24 + 0.76 * energy) * theme_gain;
            for &(outset, alpha) in &[(7.0_f32, 0.085_f32), (4.2, 0.16), (2.2, 0.28)] {
                if outset > inset + 0.5 {
                    continue;
                }
                paint_spectrum_quad_layer(
                    window,
                    rect,
                    style.radius,
                    outset,
                    &palette,
                    phase,
                    alpha * glow_gain,
                );
            }

            // 2. Crisp multicolour rim just outside the opaque composer card.
            let rim_outset = 1.45 + 0.35 * energy;
            let rim_alpha = (0.64 + 0.36 * energy) * if style.dark { 0.96 } else { 1.0 };
            paint_spectrum_quad_layer(
                window,
                rect,
                style.radius,
                rim_outset,
                &palette,
                phase,
                rim_alpha,
            );

            // 3. Subtle structural hairline so the outline keeps definition at low energy.
            window.paint_quad(quad(
                Rect::new(
                    point(rect.origin.x - px(0.5), rect.origin.y - px(0.5)),
                    size(rect.size.width + px(1.0), rect.size.height + px(1.0)),
                ),
                px(style.radius + 0.5),
                transparent_black(),
                px(1.0),
                style.border.opacity(0.45),
                Default::default(),
            ));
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
