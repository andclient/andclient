//! Custom DockArea & TabGroup renderer: uniform crisp rounded outer panel frames wrapping
//! tab header strip AND body as one unit, flush full-height curved active tabs with zero
//! top gap and open-bottom contour flowing into one continuous baseline, subtle centered
//! inactive separators, hover-only close buttons, invisible wide resize handles, and zoom toggle.

use crate::state::WorkbenchStore;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{
    DockAreaRenderer, DockContext, DockPlacement, DragPanel, NodeId, PanelId, PanelState,
    PanelView as BasePanelView, TabGroupContext, TabGroupRenderer,
};
use gpui_kit::base::{ResizeHandleContext, ResizeHandleState};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{DockSkin, PanelHandle, ToggleZoom};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct WorkbenchDockSkin {
    inner: Rc<DockSkin>,
    store: Entity<WorkbenchStore>,
}

impl WorkbenchDockSkin {
    pub fn new(inner: Rc<DockSkin>, store: Entity<WorkbenchStore>) -> Rc<Self> {
        Rc::new(Self { inner, store })
    }
}

impl DockAreaRenderer for WorkbenchDockSkin {
    fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
        self.inner.closed_dock_extent(placement)
    }

    fn frame(&self, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        div().id("dock-area").bg(cx.theme().background)
    }

    fn center_frame(&self, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        div().id("dock-area-center").bg(cx.theme().background)
    }

    fn split_frame(&self, node: NodeId, _: Axis, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        div()
            .id(("dock-split-frame", node.as_u64()))
            .bg(cx.theme().background)
    }

    /// Completely invisible at rest; reveals a crisp glowing accent bar across a zero-footprint 10px hit zone on hover/drag.
    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let state = handle.state();
        let active = !matches!(state, ResizeHandleState::Idle);
        let color = if active {
            cx.theme().ring
        } else {
            Hsla::from(rgba(0x00000000))
        };
        let thickness = match state {
            ResizeHandleState::Dragging | ResizeHandleState::Pressed => 3.0,
            ResizeHandleState::Hovered => 2.0,
            ResizeHandleState::Idle => 0.0,
        };
        let is_horiz = handle.axis() == Axis::Horizontal;
        let hit = if is_horiz {
            div()
                .flex_none()
                .w(px(10.))
                .h_full()
                .ml(px(-5.))
                .mr(px(-5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_col_resize()
                .child(div().w(px(thickness)).h_full().bg(color).rounded_full())
        } else {
            div()
                .flex_none()
                .h(px(10.))
                .w_full()
                .mt(px(-5.))
                .mb(px(-5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_row_resize()
                .child(div().h(px(thickness)).w_full().bg(color).rounded_full())
        };
        Some(hit.into_any_element())
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn BasePanelView>> {
        self.inner.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(WorkbenchTabGroupSkin {
            store: self.store.clone(),
        })
    }
}

struct WorkbenchTabGroupSkin {
    store: Entity<WorkbenchStore>,
}

struct DragTabPreview {
    label: SharedString,
}

impl Render for DragTabPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1p5()
            .rounded_md()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().ring)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().foreground)
            .shadow_md()
            .child(self.label.clone())
    }
}

fn is_primary_sidebar_group(group: &TabGroupContext, cx: &App) -> bool {
    group.panels().len() == 1 && group.panels()[0].panel_name(cx) == "primary_sidebar"
}

fn group_slot_name(group: &TabGroupContext, cx: &App) -> &'static str {
    let Some(first) = group.panels().first() else {
        return "center";
    };
    match first.panel_name(cx) {
        "primary_sidebar" => "left",
        "inspector" => "right",
        "terminal" | "output" | "problems" => "bottom",
        _ => "center",
    }
}

fn tab_label(panel: &Arc<dyn BasePanelView>, window: &mut Window, cx: &mut App) -> AnyElement {
    if let Some(handle) = PanelHandle::of(panel) {
        handle.title(window, cx)
    } else {
        div().child(panel.panel_name(cx)).into_any_element()
    }
}

