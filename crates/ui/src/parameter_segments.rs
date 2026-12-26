//! Tactile spring-gliding single-row segmented selector and frameless vertical navigation list.
//!
//! Layering invariant (fixes drag-occlusion bugs):
//!   Layer 0: Recessed track surface (`tab_bar_segmented`)
//!   Layer 1: Physics-driven sliding primary thumb (`theme.primary`) with drag pressure feedback
//!   Layer 2: Strictly transparent text/icon cells (NEVER opaque fills that cover the thumb!)
use super::*;
use gpui_kit::{ClickEvent, Point};

const ROW: f32 = 30.;
const INSET: f32 = 2.;

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    count: usize,
}

impl Grid {
    fn rows(self) -> usize {
        self.count.div_ceil(self.columns)
    }

    fn pitch(self) -> f32 {
        ROW
    }
}

// Horizontal coordinates are fractions of the usable track width. The vertical
// coordinate counts row pitches, so resizing the inspector preserves the target.
#[derive(Clone, Copy)]
struct Slot {
    x: f32,
    row: f32,
    width: f32,
}

#[derive(Clone, Copy)]
struct Press {
    index: usize,
    start: Point<Pixels>,
    dragged: bool,
}

impl Grid {
    fn row_len(self, row: usize) -> usize {
        self.columns.min(self.count - row * self.columns)
    }

    fn slot(self, index: usize) -> Slot {
        let row = index / self.columns;
        let width = 1. / self.row_len(row) as f32;
        Slot {
            x: (index % self.columns) as f32 * width + width / 2.,
            row: row as f32,
            width,
        }
    }

    fn index(self, x: f32, row: f32) -> usize {
        let row = (row.round() as usize).min((self.count - 1) / self.columns);
        let n = self.row_len(row);
        row * self.columns + ((x * n as f32) as usize).min(n - 1)
    }

    fn hit(self, bounds: Rect, position: Point<Pixels>) -> usize {
        self.index(
            (position.x - bounds.left()) / bounds.size.width.max(px(1.)),
            (position.y - bounds.top() - px(ROW / 2.)) / px(self.pitch()),
        )
    }

    fn preview(self, press: Press, position: Point<Pixels>, bounds: Rect) -> Slot {
        let origin = self.slot(press.index);
        let delta = position - press.start;
        if !press.dragged && delta.x.abs().max(delta.y.abs()) < px(6.) {
            return origin;
        }
        let row = (origin.row + delta.y / px(self.pitch()))
            .clamp(0., ((self.count - 1) / self.columns) as f32);
        let x = origin.x + delta.x / bounds.size.width.max(px(1.));
        let width = 1. / self.row_len(row.round() as usize) as f32;
        Slot {
            x: x.clamp(width / 2., 1. - width / 2.),
            row,
            width,
        }
    }
}

impl DraggableSegments for TrialWorkspace {
    fn segments_disabled(&self) -> bool {
        self.busy()
    }
}

impl DraggableSegments for SettingsPanel {}

