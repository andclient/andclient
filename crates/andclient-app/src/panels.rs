//! All original dockable workbench panels built on published GPUI Kit components and Lucide icons.

use crate::state::{InspectorPayload, WorkbenchStore};
use crate::table_view::ResultTableDelegate;
use andclient_core::{
    DensityPreset, EngineKind, KeymapPreset, QueryResult, build_table_query,
};
use andclient_drivers::{fetch_marketplace, fetch_release_manifest, http_request};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::table::{DataTable, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum WorkbenchActionEvent {
    OpenTable { conn_id: String, schema: String, table: String },
    OpenSqlConsole,
    OpenNewConnection,
    OpenApiClient,
    OpenMarketplace,
    OpenSettings,
    CreateSampleSqlite,
    InspectUpdated,
    LogsUpdated,
    PreferencesChanged,
    StatusMessage(String),
}

fn tab_title_with_icon(icon: LucideIcon, text: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .gap_1p5()
        .items_center()
        .child(Icon::new(icon).xsmall())
        .child(text.into())
}

// ============================================================================
// 1. Explorer Panel (Left Dock)
// ============================================================================

pub struct ExplorerPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    search_input: Entity<InputState>,
    filter: String,
    _subs: Vec<Subscription>,
}

impl ExplorerPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections & tables..."));
        let _subs = vec![cx.subscribe_in(&search_input, window, |this, state, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.filter = state.read(cx).value().to_string();
                cx.notify();
            }
        })];
        Self {
            focus_handle: cx.focus_handle(),
            store,
            search_input,
            filter: String::new(),
            _subs,
        }
    }
}

impl EventEmitter<PanelEvent> for ExplorerPanel {}
impl EventEmitter<WorkbenchActionEvent> for ExplorerPanel {}
impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str { "explorer" }
    fn closable(&self, _: &App) -> bool { false }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}

