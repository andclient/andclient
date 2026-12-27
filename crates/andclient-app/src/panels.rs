//! Core editor, data grid, API client, welcome, inspector, output, problems, and MCP panels.

use crate::icons::resolve_icon;
use crate::state::{InspectorPayload, WorkbenchStore, control_size};
use crate::table_view::ResultTableDelegate;
use andclient_core::{
    EngineKind, KeymapPreset, PackageManifest, QueryResult, ThemePalette, build_table_query,
};
use andclient_drivers::http_request;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum WorkbenchActionEvent {
    OpenTable { conn_id: String, schema: String, table: String },
    OpenSqlConsole,
    OpenNewConnection { initial_driver_id: Option<String> },
    OpenApiClient,
    OpenMcpTab,
    OpenTerminal,
    OpenCustomizeLayout,
    OpenPackageDetail(PackageManifest),
    OpenExtensionWorkbench(PackageManifest),
    OpenSettings { section: Option<String> },
    OpenSidebar(String),
    InstallPackage(PackageManifest),
    UninstallPackage { id: String, cascade: bool },
    TogglePackageEnabled { id: String, enabled: bool },
    ApplyTheme(ThemePalette),
    RunCommand { handler: String, target: String, owner_id: String },
    CreateSampleSqlite,
    RefreshMarketplace,
    InspectUpdated,
    LogsUpdated,
    PreferencesChanged,
    StatusMessage(String),
}

pub fn tab_title_with_icon(icon: LucideIcon, text: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(Icon::new(icon).xsmall())
        .child(text.into())
}

// ============================================================================
// 1. Welcome Panel (Main Editor Area)
// ============================================================================

pub struct WelcomePanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
}

impl WelcomePanel {
    pub fn new(store: Entity<WorkbenchStore>, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), store }
    }
}

