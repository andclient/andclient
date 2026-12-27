//! Custom DockArea & TabGroup renderer so every panel's outer rounded border wraps
//! its header/tab bar AND body together as one seamless unit, with real concave Bézier
//! volcano active tabs, hover-only close buttons, zero vertical tab dividers,
//! invisible wide resize handles, and fullscreen zoom controls.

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

    /// Completely invisible at rest; reveals a clean glowing accent bar across a zero-footprint 10px hit zone on hover/drag.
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

/// Cubic Bézier quarter-circle arc helper matching smooth volcano/folder tab flares.
fn quarter_circle_to(
    path: &mut PathBuilder,
    from: Point<Pixels>,
    corner: Point<Pixels>,
    to: Point<Pixels>,
) {
    const K: f32 = 0.552_284_8;
    path.cubic_bezier_to(to, from + (corner - from) * K, to + (corner - to) * K);
}

/// Paints a smooth concave outward-flaring volcano tab fill + crisp open-bottom curved contour.
fn volcano_tab_shape(is_first: bool, radius: Pixels, bg: Hsla, stroke_col: Hsla) -> impl IntoElement {
    let curve = radius.min(px(10.)).max(px(4.));
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let left = bounds.origin.x;
            let right = left + bounds.size.width;
            let top = bounds.origin.y;
            let bottom = top + bounds.size.height;
            let r = radius.min((bounds.size.height * 0.36).max(px(4.)));

            let tab_left = if is_first { left } else { left + curve };
            let tab_right = right - curve;

            if tab_right <= tab_left + r * 1.5 {
                return;
            }

            // 1. Filled volcano body matching panel surface below
            let mut fill = PathBuilder::fill();
            if is_first {
                fill.move_to(point(left, bottom));
                fill.line_to(point(left, top));
                fill.line_to(point(tab_right - r, top));
                quarter_circle_to(&mut fill, point(tab_right - r, top), point(tab_right, top), point(tab_right, top + r));
                fill.line_to(point(tab_right, bottom - curve));
                quarter_circle_to(&mut fill, point(tab_right, bottom - curve), point(tab_right, bottom), point(right, bottom));
                fill.line_to(point(left, bottom));
            } else {
                fill.move_to(point(left, bottom));
                quarter_circle_to(&mut fill, point(left, bottom), point(tab_left, bottom), point(tab_left, bottom - curve));
                fill.line_to(point(tab_left, top + r));
                quarter_circle_to(&mut fill, point(tab_left, top + r), point(tab_left, top), point(tab_left + r, top));
                fill.line_to(point(tab_right - r, top));
                quarter_circle_to(&mut fill, point(tab_right - r, top), point(tab_right, top), point(tab_right, top + r));
                fill.line_to(point(tab_right, bottom - curve));
                quarter_circle_to(&mut fill, point(tab_right, bottom - curve), point(tab_right, bottom), point(right, bottom));
            }
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, bg);
            }

            // 2. Open-bottom crisp curve outline (merges seamlessly into panel body with no bottom border!)
            let mut stroke = PathBuilder::stroke(px(1.));
            if is_first {
                // Skip flat top edge on first tab because outer panel frame already draws it
                stroke.move_to(point(tab_right - r, top + px(0.5)));
                quarter_circle_to(&mut stroke, point(tab_right - r, top + px(0.5)), point(tab_right, top + px(0.5)), point(tab_right, top + r));
                stroke.line_to(point(tab_right, bottom - curve));
                quarter_circle_to(&mut stroke, point(tab_right, bottom - curve), point(tab_right, bottom - px(0.5)), point(right, bottom - px(0.5)));
            } else {
                stroke.move_to(point(left, bottom - px(0.5)));
                quarter_circle_to(&mut stroke, point(left, bottom - px(0.5)), point(tab_left, bottom - px(0.5)), point(tab_left, bottom - curve));
                stroke.line_to(point(tab_left, top + r));
                quarter_circle_to(&mut stroke, point(tab_left, top + r), point(tab_left, top + px(0.5)), point(tab_left + r, top + px(0.5)));
                stroke.line_to(point(tab_right - r, top + px(0.5)));
                quarter_circle_to(&mut stroke, point(tab_right - r, top + px(0.5)), point(tab_right, top + px(0.5)), point(tab_right, top + r));
                stroke.line_to(point(tab_right, bottom - curve));
                quarter_circle_to(&mut stroke, point(tab_right, bottom - curve), point(tab_right, bottom - px(0.5)), point(right, bottom - px(0.5)));
            }
            if let Ok(path) = stroke.build() {
                window.paint_path(path, stroke_col);
            }
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .when(is_first, |el| el.left_0())
    .when(!is_first, |el| el.left(-curve))
    .right(-curve)
}