impl Panel for ExplorerPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Explorer".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Database, "Explorer")
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> { Some(PanelControl::Toolbar) }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.filter.trim().to_ascii_lowercase();
        let (connections, active_id, tables_cache) = {
            let st = self.store.read(cx);
            (st.connections.clone(), st.active_connection_id.clone(), st.tables_cache.clone())
        };
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let active_bg = cx.theme().list_active;
        let accent = cx.theme().primary;

        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .p_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("exp-new-conn")
                            .icon(LucideIcon::Plus)
                            .label("Connect")
                            .primary()
                            .xsmall()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenNewConnection);
                            })),
                    )
                    .child(
                        Button::new("exp-sample")
                            .icon(LucideIcon::FilePlus)
                            .tooltip("Create local SQLite sample DB")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::CreateSampleSqlite);
                            })),
                    )
                    .child(
                        Button::new("exp-refresh")
                            .icon(LucideIcon::RefreshCw)
                            .tooltip("Refresh schema")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let cid = this.store.read(cx).active_connection_id.clone();
                                if let Some(id) = cid {
                                    let _ = this.store.update(cx, |st, cx| {
                                        if let Err(e) = st.refresh_tables(&id) {
                                            st.push_log(format!("Refresh failed: {e}"));
                                        }
                                        cx.notify();
                                    });
                                    cx.emit(WorkbenchActionEvent::LogsUpdated);
                                }
                            })),
                    ),
            )
            .child(div().p_2().child(Input::new(&self.search_input).xsmall()))
            .child(
                v_flex()
                    .flex_1()
                    .id("explorer-scroll")
                    .overflow_y_scroll()
                    .px_1p5()
                    .pb_3()
                    .gap_1()
                    .children(connections.into_iter().map(|conn| {
                        let is_active = active_id.as_deref() == Some(conn.id.as_str());
                        let tables = tables_cache.get(&conn.id).cloned().unwrap_or_default();
                        let cid = conn.id.clone();
                        let cid_refresh = conn.id.clone();
                        let engine_label = conn.engine.label();
                        let engine_icon = match conn.engine {
                            EngineKind::Sqlite => LucideIcon::FileCode,
                            EngineKind::Redis | EngineKind::Valkey => LucideIcon::Zap,
                            EngineKind::HttpApi => LucideIcon::Globe,
                            _ => LucideIcon::Server,
                        };
                        let filtered_tables: Vec<_> = tables
                            .into_iter()
                            .filter(|t| {
                                q.is_empty()
                                    || t.name.to_ascii_lowercase().contains(&q)
                                    || t.schema.to_ascii_lowercase().contains(&q)
                                    || conn.name.to_ascii_lowercase().contains(&q)
                            })
                            .collect();

                        v_flex()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .id(SharedString::from(format!("conn-{}", conn.id)))
                                    .px_2()
                                    .py_1p5()
                                    .gap_2()
                                    .rounded_md()
                                    .items_center()
                                    .cursor_pointer()
                                    .when(is_active, |el| el.bg(active_bg))
                                    .hover(|s| s.bg(active_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let id = cid_refresh.clone();
                                        this.store.update(cx, |st, cx| {
                                            st.active_connection_id = Some(id.clone());
                                            if !st.tables_cache.contains_key(&id) {
                                                let _ = st.refresh_tables(&id);
                                            }
                                            cx.notify();
                                        });
                                        cx.emit(WorkbenchActionEvent::LogsUpdated);
                                    }))
                                    .child(Icon::new(engine_icon).small().text_color(accent))
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(conn.name.clone()))
                                            .child(div().text_xs().text_color(muted).truncate().child(engine_label)),
                                    ),
                            )
                            .children(filtered_tables.into_iter().map(|tbl| {
                                let icon = match tbl.kind.as_str() {
                                    "view" => LucideIcon::Eye,
                                    "key" => LucideIcon::KeyRound,
                                    _ => LucideIcon::Table2,
                                };
                                let cid2 = cid.clone();
                                let schema = tbl.schema.clone();
                                let tname = tbl.name.clone();
                                let label = if tbl.schema == "main" || tbl.schema.is_empty() {
                                    tbl.name.clone()
                                } else {
                                    format!("{}.{}", tbl.schema, tbl.name)
                                };
                                let count_label = tbl.row_estimate.map(|n| n.to_string()).unwrap_or_default();
                                h_flex()
                                    .id(SharedString::from(format!("tbl-{}-{}-{}", cid2, schema, tname)))
                                    .pl_6()
                                    .pr_2()
                                    .py_1()
                                    .gap_2()
                                    .rounded_sm()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(active_bg))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkbenchActionEvent::OpenTable {
                                            conn_id: cid2.clone(),
                                            schema: schema.clone(),
                                            table: tname.clone(),
                                        });
                                    }))
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .min_w_0()
                                            .items_center()
                                            .child(Icon::new(icon).xsmall().text_color(muted))
                                            .child(div().text_xs().text_color(fg).truncate().child(label)),
                                    )
                                    .when(!count_label.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_color(muted)
                                                .child(count_label),
                                        )
                                    })
                            }))
                    })),
            )
    }
}

// ============================================================================
// 2. Welcome Panel (Center Dock)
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
}