impl EventEmitter<PanelEvent> for WelcomePanel {}
impl EventEmitter<WorkbenchActionEvent> for WelcomePanel {}
impl Focusable for WelcomePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for WelcomePanel {
    fn panel_name(&self) -> &'static str { "welcome" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for WelcomePanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Welcome".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Sparkles, "Welcome")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for WelcomePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (prefs, installed, counts, radius, ring_px, gap_px, gapped, focused) = {
            let st = self.store.read(cx);
            (
                st.prefs.clone(),
                st.registry.packages.clone(),
                st.registry.counts(),
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.focused_pane == "center",
            )
        };
        let ctrl_sz = control_size(prefs.density);
        let bg = cx.theme().background;
        let card = cx.theme().secondary;
        let border = if focused && ring_px > 0.0 { cx.theme().ring } else { cx.theme().border };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(bg)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .id("welcome-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(card)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(border)
            .p_10()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(920.))
                    .gap_8()
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .gap_3()
                                    .items_center()
                                    .child(div().size(px(38.)).rounded_lg().bg(accent).flex().items_center().justify_center().child(Icon::new(LucideIcon::Layers).large().text_color(Hsla::from(rgba(0xffffffff)))))
                                    .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(fg).child("andclient")),
                            )
                            .child(div().text_sm().text_color(muted).child("Native extensible workbench — fast, modular, under 200 MB RAM.")),
                    )
                    // Centered two-column workspace hub (Start actions + Guides / Packages)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_10()
                            .items_start()
                            .flex_wrap()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(260.))
                                    .gap_3()
                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Start"))
                                    .child(
                                        v_flex()
                                            .gap_2()
                                            .max_w(px(280.))
                                            .child(Button::new("wl-new-conn").w_full().icon(LucideIcon::Plus).label("New Connection...").with_size(ctrl_sz).primary().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenNewConnection { initial_driver_id: None }))))
                                            .child(Button::new("wl-sample").w_full().icon(LucideIcon::Database).label("Create Sample SQLite DB").with_size(ctrl_sz).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::CreateSampleSqlite))))
                                            .child(Button::new("wl-sql").w_full().icon(LucideIcon::CodeXml).label("Open SQL Console").with_size(ctrl_sz).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSqlConsole))))
                                            .child(Button::new("wl-term").w_full().icon(LucideIcon::SquareTerminal).label("Open Terminal").with_size(ctrl_sz).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTerminal))))
                                            .child(Button::new("wl-ext").w_full().icon(LucideIcon::Blocks).label("Browse Extensions & Drivers").with_size(ctrl_sz).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".to_string())))))
                                            .child(Button::new("wl-settings").w_full().icon(LucideIcon::Settings).label("Settings & Appearance").with_size(ctrl_sz).ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings { section: None })))),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(300.))
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("Quick Start & Packages ({} ext · {} drv · {} thm)", counts.0, counts.1, counts.2)))
                                            .child(Button::new("wl-mkt-more").icon(LucideIcon::Download).label("Marketplace").with_size(ctrl_sz).ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".to_string()))))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .id("wl-guide-cust")
                                                    .p_3().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background).cursor_pointer()
                                                    .hover(|s| s.border_color(cx.theme().ring))
                                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenCustomizeLayout)))
                                                    .child(Icon::new(LucideIcon::SlidersHorizontal).small().text_color(accent))
                                                    .child(v_flex().gap_0p5().child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Customize Layout, Gaps & Themes")).child(div().text_xs().text_color(muted).child("Tune panel gaps, rounding, volcano tabs, High Contrast & density."))),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("wl-guide-term")
                                                    .p_3().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background).cursor_pointer()
                                                    .hover(|s| s.border_color(cx.theme().ring))
                                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTerminal)))
                                                    .child(Icon::new(LucideIcon::SquareTerminal).small().text_color(Hsla::from(rgba(0xfbbf24ff))))
                                                    .child(v_flex().gap_0p5().child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Integrated Shell Terminal")).child(div().text_xs().text_color(muted).child("Run commands directly in the bottom panel with Ctrl+`."))),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .flex_wrap()
                                                    .pt_1()
                                                    .children(installed.into_iter().take(8).map(|pkg| {
                                                        let m = pkg.manifest.clone();
                                                        let icon = resolve_icon(m.display_icon());
                                                        Button::new(SharedString::from(format!("wl-pkg-{}", m.id)))
                                                            .icon(icon)
                                                            .label(m.name.clone())
                                                            .small()
                                                            .ghost()
                                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()));
                                                            }))
                                                    })),
                                            ),
                                    ),
                            ),
                    )
                    // Footer appearance & keymap strip
                    .child(
                        v_flex()
                            .pt_4()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .gap_2p5()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("THEME & KEYMAP PROFILE"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .items_center()
                                    .child(Button::new("wl-mode-dark").icon(LucideIcon::Moon).label("Dark").with_size(ctrl_sz).when(prefs.dark_mode && !prefs.high_contrast && prefs.active_theme_id.is_none(), |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.dark_mode = true; st.prefs.high_contrast = false; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })))
                                    .child(Button::new("wl-mode-hc").icon(LucideIcon::Sparkles).label("High Contrast").with_size(ctrl_sz).when(prefs.dark_mode && prefs.high_contrast && prefs.active_theme_id.is_none(), |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.dark_mode = true; st.prefs.high_contrast = true; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })))
                                    .child(Button::new("wl-mode-light").icon(LucideIcon::Sun).label("Light").with_size(ctrl_sz).when(!prefs.dark_mode && prefs.active_theme_id.is_none(), |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.dark_mode = false; st.prefs.high_contrast = false; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })))
                                    .child(div().w(px(1.)).h(px(18.)).bg(cx.theme().border))
                                    .children([
                                        KeymapPreset::Standard,
                                        KeymapPreset::Classic,
                                        KeymapPreset::Compact,
                                        KeymapPreset::Grid,
                                        KeymapPreset::Chord,
                                    ].into_iter().map(|kp| {
                                        let selected = prefs.keymap == kp;
                                        Button::new(SharedString::from(format!("wl-kp-{}", kp.label())))
                                            .label(kp.label())
                                            .with_size(ctrl_sz)
                                            .when(selected, |b| b.primary())
                                            .when(!selected, |b| b.ghost())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, cx| {
                                                    st.prefs.keymap = kp;
                                                    st.prefs.onboarding_done = true;
                                                    st.save_prefs();
                                                    cx.notify();
                                                });
                                                cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                            }))
                                    })),
                            ),
                    ),
            ))
    }
}

// ============================================================================
// 2. Table Browser Panel (WHERE bar, ORDER BY, LIMIT, Pagination, Table <-> JSON)
// ============================================================================

pub struct TableBrowserPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    conn_id: String,
    schema: String,
    table_name: String,
    where_input: Entity<InputState>,
    order_input: Entity<InputState>,
    limit: usize,
    page: usize,
    json_mode: bool,
    table_state: Entity<TableState<ResultTableDelegate>>,
    json_editor: Entity<EditorState>,
    status: String,
    selection_label: String,
    _subs: Vec<Subscription>,
}

impl TableBrowserPanel {
    pub fn new(
        store: Entity<WorkbenchStore>,
        conn_id: String,
        schema: String,
        table_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let default_limit = store
            .read(cx)
            .registry
            .setting_string("dbclient.defaultLimit", "200")
            .parse::<usize>()
            .unwrap_or(200);
        let where_input = cx.new(|cx| InputState::new(window, cx).placeholder("WHERE clause (e.g. status = 'paid' AND total_cents > 10000)"));
        let order_input = cx.new(|cx| InputState::new(window, cx).placeholder("ORDER BY (e.g. id DESC)"));
        let json_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(false)
        });
        let table_state = cx.new(|cx| {
            TableState::new(ResultTableDelegate::new(QueryResult::empty("")), window, cx)
                .cell_selectable(true)
                .row_selectable(true)
                .col_selectable(true)
        });

        let mut panel = Self {
            focus_handle: cx.focus_handle(),
            store,
            conn_id,
            schema,
            table_name,
            where_input: where_input.clone(),
            order_input: order_input.clone(),
            limit: default_limit,
            page: 0,
            json_mode: false,
            table_state: table_state.clone(),
            json_editor,
            status: "Ready".to_string(),
            selection_label: "No cell".to_string(),
            _subs: Vec::new(),
        };

        let sub_where = cx.subscribe_in(&where_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.page = 0;
                this.reload(window, cx);
            }
        });
        let sub_order = cx.subscribe_in(&order_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.page = 0;
                this.reload(window, cx);
            }
        });
        let sub_table = cx.subscribe_in(&table_state, window, |this, tbl, ev: &TableEvent, _, cx| {
            match ev {
                TableEvent::SelectCell(row_ix, col_ix) => {
                    let del = tbl.read(cx).delegate();
                    let col = del.result.columns.get(*col_ix).map(|c| c.name.clone()).unwrap_or_default();
                    let val = del.cell_value(*row_ix, *col_ix).map(|v| v.display()).unwrap_or_default();
                    let row_json = del.row_json_pretty(*row_ix);
                    this.selection_label = format!("R{} · C{} ({col})", row_ix + 1, col_ix + 1);
                    this.store.update(cx, |st, cx| {
                        st.inspector = InspectorPayload::Cell { column: col, value: val, row_json };
                        cx.notify();
                    });
                    cx.emit(WorkbenchActionEvent::InspectUpdated);
                    cx.notify();
                }
                TableEvent::SelectRow(row_ix) => {
                    let row_json = tbl.read(cx).delegate().row_json_pretty(*row_ix);
                    this.selection_label = format!("Row {} selected", row_ix + 1);
                    this.store.update(cx, |st, cx| {
                        st.inspector = InspectorPayload::Cell {
                            column: format!("Row {}", row_ix + 1),
                            value: row_json.clone(),
                            row_json,
                        };
                        cx.notify();
                    });
                    cx.emit(WorkbenchActionEvent::InspectUpdated);
                    cx.notify();
                }
                _ => {}
            }
        });
        panel._subs = vec![sub_where, sub_order, sub_table];
        panel.reload(window, cx);
        panel
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.store.read(cx).find_connection(&self.conn_id).cloned() else {
            self.status = "Connection missing".to_string();
            return;
        };
        let hub = self.store.read(cx).hub.clone();
        let res = if matches!(profile.engine, EngineKind::Redis | EngineKind::Valkey) {
            hub.fetch_redis_key(&profile, &self.table_name)
        } else {
            let where_clause = self.where_input.read(cx).value().to_string();
            let order_by = self.order_input.read(cx).value().to_string();
            let sql = build_table_query(
                profile.engine,
                &self.schema,
                &self.table_name,
                &where_clause,
                &order_by,
                self.limit,
                self.page * self.limit,
            );
            hub.execute_sql(&profile, &sql)
        };

        match res {
            Ok(data) => {
                self.status = format!("{} rows · {} ms · page {}", data.rows.len(), data.elapsed_ms, self.page + 1);
                let json_pretty = data.to_json_pretty();
                self.store.update(cx, |st, cx| {
                    st.record_query_summary(&self.conn_id, &data);
                    cx.notify();
                });
                self.table_state.update(cx, |tbl, cx| {
                    tbl.delegate_mut().set_result(data);
                    tbl.refresh(cx);
                });
                self.json_editor.update(cx, |ed, cx| ed.set_value(json_pretty, window, cx));
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.store.update(cx, |st, cx| {
                    st.push_problem(format!("Query error on '{}': {e}", self.table_name));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
        }
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for TableBrowserPanel {}
impl EventEmitter<WorkbenchActionEvent> for TableBrowserPanel {}
impl Focusable for TableBrowserPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for TableBrowserPanel {
    fn panel_name(&self) -> &'static str { "table_browser" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for TableBrowserPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some(self.table_name.clone().into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Table2, self.table_name.clone())
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> { Some(PanelControl::Toolbar) }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for TableBrowserPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped, density) = {
            let st = self.store.read(cx);
            (st.focused_pane == "center", st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode, st.prefs.density)
        };
        let ctrl_sz = control_size(density);
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        let muted = cx.theme().muted_foreground;
        let bar_bg = cx.theme().tab_bar;

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .bg(bar_bg)
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .flex_wrap()
                    .child(Icon::new(LucideIcon::Funnel).small().text_color(muted))
                    .child(div().flex_1().min_w(px(240.)).child(Input::new(&self.where_input).with_size(ctrl_sz)))
                    .child(div().w(px(210.)).min_w(px(160.)).child(Input::new(&self.order_input).with_size(ctrl_sz)))
                    .child(
                        Button::new("tbl-apply")
                            .icon(LucideIcon::Play)
                            .label("Apply")
                            .tooltip("Run WHERE and ORDER BY filter")
                            .primary()
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.page = 0;
                                this.reload(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tbl-clear")
                            .icon(LucideIcon::Eraser)
                            .label("Clear")
                            .tooltip("Clear filter")
                            .ghost()
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.where_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.order_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.page = 0;
                                this.reload(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tbl-limit")
                            .label(format!("LIMIT {}", self.limit))
                            .tooltip("Cycle page row limit")
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.limit = match this.limit { 50 => 200, 200 => 500, 500 => 1000, _ => 50 };
                                this.reload(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tbl-refresh")
                            .icon(LucideIcon::RefreshCw)
                            .tooltip("Reload table")
                            .ghost()
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    ),
            )
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Button::new("tbl-mode-grid")
                                    .icon(LucideIcon::Table2)
                                    .label("Table")
                                    .tooltip("View as spreadsheet grid")
                                    .with_size(ctrl_sz)
                                    .when(!self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })),
                            )
                            .child(
                                Button::new("tbl-mode-json")
                                    .icon(LucideIcon::Braces)
                                    .label("JSON")
                                    .tooltip("View as formatted selectable JSON")
                                    .with_size(ctrl_sz)
                                    .when(self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = true; cx.notify(); })),
                            )
                            .child(div().w(px(1.)).h(px(18.)).bg(border))
                            .child(
                                Button::new("tbl-copy-csv")
                                    .icon(LucideIcon::Copy)
                                    .label("CSV")
                                    .tooltip("Copy visible rows as CSV")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let csv = this.table_state.read(cx).delegate().result.to_delimited(',');
                                        cx.write_to_clipboard(ClipboardItem::new_string(csv));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied CSV".into()));
                                    })),
                            )
                            .child(
                                Button::new("tbl-copy-json")
                                    .label("JSON")
                                    .tooltip("Copy visible rows as JSON")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let j = this.table_state.read(cx).delegate().result.to_json_pretty();
                                        cx.write_to_clipboard(ClipboardItem::new_string(j));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied JSON".into()));
                                    })),
                            )
                            .child(
                                Button::new("tbl-copy-sql")
                                    .label("SQL")
                                    .tooltip("Copy visible rows as SQL INSERT statements")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let engine = this.store.read(cx).find_connection(&this.conn_id).map(|c| c.engine).unwrap_or(EngineKind::Sqlite);
                                        let sql = this.table_state.read(cx).delegate().result.to_sql_inserts(&this.table_name, engine);
                                        cx.write_to_clipboard(ClipboardItem::new_string(sql));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied SQL INSERTs".into()));
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(cx.theme().list_active)
                                    .border_1()
                                    .border_color(cx.theme().list_active_border.opacity(0.6))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .child(self.selection_label.clone()),
                            )
                            .child(div().text_xs().text_color(muted).child(self.status.clone()))
                            .child(
                                Button::new("tbl-prev")
                                    .icon(LucideIcon::ChevronLeft)
                                    .tooltip("Previous page")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.page > 0 { this.page -= 1; this.reload(window, cx); }
                                    })),
                            )
                            .child(
                                Button::new("tbl-next")
                                    .icon(LucideIcon::ChevronRight)
                                    .tooltip("Next page")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.page += 1;
                                        this.reload(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div().flex_1().min_h_0().size_full().child(if self.json_mode {
                    Editor::new(&self.json_editor).size_full().readonly(true).bordered(false).into_any_element()
                } else {
                    DataTable::new(&self.table_state).stripe(true).bordered(true).into_any_element()
                }),
            ))
    }
}

// ============================================================================
// 3. SQL Console Panel
// ============================================================================

pub struct SqlConsolePanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    editor: Entity<EditorState>,
    table_state: Entity<TableState<ResultTableDelegate>>,
    json_editor: Entity<EditorState>,
    json_mode: bool,
    status: String,
    _subs: Vec<Subscription>,
}

impl SqlConsolePanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_sql = "-- Execute SQL against the active connection\nSELECT o.order_number, g.name AS organization, o.status, o.total_cents, o.currency, o.metadata_json\nFROM orders o\nJOIN organizations g ON g.id = o.org_id\nORDER BY o.total_cents DESC;";
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("sql".to_string())
                .line_number(true)
                .indent_guides(true)
                .soft_wrap(false)
                .default_value(initial_sql)
        });
        let json_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(false)
        });
        let table_state = cx.new(|cx| {
            TableState::new(ResultTableDelegate::new(QueryResult::empty("")), window, cx)
                .cell_selectable(true)
                .row_selectable(true)
                .col_selectable(true)
        });
        let sub_table = cx.subscribe_in(&table_state, window, |this, tbl, ev: &TableEvent, _, cx| {
            if let TableEvent::SelectCell(r, c) = ev {
                let del = tbl.read(cx).delegate();
                let col = del.result.columns.get(*c).map(|x| x.name.clone()).unwrap_or_default();
                let val = del.cell_value(*r, *c).map(|v| v.display()).unwrap_or_default();
                let row_json = del.row_json_pretty(*r);
                this.store.update(cx, |st, cx| {
                    st.inspector = InspectorPayload::Cell { column: col, value: val, row_json };
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::InspectUpdated);
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            store,
            editor,
            table_state,
            json_editor,
            json_mode: false,
            status: "Ready".to_string(),
            _subs: vec![sub_table],
        }
    }

    pub fn run_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.store.read(cx).active_connection().cloned() else {
            self.status = "No active connection".to_string();
            return;
        };
        let sql = self.editor.read(cx).value().to_string();
        let hub = self.store.read(cx).hub.clone();
        match hub.execute_sql(&profile, &sql) {
            Ok(data) => {
                self.status = format!("{} rows · {} ms", data.rows.len(), data.elapsed_ms);
                let json_pretty = data.to_json_pretty();
                self.store.update(cx, |st, cx| {
                    st.record_query_summary(&profile.id, &data);
                    cx.notify();
                });
                self.table_state.update(cx, |t, cx| {
                    t.delegate_mut().set_result(data);
                    t.refresh(cx);
                });
                self.json_editor.update(cx, |ed, cx| ed.set_value(json_pretty, window, cx));
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.store.update(cx, |st, cx| {
                    st.push_problem(format!("SQL error: {e}"));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
        }
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for SqlConsolePanel {}
impl EventEmitter<WorkbenchActionEvent> for SqlConsolePanel {}
impl Focusable for SqlConsolePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for SqlConsolePanel {
    fn panel_name(&self) -> &'static str { "sql_console" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for SqlConsolePanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("SQL Console".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::CodeXml, "SQL Console")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for SqlConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active_name, focused, radius, ring_px, gap_px, gapped, density) = {
            let st = self.store.read(cx);
            (
                st.active_connection().map(|c| c.name.clone()).unwrap_or_else(|| "None".into()),
                st.focused_pane == "center",
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.prefs.density,
            )
        };
        let ctrl_sz = control_size(density);
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        let muted = cx.theme().muted_foreground;

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .bg(cx.theme().tab_bar)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Button::new("sql-run")
                                    .icon(LucideIcon::Play)
                                    .label("Run")
                                    .tooltip("Execute SQL query")
                                    .primary()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| this.run_sql(window, cx))),
                            )
                            .child(
                                Button::new("sql-mode-tbl")
                                    .label("Table")
                                    .with_size(ctrl_sz)
                                    .when(!self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })),
                            )
                            .child(
                                Button::new("sql-mode-json")
                                    .label("JSON")
                                    .with_size(ctrl_sz)
                                    .when(self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = true; cx.notify(); })),
                            )
                            .child(
                                Button::new("sql-copy-csv")
                                    .icon(LucideIcon::Copy)
                                    .label("CSV")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let csv = this.table_state.read(cx).delegate().result.to_delimited(',');
                                        cx.write_to_clipboard(ClipboardItem::new_string(csv));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied CSV".into()));
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(div().text_xs().text_color(muted).child(format!("Target: {active_name}")))
                            .child(div().text_xs().text_color(muted).child(self.status.clone())),
                    ),
            )
            .child(
                div().flex_1().min_h_0().size_full().child(
                    v_resizable("sql-split")
                        .child(
                            resizable_panel()
                                .size(px(220.))
                                .size_range(px(90.)..px(600.))
                                .child(div().size_full().child(Editor::new(&self.editor).size_full().bordered(false))),
                        )
                        .child(
                            resizable_panel().child(div().size_full().border_t_1().border_color(border).child(if self.json_mode {
                                Editor::new(&self.json_editor).size_full().readonly(true).bordered(false).into_any_element()
                            } else {
                                DataTable::new(&self.table_state).stripe(true).bordered(true).into_any_element()
                            })),
                        ),
                ),
            ))
    }
}

// ============================================================================
// 4. API Client Panel (Requires ext-api-client + driver-http-rest)
// ============================================================================

pub struct ApiClientPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    method: String,
    url_input: Entity<InputState>,
    body_editor: Entity<EditorState>,
    response_editor: Entity<EditorState>,
    status: String,
}

impl ApiClientPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("https://aaclient.cc.cd/api/v1/stats")
                .placeholder("https://...")
        });
        let body_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
        });
        let response_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .default_value("// Click Send to execute an HTTP request using the HTTP REST Driver")
        });
        Self {
            focus_handle: cx.focus_handle(),
            store,
            method: "GET".to_string(),
            url_input,
            body_editor,
            response_editor,
            status: "Ready".to_string(),
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_driver = self.store.read(cx).registry.is_enabled("driver-http-rest");
        if !has_driver {
            self.status = "HTTP REST Driver required".to_string();
            self.response_editor.update(cx, |ed, cx| {
                ed.set_value("// Install 'driver-http-rest' from Extensions to execute HTTP requests.".to_string(), window, cx);
            });
            cx.emit(WorkbenchActionEvent::StatusMessage("Install HTTP REST Driver (driver-http-rest) first".into()));
            cx.notify();
            return;
        }
        let url = self.url_input.read(cx).value().to_string();
        let body_raw = self.body_editor.read(cx).value().to_string();
        let body = if body_raw.trim().is_empty() || self.method == "GET" { None } else { Some(body_raw.as_str()) };
        let mut headers = BTreeMap::new();
        if body.is_some() {
            headers.insert("Content-Type".to_string(), "application/json".to_string());
        }
        match http_request(&self.method, &url, &headers, body) {
            Ok(out) => {
                self.status = format!("HTTP {} · {} ms · {} bytes", out.status, out.elapsed_ms, out.body.len());
                let pretty = serde_json::from_str::<serde_json::Value>(&out.body)
                    .and_then(|v| serde_json::to_string_pretty(&v))
                    .unwrap_or(out.body);
                self.response_editor.update(cx, |ed, cx| ed.set_value(pretty, window, cx));
                self.store.update(cx, |st, cx| {
                    st.push_log(format!("HTTP {} {} -> {} ({} ms)", self.method, url, out.status, out.elapsed_ms));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.response_editor.update(cx, |ed, cx| ed.set_value(format!("{e}"), window, cx));
            }
        }
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for ApiClientPanel {}
impl EventEmitter<WorkbenchActionEvent> for ApiClientPanel {}
impl Focusable for ApiClientPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for ApiClientPanel {
    fn panel_name(&self) -> &'static str { "api_client" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for ApiClientPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("API Client".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Globe, "API Client")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for ApiClientPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (has_driver, http_manifest, focused, radius, ring_px, gap_px, gapped, density) = {
            let st = self.store.read(cx);
            (
                st.registry.is_enabled("driver-http-rest"),
                st.find_catalog_manifest("driver-http-rest"),
                st.focused_pane == "center",
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.prefs.density,
            )
        };
        let ctrl_sz = control_size(density);
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        let muted = cx.theme().muted_foreground;
        let warn = cx.theme().warning;

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .when(!has_driver, |el| {
                el.child(
                    h_flex()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .bg(cx.theme().tab_bar)
                        .border_b_1()
                        .border_color(warn)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(LucideIcon::TriangleAlert).small().text_color(warn))
                                .child(div().text_xs().text_color(cx.theme().foreground).child("No HTTP driver installed yet. Install 'driver-http-rest' (attaches to API Client) to send live requests.")),
                        )
                        .when_some(http_manifest.clone(), |row, m| {
                            row.child(
                                Button::new("api-install-driver")
                                    .icon(LucideIcon::Download)
                                    .label("Install HTTP Driver")
                                    .primary()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkbenchActionEvent::InstallPackage(m.clone()));
                                    })),
                            )
                        }),
                )
            })
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .bg(cx.theme().tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .child(
                        Button::new("api-method")
                            .label(self.method.clone())
                            .tooltip("Cycle HTTP method")
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.method = match this.method.as_str() {
                                    "GET" => "POST",
                                    "POST" => "PUT",
                                    "PUT" => "PATCH",
                                    "PATCH" => "DELETE",
                                    _ => "GET",
                                }.to_string();
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w(px(220.)).child(Input::new(&self.url_input).with_size(ctrl_sz)))
                    .child(
                        Button::new("api-send")
                            .icon(LucideIcon::Play)
                            .label("Send")
                            .primary()
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    )
                    .child(div().text_xs().text_color(muted).child(self.status.clone())),
            )
            .child(
                div().flex_1().min_h_0().size_full().child(
                    v_resizable("api-split")
                        .child(
                            resizable_panel().size(px(160.)).child(div().size_full().child(Editor::new(&self.body_editor).size_full().bordered(false))),
                        )
                        .child(
                            resizable_panel().child(div().size_full().border_t_1().border_color(border).child(Editor::new(&self.response_editor).size_full().readonly(true).bordered(false))),
                        ),
                ),
            ))
    }
}

// ============================================================================
// 5. Inspector Panel (Secondary Side Bar — selectable cell & JSON viewer)
// ============================================================================

pub struct InspectorPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    editor: Entity<EditorState>,
    heading: String,
}

impl InspectorPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(true)
        });
        let mut p = Self {
            focus_handle: cx.focus_handle(),
            store,
            editor,
            heading: "Inspector".to_string(),
        };
        p.sync_from_store(window, cx);
        p
    }

    pub fn sync_from_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let payload = self.store.read(cx).inspector.clone();
        let (heading, text) = match payload {
            InspectorPayload::Cell { column, value, row_json } => (
                format!("Column: {column}"),
                format!("// Selected value (selectable & copyable)\n{value}\n\n// Full row JSON\n{row_json}"),
            ),
            InspectorPayload::Message { title, body } => (title, body),
        };
        self.heading = heading;
        self.editor.update(cx, |ed, cx| ed.set_value(text, window, cx));
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for InspectorPanel {}
impl Focusable for InspectorPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for InspectorPanel {
    fn panel_name(&self) -> &'static str { "inspector" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for InspectorPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Inspector".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Braces, "Inspector")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped, is_empty) = {
            let st = self.store.read(cx);
            (
                st.focused_pane == "right",
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                matches!(st.inspector, InspectorPayload::Message { .. }),
            )
        };
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        let muted = cx.theme().muted_foreground;
        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "right".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .h(px(36.))
                    .px_3()
                    .bg(cx.theme().tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).truncate().child(if is_empty { "INSPECTOR".to_string() } else { self.heading.clone() }))
                    .when(!is_empty, |el| {
                        el.child(
                            Button::new("ins-copy")
                                .icon(LucideIcon::Copy)
                                .tooltip("Copy inspected content")
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(this.editor.read(cx).value().to_string()));
                                })),
                        )
                    }),
            )
            .child(if is_empty {
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .gap_2p5()
                    .child(Icon::new(LucideIcon::Braces).large().text_color(muted))
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().foreground).child("Object Inspector"))
                    .child(div().text_xs().text_color(muted).text_center().child("Select any table cell, row, column, index, or foreign key to inspect full formatted JSON and values."))
                    .into_any_element()
            } else {
                div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false)).into_any_element()
            }))
    }
}

// ============================================================================
// 6. Output & Problems Panels (Bottom Dock)
// ============================================================================

pub struct OutputPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    editor: Entity<EditorState>,
}

impl OutputPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = store.read(cx).logs_text();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(true)
                .default_value(initial)
        });
        Self { focus_handle: cx.focus_handle(), store, editor }
    }

    pub fn sync_from_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.store.read(cx).logs_text();
        self.editor.update(cx, |ed, cx| ed.set_value(text, window, cx));
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for OutputPanel {}
impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for OutputPanel {
    fn panel_name(&self) -> &'static str { "output" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for OutputPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Output".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::FileText, "Output")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            (st.focused_pane == "bottom", st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode)
        };
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "bottom".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new("out-copy")
                            .icon(LucideIcon::Copy)
                            .label("Copy")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.editor.read(cx).value().to_string()));
                            })),
                    )
                    .child(
                        Button::new("out-clear")
                            .icon(LucideIcon::Trash)
                            .label("Clear")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.store.update(cx, |st, cx| { st.logs.clear(); cx.notify(); });
                                this.sync_from_store(window, cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false))))
    }
}

pub struct ProblemsPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    editor: Entity<EditorState>,
}

impl ProblemsPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = store.read(cx).problems_text();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(true)
                .default_value(initial)
        });
        Self { focus_handle: cx.focus_handle(), store, editor }
    }

    pub fn sync_from_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.store.read(cx).problems_text();
        self.editor.update(cx, |ed, cx| ed.set_value(text, window, cx));
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for ProblemsPanel {}
impl Focusable for ProblemsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for ProblemsPanel {
    fn panel_name(&self) -> &'static str { "problems" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for ProblemsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Problems".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::TriangleAlert, "Problems")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for ProblemsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            (st.focused_pane == "bottom", st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode)
        };
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "bottom".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .justify_end()
                    .child(
                        Button::new("prob-clear")
                            .icon(LucideIcon::Trash)
                            .label("Clear")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.store.update(cx, |st, cx| { st.problems.clear(); cx.notify(); });
                                this.sync_from_store(window, cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false))))
    }
}

// ============================================================================
// 7. MCP Server Panel
// ============================================================================

pub struct McpPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    focus_slot: &'static str,
    editor: Entity<EditorState>,
}

impl McpPanel {
    pub fn new(store: Entity<WorkbenchStore>, focus_slot: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let doc = serde_json::to_string_pretty(&serde_json::json!({
            "mcpServers": {
                "andclient": {
                    "command": "andclient",
                    "args": ["mcp", "serve"]
                }
            },
            "tools": andclient_mcp::tool_definitions()
        })).unwrap_or_default();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .default_value(doc)
        });
        Self { focus_handle: cx.focus_handle(), store, focus_slot, editor }
    }
}

impl EventEmitter<PanelEvent> for McpPanel {}
impl Focusable for McpPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for McpPanel {
    fn panel_name(&self) -> &'static str { "mcp" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for McpPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("MCP Server".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Bot, "MCP Server")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for McpPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slot = self.focus_slot;
        let (focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            (st.focused_pane == slot, st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode)
        };
        let border = cx.theme().border;
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { border };
        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = slot.into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full()
            .bg(cx.theme().secondary)
            .rounded(px(radius))
            .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
            .border_color(frame_border)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_bar)
                    .border_b_1()
                    .border_color(border)
                    .justify_between()
                    .items_center()
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Built-in MCP JSON-RPC 2.0 stdio server (`andclient mcp serve`)"))
                    .child(
                        Button::new("mcp-copy")
                            .icon(LucideIcon::Copy)
                            .label("Copy Config")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.editor.read(cx).value().to_string()));
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false))))
    }
}