impl TabGroupRenderer for WorkbenchTabGroupSkin {
    /// Outer rounded panel frame wrapping BOTH the tab header strip AND body as ONE container.
    fn frame(&self, group: &TabGroupContext, _: &mut Window, cx: &mut App) -> Stateful<Div> {
        let (radius, gap_px, gapped, ring_px, show_act, focused_pane) = {
            let st = self.store.read(cx);
            (
                st.prefs.radius_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.prefs.focus_ring_px,
                st.prefs.show_activity_bar,
                st.focused_pane.clone(),
            )
        };
        let is_left_sb = is_primary_sidebar_group(group, cx);
        let slot = group_slot_name(group, cx);
        let is_focused = focused_pane == slot || group.is_zoomed();
        let border_w = px(if is_focused && ring_px > 0.0 {
            ring_px
        } else {
            1.0
        });
        let border_col = if is_focused && ring_px > 0.0 {
            cx.theme().ring
        } else {
            cx.theme().border
        };
        let gap_half = if gapped { gap_px * 0.5 } else { 0.0 };
        let node_id = group.node().as_u64();

        div()
            .id(("wb-tab-group", node_id))
            .bg(cx.theme().secondary)
            .when(is_left_sb && show_act, |el| {
                // Fuse seamlessly onto the right edge of the Activity Bar with zero seam border
                el.when(gapped, |e| {
                    e.my(px(gap_half))
                        .mr(px(gap_half))
                        .rounded_r(px(radius))
                })
                .border_t(border_w)
                .border_r(border_w)
                .border_b(border_w)
                .border_color(border_col)
            })
            .when(!(is_left_sb && show_act), |el| {
                // Standalone rounded panel wrapping header + tabs + body together
                el.when(gapped, |e| e.m(px(gap_half)).rounded(px(radius)))
                    .border(border_w)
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

    /// Renders tabs cleanly inside the panel's top edge with real concave volcano curves,
    /// zero vertical divider ticks, hover-only close buttons, and right-side zoom button.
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
        let tab_r = px(radius.clamp(4.0, 12.0));
        let strip_bg = cx.theme().tab_bar;
        let active_bg = cx.theme().secondary;
        let subtle_line = cx.theme().border.opacity(0.65);
        let curve_line = subtle_line;
        let ring_col = cx.theme().ring;
        let fg = cx.theme().foreground;
        let muted = cx.theme().tab_foreground;
        let zoomed = group.is_zoomed();

        let is_single_inspector = panels.len() == 1 && panels[0].panel_name(cx) == "inspector";
        let group_rc = Rc::new(group.clone());

        let tabs_row = panels.iter().enumerate().map(|(ix, panel)| {
            let is_active = ix == active_ix;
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
                .px_3()
                .gap_2()
                .items_center()
                .cursor_pointer()
                .flex_shrink_0()
                .text_xs()
                .when(volcano, |el| {
                    el.when(is_active, |e| {
                        e.h(if ix == 0 { px(38.) } else { px(34.) })
                            .text_color(fg)
                            .font_weight(FontWeight::MEDIUM)
                            .child(volcano_tab_shape(ix == 0, tab_r, active_bg, curve_line))
                    })
                    .when(!is_active, |e| {
                        e.h_full()
                            .text_color(muted)
                            .border_b_1()
                            .border_color(subtle_line)
                            .hover(|s| s.text_color(fg).bg(active_bg.opacity(0.45)))
                    })
                })
                .when(!volcano, |el| {
                    // Clean 4-sided rounded pill tab — zero one-sided top stripe!
                    el.h(px(28.))
                        .my(px(5.))
                        .rounded_md()
                        .border_1()
                        .when(is_active, |e| {
                            e.bg(active_bg)
                                .border_color(ring_col)
                                .text_color(fg)
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .when(!is_active, |e| {
                            e.border_color(Hsla::from(rgba(0x00000000)))
                                .text_color(muted)
                                .hover(|s| s.text_color(fg).bg(active_bg.opacity(0.45)))
                        })
                })
                .on_click(move |_, window, cx| g_sel.select_tab(ix, window, cx))
                .when_some(drag, |el, d| {
                    let preview_label = short_name.clone();
                    el.on_drag(d, move |drag, offset, _, cx| {
                        cx.stop_propagation();
                        drag.set_drag_offset(offset);
                        drag.set_preview_size(size(px(120.), px(30.)));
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
                    .size(px(18.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    // Active tab keeps close visible; inactive tabs reveal close ONLY on hover
                    .when(!is_active, |e| {
                        e.opacity(0.0).group_hover(tab_gid, |s| s.opacity(1.0))
                    })
                    .hover(|s| s.bg(cx.theme().muted))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| g_cls.close(pid, window, cx))
                    .child(Icon::new(LucideIcon::X).xsmall().text_color(muted));
                tab = tab.child(close_btn);
            }
            tab.into_any_element()
        });

        let g_zoom = group_rc.clone();
        let g_drop_end = group_rc.clone();

        h_flex()
            .id(("wb-tab-bar", group.node().as_u64()))
            .w_full()
            .h(px(38.))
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
                    // Remaining header fill carries subtle baseline to right actions
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(16.))
                            .h_full()
                            .when(volcano, |e| e.border_b_1().border_color(subtle_line))
                            .when(group.is_droppable(), |el| {
                                el.drag_over::<DragPanel>(|s, _, _, cx| s.bg(cx.theme().list_active))
                                    .on_drop(move |drag: &DragPanel, window, cx| {
                                        g_drop_end.drop_panel(drag.clone(), None, true, window, cx);
                                    })
                            }),
                    ),
            )
            // Right-side group controls: Fullscreen/Maximize toggle
            .child(
                h_flex()
                    .h_full()
                    .px_2()
                    .gap_1()
                    .items_center()
                    .when(volcano, |e| e.border_b_1().border_color(subtle_line))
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
                            "Maximize / Fullscreen Panel (⇧Esc)"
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
                        el.child(
                            div()
                                .text_xs()
                                .text_color(ring_col)
                                .child("Zoomed"),
                        )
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