/// Cubic Bézier quarter-circle arc helper.
fn quarter_circle_to(
    path: &mut PathBuilder,
    from: Point<Pixels>,
    corner: Point<Pixels>,
    to: Point<Pixels>,
) {
    const K: f32 = 0.552_284_8;
    path.cubic_bezier_to(to, from + (corner - from) * K, to + (corner - to) * K);
}

/// Paints a flush full-height active tab inside `[0, width] x [0, height]` with concave
/// bottom flares curving outward straight into the 1px horizontal baseline under inactive tabs.
/// Zero negative overhang => never clipped by horizontal scrolling and never overlapped by neighbors!
fn active_tab_curve_shape(is_first: bool, curve: Pixels, bg: Hsla, line_col: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let left = bounds.origin.x;
            let right = left + bounds.size.width;
            let top = bounds.origin.y;
            let bottom = top + bounds.size.height;
            let c = curve.min((bounds.size.height * 0.32).max(px(4.))).min(bounds.size.width * 0.25);
            let y_base = bottom - px(0.5);

            let wall_l = if is_first { left } else { left + c };
            let wall_r = right - c;
            if wall_r <= wall_l + px(4.) {
                return;
            }

            // Fill active tab body matching panel surface below
            let mut fill = PathBuilder::fill();
            if is_first {
                fill.move_to(point(left, bottom));
                fill.line_to(point(left, top));
                fill.line_to(point(wall_r, top));
                fill.line_to(point(wall_r, bottom - c));
                quarter_circle_to(&mut fill, point(wall_r, bottom - c), point(wall_r, bottom), point(right, bottom));
                fill.line_to(point(left, bottom));
            } else {
                fill.move_to(point(left, bottom));
                quarter_circle_to(&mut fill, point(left, bottom), point(wall_l, bottom), point(wall_l, bottom - c));
                fill.line_to(point(wall_l, top));
                fill.line_to(point(wall_r, top));
                fill.line_to(point(wall_r, bottom - c));
                quarter_circle_to(&mut fill, point(wall_r, bottom - c), point(wall_r, bottom), point(right, bottom));
                fill.line_to(point(left, bottom));
            }
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, bg);
            }

            // Crisp continuous 1px curve wall meeting the top panel border and bottom baseline
            let mut stroke = PathBuilder::stroke(px(1.));
            if !is_first {
                stroke.move_to(point(left, y_base));
                quarter_circle_to(&mut stroke, point(left, y_base), point(wall_l, y_base), point(wall_l, y_base - c));
                stroke.line_to(point(wall_l, top));
            }
            stroke.move_to(point(wall_r, top));
            stroke.line_to(point(wall_r, y_base - c));
            quarter_circle_to(&mut stroke, point(wall_r, y_base - c), point(wall_r, y_base), point(right, y_base));
            if let Ok(path) = stroke.build() {
                window.paint_path(path, line_col);
            }
        },
    )
    .absolute()
    .inset_0()
}