impl Render for WelcomePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = self.store.read(cx).prefs.clone();
        let bg = cx.theme().background;
        let card = cx.theme().secondary;
        let border = cx.theme().border;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        v_flex()
            .id("welcome-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(bg)
            .p_8()
            .gap_6()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(LucideIcon::Database).large().text_color(accent))
                            .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(fg).child("andclient")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("Native cross-platform database, API, and infrastructure workbench built on Rust and GPUI Kit."),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Quick Start"))
                    .child(
                        h_flex()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                Button::new("wl-new-conn")
                                    .icon(LucideIcon::Plus)
                                    .label("New Connection")
                                    .primary()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenNewConnection))),
                            )
                            .child(
                                Button::new("wl-sample")
                                    .icon(LucideIcon::Database)
                                    .label("Create Sample SQLite DB")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::CreateSampleSqlite))),
                            )
                            .child(
                                Button::new("wl-sql")
                                    .icon(LucideIcon::CodeXml)
                                    .label("Open SQL Console")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSqlConsole))),
                            )
                            .child(
                                Button::new("wl-api")
                                    .icon(LucideIcon::Globe)
                                    .label("API Client")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenApiClient))),
                            )
                            .child(
                                Button::new("wl-mkt")
                                    .icon(LucideIcon::Store)
                                    .label("Browse Marketplace")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenMarketplace))),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Choose Keyboard Layout"))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .children([
                                KeymapPreset::Standard,
                                KeymapPreset::VsCode,
                                KeymapPreset::Zed,
                                KeymapPreset::DataGrip,
                                KeymapPreset::DBeaver,
                            ].into_iter().map(|kp| {
                                let selected = prefs.keymap == kp;
                                let btn = Button::new(SharedString::from(format!("wl-kp-{}", kp.label())))
                                    .label(kp.label())
                                    .small();
                                let btn = if selected { btn.primary() } else { btn.ghost() };
                                btn.on_click(cx.listener(move |this, _, _, cx| {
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
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Appearance & Privacy"))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("wl-mode-dark")
                                    .icon(LucideIcon::Moon)
                                    .label("Dark")
                                    .small()
                                    .when(prefs.dark_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| {
                                            st.prefs.dark_mode = true;
                                            st.save_prefs();
                                            cx.notify();
                                        });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })),
                            )
                            .child(
                                Button::new("wl-mode-light")
                                    .icon(LucideIcon::Sun)
                                    .label("Light")
                                    .small()
                                    .when(!prefs.dark_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| {
                                            st.prefs.dark_mode = false;
                                            st.save_prefs();
                                            cx.notify();
                                        });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })),
                            )
                            .child(
                                Button::new("wl-open-settings")
                                    .icon(LucideIcon::Settings)
                                    .label("All Settings")
                                    .small()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings))),
                            ),
                    ),
            )
    }
}