pub(super) trait DraggableSegments: Sized + 'static {
    fn segments_disabled(&self) -> bool {
        false
    }

    fn draggable_segments<T: Copy + PartialEq + 'static>(
        &self,
        (id, columns): (&'static str, usize),
        items: Vec<(T, Button)>,
        selected: T,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let grid = Grid {
            columns: columns.max(1),
            count: items.len().max(1),
        };
        let rows = grid.rows();
        let pitch = grid.pitch();
        let state = window.use_keyed_state(id, cx, |_, _| {
            (Measured::default(), Rc::new(Cell::new(None::<Press>)))
        });
        let (bounds, pressed) = state.read(cx).clone();
        let busy = self.segments_disabled();
        if busy {
            pressed.set(None);
        }
        let active = items.iter().position(|(value, _)| *value == selected);
        let gesture = pressed.get();
        let active_gesture = gesture.filter(|press| press.dragged || active == Some(press.index));
        let target = active_gesture
            .map(|press| grid.preview(press, window.mouse_position(), bounds.get()))
            .or_else(|| active.map(|index| grid.slot(index)));
        let slide = if active_gesture.is_some() {
            motion::drag_spatial_spring()
        } else {
            motion::fast_spatial_spring()
        };
        let press_lift = motion::spring_value(
            (id, "press-lift"),
            f32::from(active_gesture.is_some()),
            motion::fast_spatial_spring(),
            window,
            cx,
        )
        .clamp(0., 1.);
        let dark = cx.theme().mode.is_dark();
        let track_radius = Radius::TRACK;
        let cell_radius = px(6.);
        let track_border = cx.theme().border.opacity(if dark { 0.85 } else { 0.72 });
        let mut group = div()
            .min_w_0()
            .max_w_full()
            .relative()
            .w_full()
            .flex_none()
            .h(px(rows as f32 * pitch));
        let unified_track = div()
            .absolute()
            .inset_0()
            .rounded(track_radius)
            .bg(cx.theme().tab_bar_segmented)
            .border_1()
            .border_color(track_border);
        group = group.child(unified_track);
        let mut interior = div()
            .absolute()
            .left(px(INSET))
            .right(px(INSET))
            .top_0()
            .bottom_0()
            .child(measure(&bounds));
        let thumb_geometry = target.map(|slot| {
            let x = motion::spring_value((id, "center"), slot.x, slide, window, cx);
            let y = motion::spring_value((id, "row"), slot.row, slide, window, cx);
            let w = motion::spring_value((id, "width"), slot.width, slide, window, cx);
            let speed_stretch = if cx.reduce_motion() {
                0.
            } else {
                ((x - slot.x).abs() * 3.5).clamp(0., 1.2)
            };
            (x, y, w, speed_stretch)
        });
        if let Some((x, y, w, speed_stretch)) = thumb_geometry {
            // Subtle tactile press/drag expansion clamped strictly inside `INSET` (2px)
            // so the thumb never crosses the 1px outer track border.
            // Neutral elevated thumb (distinct from Primary Solid action buttons so users
            // immediately distinguish single-select choices from immediate execution actions).
            let expand_x = px(-speed_stretch - 0.5 * press_lift);
            let inset_y = px(0.6 * press_lift);
            let thumb_bg = if dark {
                gpui_kit::Hsla::from(gpui_kit::rgb(0x323948))
                    .blend(gpui_kit::white().opacity(0.05 * press_lift))
            } else {
                gpui_kit::Hsla::from(gpui_kit::rgb(0xffffff))
            };
            let thumb_border = if dark {
                gpui_kit::white().opacity(0.11 + 0.08 * press_lift)
            } else {
                gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.13 + 0.06 * press_lift)
            };
            let thumb = div()
                .absolute()
                .left(expand_x)
                .right(expand_x)
                .top(inset_y)
                .bottom(inset_y)
                .rounded(cell_radius)
                .bg(thumb_bg)
                .border_1()
                .border_color(thumb_border)
                .shadow_xs();
            interior = interior.child(
                div()
                    .absolute()
                    .left(relative((x - w / 2.).clamp(0., 1. - w.clamp(0., 1.))))
                    .top(px(y * pitch + INSET))
                    .w(relative(w))
                    .h(px(ROW - INSET * 2.))
                    .child(thumb),
            );
        }
        let highlighted = target.map(|slot| grid.index(slot.x, slot.row));
        let values: Vec<_> = items.iter().map(|(value, _)| *value).collect();
        let mut buttons = items.into_iter().enumerate();
        let subtle_hover = if dark {
            gpui_kit::white().opacity(0.06)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.06)
        };
        for row in 0..rows {
            let mut line = div()
                .absolute()
                .top(px(row as f32 * pitch + INSET))
                .w_full()
                .h(px(ROW - 2. * INSET))
                .flex();
            for (index, (value, button)) in buttons.by_ref().take(columns) {
                let choose = choose.clone();
                let is_highlighted = highlighted == Some(index);
                let hover_bg = if is_highlighted || gesture.is_some() {
                    cx.theme().transparent
                } else {
                    subtle_hover
                };
                // Strictly transparent resting background so the sliding thumb beneath is
                // NEVER obscured while dragging or gliding across cells.
                line = line.child(
                    button
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(cx.theme().transparent)
                                .foreground(if is_highlighted {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .hover(hover_bg)
                                .active(cx.theme().transparent)
                                .shadow(false),
                        )
                        .toggled(value == selected)
                        .rounded(cell_radius)
                        .min_w_0()
                        .overflow_hidden()
                        .flex_1()
                        .h_full()
                        .px(px(2.))
                        .when(!busy && !is_highlighted, |el| el.cursor_pointer())
                        .when(value == selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, event, window, cx| {
                            if !matches!(event, ClickEvent::Mouse(_))
                                && !this.segments_disabled()
                                && value != selected
                            {
                                choose(this, value, window, cx);
                            }
                        })),
                );
            }
            interior = interior.child(line);
        }
        let down = pressed.clone();
        let moving = pressed.clone();
        let released = pressed.clone();
        let start_bounds = bounds.clone();
        group = group.child(interior);
        group
            .capture_any_mouse_down(cx.listener(
                move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    if event.button == MouseButton::Left && !this.segments_disabled() {
                        down.set(Some(Press {
                            index: grid.hit(start_bounds.get(), event.position),
                            start: event.position,
                            dragged: false,
                        }));
                        cx.notify();
                    }
                },
            ))
            .on_mouse_move(
                cx.listener(move |_, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    if let Some(mut press) = moving.get() {
                        let delta = event.position - press.start;
                        press.dragged |= delta.x.abs().max(delta.y.abs()) >= px(6.);
                        moving.set(
                            (event.pressed_button == Some(MouseButton::Left)).then_some(press),
                        );
                        cx.notify();
                    }
                }),
            )
            .capture_any_mouse_up(cx.listener(
                move |this, event: &gpui_kit::MouseUpEvent, window, cx| {
                    if event.button == MouseButton::Left
                        && let Some(press) = released.take()
                    {
                        let slot = grid.preview(press, event.position, bounds.get());
                        let value = values[grid.index(slot.x, slot.row)];
                        if !this.segments_disabled() && value != selected {
                            choose(this, value, window, cx);
                        }
                        cx.notify();
                    }
                },
            ))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    if pressed.take().is_some() {
                        cx.notify();
                    }
                }),
            )
    }

    /// Frameless vertical navigation list with a physics-gliding tonal pill and left 3px
    /// primary accent bar (inspired by Chrome Settings & Linear navigation).
    fn vertical_nav_list<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        items: Vec<(T, &'static str, IconName, &'static str)>,
        selected: T,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        const ITEM_H: f32 = 34.;
        const ITEM_GAP: f32 = 2.;
        let pitch = ITEM_H + ITEM_GAP;
        let dark = cx.theme().mode.is_dark();
        let active_idx = items.iter().position(|(v, ..)| *v == selected).unwrap_or(0);
        let y_index = motion::spring_value(
            (id, "nav-y"),
            active_idx as f32,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        let indicator_top = px(y_index * pitch);
        let active_fill = cx.theme().primary.opacity(if dark { 0.14 } else { 0.10 });
        let hover_fill = if dark {
            gpui_kit::white().opacity(0.05)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.05)
        };
        let active_text = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let total_h = if items.is_empty() {
            0.
        } else {
            items.len() as f32 * pitch - ITEM_GAP
        };
        // Place both the gliding indicator and every row at the exact same `px(idx * pitch)`
        // coordinate so fractional DPI / UI-scale rounding never accumulates vertical drift
        // between the lower items and the selection highlight pill.
        let mut list = div().relative().w_full().h(px(total_h)).flex_none().child(
            // Gliding tonal highlight pill + crisp 3px left primary accent bar
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(indicator_top)
                .h(px(ITEM_H))
                .rounded(Radius::CONTROL)
                .bg(active_fill)
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(7.))
                        .bottom(px(7.))
                        .w(px(3.))
                        .rounded_full()
                        .bg(cx.theme().primary),
                ),
        );
        for (idx, (value, btn_id, icon, label)) in items.into_iter().enumerate() {
            let is_active = value == selected;
            let choose = choose.clone();
            list = list.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(idx as f32 * pitch))
                    .h(px(ITEM_H))
                    .child(
                        ui_button::button(btn_id)
                            .accessibility_label(label)
                            .tooltip(label)
                            .h_full()
                            .w_full()
                            .px(px(10.))
                            .rounded(Radius::CONTROL)
                            .justify_start()
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(cx.theme().transparent)
                                    .foreground(if is_active {
                                        active_text
                                    } else {
                                        cx.theme().foreground.opacity(0.84)
                                    })
                                    .hover(if is_active {
                                        cx.theme().transparent
                                    } else {
                                        hover_fill
                                    })
                                    .active(cx.theme().transparent)
                                    .shadow(false),
                            )
                            .toggled(is_active)
                            .when(!is_active, |b| b.cursor_pointer())
                            .when(is_active, |b| b.font_weight(FontWeight::SEMIBOLD))
                            .child(
                                div()
                                    .flex()
                                    .w_full()
                                    .items_center()
                                    .gap(Space::CONTROL)
                                    .child(
                                        div()
                                            .w(px(18.))
                                            .flex_none()
                                            .flex()
                                            .justify_center()
                                            .child(Icon::new(icon).size(px(15.))),
                                    )
                                    .child(div().flex_1().min_w_0().text_ellipsis().child(label)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if value != selected {
                                    choose(this, value, window, cx);
                                }
                            })),
                    ),
            );
        }
        list
    }

    /// Clean underline tab bar (transparent resting background, 1px hairline baseline,
    /// physics-gliding 2px primary active indicator) so navigation tabs look unmistakably
    /// distinct from form selectors and dropdown values below.
    fn underline_tabs<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        items: Vec<(T, &'static str, &'static str, bool, Option<String>)>,
        selected: T,
        window: &mut Window,
        cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, T, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        let count = items.len().max(1);
        let active_idx = items.iter().position(|(v, ..)| *v == selected).unwrap_or(0);
        let busy = self.segments_disabled();
        let dark = cx.theme().mode.is_dark();
        let primary_fg = if dark {
            cx.theme().sidebar_primary_foreground
        } else {
            cx.theme().primary
        };
        let hover_bg = if dark {
            gpui_kit::white().opacity(0.045)
        } else {
            gpui_kit::Hsla::from(gpui_kit::rgb(0x1f2d47)).opacity(0.045)
        };
        let slot_w = 1. / count as f32;
        let target_x = active_idx as f32 * slot_w;
        let x = motion::spring_value(
            (id, "underline-x"),
            target_x,
            motion::fast_spatial_spring(),
            window,
            cx,
        );
        let bar_w = slot_w * 0.62;
        let bar_left = (x + (slot_w - bar_w) * 0.5).clamp(0., 1. - bar_w);

        let mut row = div().flex().w_full().h(px(32.)).items_stretch();
        for (value, btn_id, label, has_dot, badge) in items {
            let is_active = value == selected;
            let choose = choose.clone();
            let btn = ui_button::button(btn_id)
                .h_full()
                .flex_1()
                .min_w_0()
                .px(px(4.))
                .rounded(px(5.))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(cx.theme().transparent)
                        .foreground(if is_active {
                            primary_fg
                        } else {
                            cx.theme().muted_foreground
                        })
                        .hover(if is_active || busy {
                            cx.theme().transparent
                        } else {
                            hover_bg
                        })
                        .active(cx.theme().transparent)
                        .shadow(false),
                )
                .toggled(is_active)
                .disabled(busy)
                .when(!busy && !is_active, |b| b.cursor_pointer())
                .when(is_active, |b| b.font_weight(FontWeight::SEMIBOLD))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .min_w_0()
                        .text_size(crate::design_tokens::scaled_px(12.5))
                        .child(div().truncate().child(label))
                        .when(has_dot, |el| {
                            el.child(
                                div()
                                    .size(px(5.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(primary_fg.opacity(0.90)),
                            )
                        })
                        .when_some(badge, |el, count_text| {
                            el.child(
                                div()
                                    .px(px(4.))
                                    .rounded_full()
                                    .bg(cx.theme().primary.opacity(if dark { 0.22 } else { 0.14 }))
                                    .text_color(primary_fg)
                                    .text_size(px(10.))
                                    .child(count_text),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !this.segments_disabled() && value != selected {
                        choose(this, value, window, cx);
                    }
                }));
            row = row.child(btn);
        }

        div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border.opacity(if dark { 0.85 } else { 0.78 }))
            .child(row)
            .child(
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .left(relative(bar_left))
                    .w(relative(bar_w))
                    .h(px(2.))
                    .rounded_full()
                    .bg(cx.theme().primary),
            )
    }
}