impl TabGroupRenderer for WorkbenchTabGroupSkin {
    /// Uniform crisp rounded outer panel frame wrapping tab bar + body together.
    fn frame(&self, group: &TabGroupContext, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        let (radius, gap_px, gapped, show_act) = {
            let st = self.store.read(cx);
            (
                st.prefs.radius_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.prefs.show_activity_bar,
            )
        };
        let is_left_sb = is_primary_sidebar_group(group, cx);
        let slot = group_slot_name(group, cx);
        let border_col = cx.theme().border;
        let gap_half = if gapped { gap_px * 0.5 } else { 0.0 };
        let r = px(radius.clamp(0.0, 12.0));
        let node_id = group.node().as_u64();

        div()
            .id(("wb-tab-group", node_id))
            .bg(cx.theme().secondary)
            .when(is_left_sb && show_act, |el| {
                // Fuse seamlessly onto the right edge of the Activity Bar with zero dividing line
                el.when(gapped, |e| {
                    e.my(px(gap_half))
                        .mr(px(gap_half))
                        .rounded_r(r)
                })
                .border_t_1()
                .border_r_1()
                .border_b_1()
                .border_color(border_col)
            })
            .when(!(is_left_sb && show_act), |el| {
                el.when(gapped, |e| e.m(px(gap_half)).rounded(r))
                    .border_1()
                    .border_color(border_col)
            })
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, {
                let store = self.store.clone();
                move |_, _, cx| {
                    store.update(cx, |st, cx| {
                        if st.focused_pane != slot {
                            st.focused_pane = slot.to_string();
                            cx.notify();
                        }
                    });
                }
            })
    }

    fn content_frame(
        &self,
        _: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> Stateful<Div> {
        div().id("wb-tab-content-frame").min_h_0().size_full()
    }

    /// Renders a clean 34px flush tab header strip matching the target reference:
    /// - Active tab runs flush to top panel border and curves outward smoothly into the baseline
    /// - Zero bottom border beneath active tab (opens seamlessly into body)
    /// - Faint short centered separator only between adjacent inactive tabs
    /// - Close buttons visible on active tab; hover-only on inactive tabs
    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if is_primary_sidebar_group(group, cx) {
            return Empty.into_any_element();
        }
        let panels = group.panels();
        if panels.is_empty() {
            return Empty.into_any_element();
        }
        let (volcano, radius) = {
            let st = self.store.read(cx);
            (st.prefs.volcano_tabs, st.prefs.radius_px)
        };
        let active_ix = group.active_ix().min(panels.len().saturating_sub(1));
        let curve = px(radius.clamp(4.0, 9.0));
        let strip_bg = cx.theme().tab_bar;
        let active_bg = cx.theme().secondary;
        let line_col = cx.theme().border;
        let fg = cx.theme().foreground;
        let muted = cx.theme().tab_foreground;
        let ring_col = cx.theme().ring;
        let zoomed = group.is_zoomed();

        let is_single_inspector = panels.len() == 1 && panels[0].panel_name(cx) == "inspector";
        let group_rc = Rc::new(group.clone());

        let tabs_row = panels.iter().enumerate().map(|(ix, panel)| {
            let is_active = ix == active_ix;
            let next_is_active = ix + 1 == active_ix;
            let is_last = ix + 1 == panels.len();
            let pid: PanelId = panel.panel_id(cx);
            let closable = !is_single_inspector && group.is_panel_closable(pid, cx);
            let tab_gid = SharedString::from(format!("wb-tab-{}-{}", group.node().as_u64(), ix));
            let title_el = tab_label(panel, window, cx);
            let short_name: SharedString = PanelHandle::of(panel)
                .and_then(|h| h.tab_name(cx))
                .unwrap_or_else(|| SharedString::from(panel.panel_name(cx)));
            let drag = group.is_draggable().then(|| group.drag_panel(ix, cx)).flatten();

            let g_sel = group_rc.clone();
            let g_cls = group_rc.clone();
            let g_drop = group_rc.clone();

            let mut tab = h_flex()
                .id(tab_gid.clone())
                .group(tab_gid.clone())
                .relative()
                .gap_1p5()
                .items_center()
                .cursor_pointer()
                .flex_shrink_0()
                .text_xs()
                .when(volcano, |el| {
                    el.h_full()
                        .when(is_active, |e| {
                            e.when(ix == 0, |first| first.pl_3().pr_4())
                                .when(ix > 0, |mid| mid.px_4())
                                .text_color(fg)
                                .font_weight(FontWeight::MEDIUM)
                                .child(active_tab_curve_shape(ix == 0, curve, active_bg, line_col))
                        })
                        .when(!is_active, |e| {
                            e.px_3()
                                .text_color(muted)
                                .border_b_1()
                                .border_color(line_col)
                                .hover(|s| s.text_color(fg))
                                .when(!next_is_active && !is_last, |sep| {
                                    sep.child(
                                        div()
                                            .absolute()
                                            .right_0()
                                            .top(px(10.))
                                            .bottom(px(11.))
                                            .w(px(1.))
                                            .bg(line_col.opacity(0.45)),
                                    )
                                })
                        })
                })
                .when(!volcano, |el| {
                    el.h(px(26.))
                        .px_2p5()
                        .rounded_md()
                        .border_1()
                        .when(is_active, |e| {
                            e.bg(active_bg)
                                .border_color(line_col)
                                .text_color(fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(!is_active, |e| {
                            e.border_color(Hsla::from(rgba(0x00000000)))
                                .text_color(muted)
                                .hover(|s| s.text_color(fg).bg(cx.theme().elevated_or_muted()))
                        })
                })
                .on_click(move |_, window, cx| g_sel.select_tab(ix, window, cx))
                .when_some(drag, |el, d| {
                    let preview_label = short_name.clone();
                    el.on_drag(d, move |drag, offset, _, cx| {
                        cx.stop_propagation();
                        drag.set_drag_offset(offset);
                        drag.set_preview_size(size(px(120.), px(28.)));
                        cx.new(|_| DragTabPreview {
                            label: preview_label.clone(),
                        })
                    })
                })
                .when(group.is_droppable(), |el| {
                    el.drag_over::<DragPanel>(|s, _, _, cx| s.bg(cx.theme().list_active))
                        .on_drop(move |drag: &DragPanel, window, cx| {
                            g_drop.drop_panel(drag.clone(), Some(ix), true, window, cx);
                        })
                })
                .child(div().relative().child(title_el));

            if closable {
                let close_btn = div()
                    .id(SharedString::from(format!("wb-tab-x-{}-{}", group.node().as_u64(), ix)))
                    .relative()
                    .size(px(16.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!is_active, |e| {
                        e.opacity(0.0).group_hover(tab_gid, |s| s.opacity(1.0))
                    })
                    .hover(|s| s.bg(cx.theme().muted))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| g_cls.close(pid, window, cx))
                    .child(Icon::new(LucideIcon::X).xsmall().text_color(if is_active { fg } else { muted }));
                tab = tab.child(close_btn);
            }
            tab.into_any_element()
        });

        let g_zoom = group_rc.clone();
        let g_drop_end = group_rc.clone();

        h_flex()
            .id(("wb-tab-bar", group.node().as_u64()))
            .w_full()
            .h(px(34.))
            .bg(strip_bg)
            .items_end()
            .child(
                h_flex()
                    .id(("wb-tabs-scroll", group.node().as_u64()))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .items_end()
                    .when(!volcano, |el| el.px_2().gap_1().items_center())
                    .children(tabs_row)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(12.))
                            .h_full()
                            .when(volcano, |e| e.border_b_1().border_color(line_col))
                            .when(group.is_droppable(), |el| {
                                el.drag_over::<DragPanel>(|s, _, _, cx| s.bg(cx.theme().list_active))
                                    .on_drop(move |drag: &DragPanel, window, cx| {
                                        g_drop_end.drop_panel(drag.clone(), None, true, window, cx);
                                    })
                            }),
                    ),
            )
            .child(
                h_flex()
                    .h_full()
                    .px_1p5()
                    .gap_1()
                    .items_center()
                    .when(volcano, |e| e.border_b_1().border_color(line_col))
                    .child(
                        Button::new(SharedString::from(format!(
                            "wb-zoom-{}",
                            group.node().as_u64()
                        )))
                        .icon(if zoomed {
                            LucideIcon::Minimize2
                        } else {
                            LucideIcon::Maximize2
                        })
                        .tooltip(if zoomed {
                            "Restore Panel (⇧Esc)"
                        } else {
                            "Maximize Panel (⇧Esc)"
                        })
                        .ghost()
                        .xsmall()
                        .on_click(move |_, window, cx| {
                            if zoomed || g_zoom.active_panel().is_some() {
                                g_zoom.toggle_zoom(window, cx);
                            }
                        }),
                    )
                    .when(zoomed, |el| {
                        el.child(div().text_xs().text_color(ring_col).child("Zoomed"))
                    }),
            )
            .on_action(move |_: &ToggleZoom, window, cx| {
                group_rc.toggle_zoom(window, cx);
            })
            .into_any_element()
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if group.is_collapsed() {
            return Empty.into_any_element();
        }
        div()
            .flex_1()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .child(panel)
            .into_any_element()
    }
}

trait ThemeMutedExt {
    fn elevated_or_muted(&self) -> Hsla;
}

impl ThemeMutedExt for gpui_kit::component::Theme {
    fn elevated_or_muted(&self) -> Hsla {
        self.muted.opacity(0.6)
    }
}