// ============================================================================
// 3. Table Browser Panel (Center Dock — WHERE bar, ORDER BY, LIMIT, Pagination, Table <-> JSON)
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
            limit: 200,
            page: 0,
            json_mode: false,
            table_state: table_state.clone(),
            json_editor,
            status: "Ready".to_string(),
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
                    this.store.update(cx, |st, cx| {
                        st.inspector = InspectorPayload::Cell { column: col, value: val, row_json };
                        cx.notify();
                    });
                    cx.emit(WorkbenchActionEvent::InspectUpdated);
                }
                TableEvent::SelectRow(row_ix) => {
                    let row_json = tbl.read(cx).delegate().row_json_pretty(*row_ix);
                    this.store.update(cx, |st, cx| {
                        st.inspector = InspectorPayload::Cell {
                            column: format!("Row {}", row_ix + 1),
                            value: row_json.clone(),
                            row_json,
                        };
                        cx.notify();
                    });
                    cx.emit(WorkbenchActionEvent::InspectUpdated);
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
                    st.record_query_summary(&data);
                    cx.notify();
                });
                self.table_state.update(cx, |tbl, cx| {
                    tbl.delegate_mut().set_result(data);
                    tbl.refresh(cx);
                });
                self.json_editor.update(cx, |ed, cx| {
                    ed.set_value(json_pretty, window, cx);
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.store.update(cx, |st, cx| {
                    st.push_log(format!("Query error on '{}': {e}", self.table_name));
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
}

impl Render for TableBrowserPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let bar_bg = cx.theme().secondary;

        v_flex()
            .size_full()
            .child(
                // DataGrip / DBeaver style top WHERE + ORDER BY filter bar
                h_flex()
                    .px_2()
                    .py_1p5()
                    .gap_2()
                    .bg(bar_bg)
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .child(Icon::new(LucideIcon::Funnel).xsmall().text_color(muted))
                    .child(div().flex_1().min_w(px(180.)).child(Input::new(&self.where_input).xsmall()))
                    .child(div().w(px(190.)).child(Input::new(&self.order_input).xsmall()))
                    .child(
                        Button::new("tbl-apply")
                            .icon(LucideIcon::Play)
                            .label("Apply")
                            .primary()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.page = 0;
                                this.reload(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tbl-clear")
                            .icon(LucideIcon::Eraser)
                            .tooltip("Clear filter")
                            .ghost()
                            .xsmall()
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
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.limit = match this.limit { 50 => 200, 200 => 500, 500 => 1000, _ => 50 };
                                this.reload(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tbl-refresh")
                            .icon(LucideIcon::RefreshCw)
                            .tooltip("Refresh")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    ),
            )
            .child(
                // Secondary toolbar: Table/JSON toggle, Copy exports, Pagination
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("tbl-mode-grid")
                                    .icon(LucideIcon::Table2)
                                    .label("Table")
                                    .xsmall()
                                    .when(!self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })),
                            )
                            .child(
                                Button::new("tbl-mode-json")
                                    .icon(LucideIcon::Braces)
                                    .label("JSON")
                                    .xsmall()
                                    .when(self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = true; cx.notify(); })),
                            )
                            .child(
                                Button::new("tbl-copy-csv")
                                    .icon(LucideIcon::Copy)
                                    .label("CSV")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let csv = this.table_state.read(cx).delegate().result.to_delimited(',');
                                        cx.write_to_clipboard(ClipboardItem::new_string(csv));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied CSV to clipboard".into()));
                                    })),
                            )
                            .child(
                                Button::new("tbl-copy-json")
                                    .label("JSON")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let j = this.table_state.read(cx).delegate().result.to_json_pretty();
                                        cx.write_to_clipboard(ClipboardItem::new_string(j));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied JSON to clipboard".into()));
                                    })),
                            )
                            .child(
                                Button::new("tbl-copy-sql")
                                    .label("SQL")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let engine = this.store.read(cx).find_connection(&this.conn_id).map(|c| c.engine).unwrap_or(EngineKind::Sqlite);
                                        let sql = this.table_state.read(cx).delegate().result.to_sql_inserts(&this.table_name, engine);
                                        cx.write_to_clipboard(ClipboardItem::new_string(sql));
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Copied SQL INSERTs to clipboard".into()));
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().text_xs().text_color(muted).child(self.status.clone()))
                            .child(
                                Button::new("tbl-prev")
                                    .icon(LucideIcon::ChevronLeft)
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.page > 0 { this.page -= 1; this.reload(window, cx); }
                                    })),
                            )
                            .child(
                                Button::new("tbl-next")
                                    .icon(LucideIcon::ChevronRight)
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.page += 1;
                                        this.reload(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(if self.json_mode {
                    Editor::new(&self.json_editor).readonly(true).bordered(false).into_any_element()
                } else {
                    DataTable::new(&self.table_state).stripe(true).bordered(true).into_any_element()
                }),
            )
    }
}

// ============================================================================
// 4. SQL Console Panel (Center Dock — syntax-highlighted Editor + resizable result grid)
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
        let initial_sql = "-- Write SQL against the active connection (click Run or press Cmd/Ctrl+Enter)\nSELECT o.order_number, g.name AS organization, o.status, o.total_cents, o.currency, o.metadata_json\nFROM orders o\nJOIN organizations g ON g.id = o.org_id\nORDER BY o.total_cents DESC;";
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
                    st.record_query_summary(&data);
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
                    st.push_log(format!("SQL error: {e}"));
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
}

impl Render for SqlConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_name = self.store.read(cx).active_connection().map(|c| c.name.clone()).unwrap_or_else(|| "None".into());
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_2()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .bg(cx.theme().secondary)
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
                                    .primary()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, window, cx| this.run_sql(window, cx))),
                            )
                            .child(
                                Button::new("sql-mode-tbl")
                                    .label("Table")
                                    .xsmall()
                                    .when(!self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })),
                            )
                            .child(
                                Button::new("sql-mode-json")
                                    .label("JSON")
                                    .xsmall()
                                    .when(self.json_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| { this.json_mode = true; cx.notify(); })),
                            )
                            .child(
                                Button::new("sql-copy-csv")
                                    .icon(LucideIcon::Copy)
                                    .label("CSV")
                                    .ghost()
                                    .xsmall()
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
                div().flex_1().min_h_0().child(
                    v_resizable("sql-split")
                        .child(
                            resizable_panel()
                                .size(px(210.))
                                .size_range(px(90.)..px(600.))
                                .child(Editor::new(&self.editor).bordered(false)),
                        )
                        .child(
                            resizable_panel().child(if self.json_mode {
                                Editor::new(&self.json_editor).readonly(true).bordered(false).into_any_element()
                            } else {
                                DataTable::new(&self.table_state).stripe(true).bordered(true).into_any_element()
                            }),
                        ),
                ),
            )
    }
}

// ============================================================================
// 5. API Client Panel (Real HTTP requests + selectable JSON response)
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
                .default_value("// Click Send to execute a live HTTP request")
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
}

impl Render for ApiClientPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .bg(cx.theme().secondary)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("api-method")
                            .label(self.method.clone())
                            .xsmall()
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
                    .child(div().flex_1().child(Input::new(&self.url_input).xsmall()))
                    .child(
                        Button::new("api-send")
                            .icon(LucideIcon::Play)
                            .label("Send")
                            .primary()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    )
                    .child(div().text_xs().text_color(muted).child(self.status.clone())),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_resizable("api-split")
                        .child(resizable_panel().size(px(140.)).child(Editor::new(&self.body_editor).bordered(false)))
                        .child(resizable_panel().child(Editor::new(&self.response_editor).readonly(true).bordered(false))),
                ),
            )
    }
}

// ============================================================================
// 6. Marketplace Panel (Live sync from https://aaclient.cc.cd/api/v1/marketplace)
// ============================================================================

pub struct MarketplacePanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    search_input: Entity<InputState>,
    kind_filter: String,
    query: String,
    _subs: Vec<Subscription>,
}

impl MarketplacePanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search drivers, extensions, themes..."));
        let _subs = vec![cx.subscribe_in(&search_input, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = s.read(cx).value().to_string();
                cx.notify();
            }
        })];
        let mut p = Self {
            focus_handle: cx.focus_handle(),
            store,
            search_input,
            kind_filter: "all".to_string(),
            query: String::new(),
            _subs,
        };
        p.refresh(cx);
        p
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let url = self.store.read(cx).prefs.marketplace_url.clone();
        match fetch_marketplace(&url) {
            Ok(items) => {
                let count = items.len();
                self.store.update(cx, |st, cx| {
                    st.marketplace = items;
                    st.marketplace_status = format!("Synced {count} packages from {url}");
                    st.push_log(st.marketplace_status.clone());
                    cx.notify();
                });
            }
            Err(e) => {
                self.store.update(cx, |st, cx| {
                    st.marketplace_status = format!("Sync failed: {e}");
                    st.push_log(st.marketplace_status.clone());
                    cx.notify();
                });
            }
        }
        cx.emit(WorkbenchActionEvent::LogsUpdated);
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for MarketplacePanel {}
impl EventEmitter<WorkbenchActionEvent> for MarketplacePanel {}
impl Focusable for MarketplacePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for MarketplacePanel {
    fn panel_name(&self) -> &'static str { "marketplace" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for MarketplacePanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Marketplace".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Store, "Marketplace")
    }
}

impl Render for MarketplacePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (items, status) = {
            let st = self.store.read(cx);
            (st.marketplace.clone(), st.marketplace_status.clone())
        };
        let q = self.query.trim().to_ascii_lowercase();
        let filtered: Vec<_> = items
            .into_iter()
            .filter(|p| {
                (self.kind_filter == "all" || p.kind == self.kind_filter)
                    && (q.is_empty()
                        || p.name.to_ascii_lowercase().contains(&q)
                        || p.description.to_ascii_lowercase().contains(&q)
                        || p.id.to_ascii_lowercase().contains(&q))
            })
            .collect();
        let border = cx.theme().border;
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .bg(card)
                    .items_center()
                    .child(div().flex_1().child(Input::new(&self.search_input).xsmall()))
                    .children(["all", "driver", "extension", "theme"].into_iter().map(|k| {
                        Button::new(SharedString::from(format!("mkt-k-{k}")))
                            .label(k)
                            .xsmall()
                            .when(self.kind_filter == k, |b| b.primary())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.kind_filter = k.to_string();
                                cx.notify();
                            }))
                    }))
                    .child(
                        Button::new("mkt-refresh")
                            .icon(LucideIcon::RefreshCw)
                            .label("Refresh")
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(div().px_3().py_1().text_xs().text_color(muted).child(status))
            .child(
                v_flex()
                    .id("mkt-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_2()
                    .children(filtered.into_iter().map(|pkg| {
                        let icon = match pkg.kind.as_str() {
                            "driver" => LucideIcon::Plug,
                            "theme" => LucideIcon::Palette,
                            _ => LucideIcon::Package,
                        };
                        let repo_url = pkg.repo_url.clone();
                        h_flex()
                            .p_3()
                            .gap_3()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .bg(card)
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_3()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .child(Icon::new(icon).text_color(accent))
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(pkg.name.clone()))
                                                    .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(format!("v{}", pkg.latest_version)))
                                                    .when(pkg.verified, |el| el.child(Icon::new(LucideIcon::BadgeCheck).xsmall().text_color(accent))),
                                            )
                                            .child(div().text_xs().text_color(muted).truncate().child(pkg.description.clone())),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        Button::new(SharedString::from(format!("mkt-open-{}", pkg.id)))
                                            .icon(LucideIcon::ExternalLink)
                                            .label("Repo")
                                            .ghost()
                                            .xsmall()
                                            .on_click(move |_, _, cx| cx.open_url(&repo_url)),
                                    ),
                            )
                    })),
            )
    }
}

// ============================================================================
// 7. Settings & Theme Studio Panel
// ============================================================================

pub struct SettingsPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
}

impl SettingsPanel {
    pub fn new(store: Entity<WorkbenchStore>, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), store }
    }
}

impl EventEmitter<PanelEvent> for SettingsPanel {}
impl EventEmitter<WorkbenchActionEvent> for SettingsPanel {}
impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for SettingsPanel {
    fn panel_name(&self) -> &'static str { "settings" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for SettingsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Settings".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Settings, "Settings")
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (prefs, release_status) = {
            let st = self.store.read(cx);
            (st.prefs.clone(), st.release_status.clone())
        };
        let border = cx.theme().border;
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;

        v_flex()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_6()
            .gap_4()
            .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child("Settings & Appearance Studio"))
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Theme, Density & Corner Rounding"))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("set-dark")
                                    .icon(LucideIcon::Moon)
                                    .label("Dark Mode")
                                    .small()
                                    .when(prefs.dark_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.dark_mode = true; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })),
                            )
                            .child(
                                Button::new("set-light")
                                    .icon(LucideIcon::Sun)
                                    .label("Light Mode")
                                    .small()
                                    .when(!prefs.dark_mode, |b| b.primary())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.dark_mode = false; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    })),
                            )
                            .children([DensityPreset::Compact, DensityPreset::Normal, DensityPreset::Relaxed].into_iter().map(|d| {
                                Button::new(SharedString::from(format!("set-d-{d:?}")))
                                    .label(format!("{d:?}"))
                                    .small()
                                    .when(prefs.density == d, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.density = d; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    }))
                            }))
                            .children([0.0f32, 4.0, 6.0, 10.0, 14.0].into_iter().map(|r| {
                                Button::new(SharedString::from(format!("set-r-{r}")))
                                    .label(format!("Radius {r:.0}px"))
                                    .small()
                                    .when((prefs.radius_px - r).abs() < 0.1, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |st, cx| { st.prefs.radius_px = r; st.save_prefs(); cx.notify(); });
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                    }))
                            })),
                    ),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Keyboard Profile"))
                    .child(
                        h_flex().gap_2().flex_wrap().children(
                            [KeymapPreset::Standard, KeymapPreset::VsCode, KeymapPreset::Zed, KeymapPreset::DataGrip, KeymapPreset::DBeaver]
                                .into_iter()
                                .map(|kp| {
                                    Button::new(SharedString::from(format!("set-kp-{}", kp.label())))
                                        .label(kp.label())
                                        .small()
                                        .when(prefs.keymap == kp, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |st, cx| { st.prefs.keymap = kp; st.save_prefs(); cx.notify(); });
                                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                        }))
                                }),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Developer Mode, Crash Reports & Telemetry"))
                    .child(
                        Switch::new("sw-dev")
                            .checked(prefs.developer_mode)
                            .label("Developer Mode (local extension loading)")
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.store.update(cx, |st, cx| { st.prefs.developer_mode = *checked; st.save_prefs(); cx.notify(); });
                            })),
                    )
                    .child(
                        Switch::new("sw-crash")
                            .checked(prefs.crash_reports_enabled)
                            .label("Enable crash reports (https://aaclient.cc.cd/api/v1/crashes)")
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.store.update(cx, |st, cx| { st.prefs.crash_reports_enabled = *checked; st.save_prefs(); cx.notify(); });
                            })),
                    )
                    .child(
                        Switch::new("sw-tel")
                            .checked(prefs.telemetry_enabled)
                            .label("Enable anonymous usage telemetry (optional)")
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.store.update(cx, |st, cx| { st.prefs.telemetry_enabled = *checked; st.save_prefs(); cx.notify(); });
                            })),
                    ),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Updates & Releases"))
                    .child(div().text_xs().text_color(muted).child(release_status))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("set-check-upd")
                                    .icon(LucideIcon::Download)
                                    .label("Check for Updates")
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let url = this.store.read(cx).prefs.release_manifest_url.clone();
                                        let msg = match fetch_release_manifest(&url) {
                                            Ok(m) => {
                                                let cur = env!("CARGO_PKG_VERSION");
                                                let text = if m.version == cur {
                                                    format!("Up to date (v{cur})")
                                                } else {
                                                    format!("Latest: {} (current v{cur})", m.tag_name)
                                                };
                                                this.store.update(cx, |st, cx| {
                                                    st.latest_release = Some(m);
                                                    st.release_status = text.clone();
                                                    cx.notify();
                                                });
                                                text
                                            }
                                            Err(e) => {
                                                let t = format!("Update check failed: {e}");
                                                this.store.update(cx, |st, cx| { st.release_status = t.clone(); cx.notify(); });
                                                t
                                            }
                                        };
                                        cx.emit(WorkbenchActionEvent::StatusMessage(msg));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("set-open-dl")
                                    .icon(LucideIcon::ExternalLink)
                                    .label("Downloads Portal")
                                    .ghost()
                                    .small()
                                    .on_click(|_, _, cx| cx.open_url("https://aaclient.cc.cd/downloads")),
                            ),
                    ),
            )
    }
}

// ============================================================================
// 8. Inspector Panel (Right Dock — 100% selectable cell/JSON viewer)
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
}

impl Render for InspectorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_2()
                    .py_1p5()
                    .border_b_1()
                    .border_color(border)
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).truncate().child(self.heading.clone()))
                    .child(
                        Button::new("ins-copy")
                            .icon(LucideIcon::Copy)
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let txt = this.editor.read(cx).value().to_string();
                                cx.write_to_clipboard(ClipboardItem::new_string(txt));
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().child(Editor::new(&self.editor).readonly(true).bordered(false)))
    }
}

// ============================================================================
// 9. Output & Logs Panel (Bottom Dock — selectable dynamic logs)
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
        tab_title_with_icon(LucideIcon::Terminal, "Output")
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new("out-copy")
                            .icon(LucideIcon::Copy)
                            .label("Copy")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let txt = this.editor.read(cx).value().to_string();
                                cx.write_to_clipboard(ClipboardItem::new_string(txt));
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
            .child(div().flex_1().min_h_0().child(Editor::new(&self.editor).readonly(true).bordered(false)))
    }
}

// ============================================================================
// 10. MCP Server Panel (Bottom Dock)
// ============================================================================

pub struct McpPanel {
    focus_handle: FocusHandle,
    editor: Entity<EditorState>,
}

impl McpPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        Self { focus_handle: cx.focus_handle(), editor }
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
}

impl Render for McpPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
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
            .child(div().flex_1().min_h_0().child(Editor::new(&self.editor).readonly(true).bordered(false)))
    }
}
