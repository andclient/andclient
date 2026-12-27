//! Core editor, data grid, API client, welcome, inspector, output, problems, and MCP panels.

use crate::autocomplete::{
    order_suggestions, render_suggestion_list, replace_trailing_token, sql_suggestions,
    where_suggestions,
};
use crate::data_grid::{DataGridView, GridEvent};
use crate::icons::resolve_icon;
use crate::state::{InspectorPayload, WorkbenchStore, control_radius, control_size, parse_hex_color};
use crate::workspace_store::SqlScript;
use andclient_core::{
    EngineKind, KeymapPreset, PackageManifest, QueryResult, ThemePalette, build_table_query,
    data_dir,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone, Debug)]
pub enum WorkbenchActionEvent {
    OpenTable { conn_id: String, schema: String, table: String },
    OpenSqlConsole,
    OpenNewConnection { initial_driver_id: Option<String> },
    OpenApiRequest(String),
    ApiWorkspaceChanged,
    OpenMcpTab,
    OpenTerminal,
    NewTerminal { shell: Option<String> },
    FocusTerminal(String),
    CloseTerminal(String),
    RunTerminalSnippet(String),
    OpenSqlScript(String),
    SqlScriptsChanged,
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
        let (prefs, installed, counts) = {
            let st = self.store.read(cx);
            (st.prefs.clone(), st.registry.packages.clone(), st.registry.counts())
        };
        let ctrl_sz = control_size(prefs.density);
        let card = cx.theme().tab_active;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        v_flex()
            .id("welcome-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(card)
            .p_7()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(920.))
                    .gap_5()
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
                                    .min_w(px(280.))
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(format!("Quick Start ({} ext · {} drv)", counts.0, counts.1)))
                                            .child(Button::new("wl-mkt-more").icon(LucideIcon::Download).label("Marketplace").xsmall().ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".to_string()))))),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .id("wl-guide-cust")
                                                    .w_full().p_3().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background).cursor_pointer()
                                                    .hover(|s| s.border_color(cx.theme().ring))
                                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenCustomizeLayout)))
                                                    .child(Icon::new(LucideIcon::SlidersHorizontal).small().text_color(accent))
                                                    .child(v_flex().flex_1().min_w_0().gap_0p5().child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Customize Layout, Gaps & Themes")).child(div().text_xs().text_color(muted).child("Tune panel gaps, rounding, volcano tabs, High Contrast & density."))),
                                            )
                                            .child(
                                                h_flex()
                                                    .id("wl-guide-term")
                                                    .w_full().p_3().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background).cursor_pointer()
                                                    .hover(|s| s.border_color(cx.theme().ring))
                                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTerminal)))
                                                    .child(Icon::new(LucideIcon::SquareTerminal).small().text_color(Hsla::from(rgba(0xfbbf24ff))))
                                                    .child(v_flex().flex_1().min_w_0().gap_0p5().child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(fg).child("Integrated Shell Terminal")).child(div().text_xs().text_color(muted).child("Run commands directly in the bottom panel with Ctrl+`."))),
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
                    // Footer appearance & keymap strip (two clean rows so nothing clips!)
                    .child(
                        v_flex()
                            .pt_2()
                            .gap_2()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("COLOR THEME"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .items_center()
                                    .children([
                                        ("Volcano Cobalt", LucideIcon::Moon, "Cobalt"),
                                        ("High Contrast", LucideIcon::Sparkles, "HC Dark"),
                                        ("High Contrast Light", LucideIcon::Sun, "HC Light"),
                                        ("Daylight Cobalt", LucideIcon::Sun, "Light"),
                                        ("Obsidian Violet", LucideIcon::Palette, "Violet"),
                                        ("Nordic Frost", LucideIcon::Palette, "Nordic"),
                                    ].into_iter().map(|(preset, icon, short)| {
                                        let active = prefs.active_theme_id.is_none() && prefs.theme_preset.eq_ignore_ascii_case(preset);
                                        Button::new(SharedString::from(format!("wl-th-{preset}")))
                                            .icon(icon)
                                            .label(short)
                                            .xsmall()
                                            .when(active, |b| b.primary())
                                            .when(!active, |b| b.ghost())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, cx| {
                                                    let is_dark = !matches!(preset, "Daylight Cobalt" | "High Contrast Light");
                                                    let is_hc = matches!(preset, "High Contrast" | "High Contrast Light");
                                                    st.prefs.theme_preset = preset.to_string();
                                                    st.prefs.theme_name = preset.to_string();
                                                    st.prefs.dark_mode = is_dark;
                                                    st.prefs.high_contrast = is_hc;
                                                    st.prefs.active_theme_id = None;
                                                    st.save_prefs();
                                                    cx.notify();
                                                });
                                                cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                            }))
                                    }))
                                    .child(Button::new("wl-more-themes").label("All Themes...").xsmall().ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings { section: Some("themes".into()) })))),
                            )
                            .child(div().pt_1().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("KEYMAP PROFILE"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_wrap()
                                    .items_center()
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
                                            .xsmall()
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
            )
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
    grid: Entity<DataGridView>,
    json_editor: Entity<EditorState>,
    pk_cols: Vec<String>,
    dirty_count: usize,
    status: String,
    selection_label: String,
    filter_sug_target: Option<&'static str>, // "where" | "order"
    row_estimate: Option<u64>,
    json_dirty: bool,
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
        let where_input = cx.new(|cx| InputState::new(window, cx).placeholder("WHERE status = 'paid'"));
        let order_input = cx.new(|cx| InputState::new(window, cx).placeholder("ORDER BY id DESC"));
        let json_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(false)
        });
        let pk_cols = store
            .read(cx)
            .find_connection(&conn_id)
            .cloned()
            .map(|p| store.read(cx).hub.fetch_table_pk_columns(&p, &schema, &table_name))
            .unwrap_or_default();
        let editable = store
            .read(cx)
            .find_connection(&conn_id)
            .is_some_and(|p| matches!(p.engine, EngineKind::Sqlite | EngineKind::Postgres | EngineKind::Mysql) && !p.read_only);
        let grid = cx.new(|cx| DataGridView::new(QueryResult::empty(""), editable, window, cx));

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
            grid: grid.clone(),
            json_editor,
            pk_cols,
            dirty_count: 0,
            status: "Ready".to_string(),
            selection_label: "No cell".to_string(),
            filter_sug_target: None,
            row_estimate: None,
            json_dirty: true,
            _subs: Vec::new(),
        };

        let sub_where = cx.subscribe_in(&where_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.filter_sug_target = None;
                    this.page = 0;
                    this.reload(window, cx);
                }
                InputEvent::Change | InputEvent::Focus => {
                    this.filter_sug_target = Some("where");
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.filter_sug_target = None;
                    cx.notify();
                }
            }
        });
        let sub_order = cx.subscribe_in(&order_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.filter_sug_target = None;
                    this.page = 0;
                    this.reload(window, cx);
                }
                InputEvent::Change | InputEvent::Focus => {
                    this.filter_sug_target = Some("order");
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.filter_sug_target = None;
                    cx.notify();
                }
            }
        });
        let sub_grid = cx.subscribe_in(&grid, window, |this, _, ev: &GridEvent, window, cx| {
            match ev.clone() {
                GridEvent::SelectionChanged { label, column, value, row_json } => {
                    this.selection_label = label;
                    this.store.update(cx, |st, cx| {
                        st.inspector = InspectorPayload::Cell { column, value, row_json };
                        cx.notify();
                    });
                    cx.emit(WorkbenchActionEvent::InspectUpdated);
                    cx.notify();
                }
                GridEvent::SortChanged { column, asc } => {
                    let engine = this.store.read(cx).find_connection(&this.conn_id).map(|c| c.engine).unwrap_or(EngineKind::Sqlite);
                    let next_order = match asc {
                        Some(true) => format!("{} ASC", engine.quote_ident(&column)),
                        Some(false) => format!("{} DESC", engine.quote_ident(&column)),
                        None => String::new(),
                    };
                    this.order_input.update(cx, |i, cx| i.set_value(next_order, window, cx));
                    this.page = 0;
                    this.reload(window, cx);
                }
                GridEvent::DirtyChanged(n) => {
                    this.dirty_count = n;
                    cx.notify();
                }
                GridEvent::LoadMore => {
                    this.load_more(window, cx);
                }
                GridEvent::RequestSave => {
                    this.save_changes(window, cx);
                }
                GridEvent::StatusMessage(msg) => {
                    cx.emit(WorkbenchActionEvent::StatusMessage(msg));
                }
            }
        });
        panel._subs = vec![sub_where, sub_order, sub_grid];
        panel.reload(window, cx);
        panel
    }

    fn refresh_json_lazy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preview = {
            let res = &self.grid.read(cx).result;
            let cap = res.rows.len().min(500);
            let vals: Vec<serde_json::Value> = res.rows.iter().take(cap).map(|row| {
                let mut map = serde_json::Map::new();
                for (ci, col) in res.columns.iter().enumerate() {
                    map.insert(col.name.clone(), row.get(ci).map(|c| c.to_json()).unwrap_or(serde_json::Value::Null));
                }
                serde_json::Value::Object(map)
            }).collect();
            let mut txt = serde_json::to_string_pretty(&vals).unwrap_or_else(|_| "[]".into());
            if res.rows.len() > cap {
                txt = format!("// Showing first {cap} of {} loaded rows (use Copy JSON for full page)\n{txt}", res.rows.len());
            }
            txt
        };
        self.json_dirty = false;
        self.json_editor.update(cx, |ed, cx| ed.set_value(preview, window, cx));
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.store.read(cx).find_connection(&self.conn_id).cloned() else {
            self.status = "Connection missing".to_string();
            return;
        };
        let hub = self.store.read(cx).hub.clone();
        self.page = 0;
        let is_kv = matches!(profile.engine, EngineKind::Redis | EngineKind::Valkey);
        let schema = self.schema.clone();
        let table = self.table_name.clone();
        let limit = self.limit;
        let where_clause = self.where_input.read(cx).value().to_string();
        let order_by = self.order_input.read(cx).value().to_string();
        let sql = if is_kv {
            format!("GET {table}")
        } else {
            build_table_query(profile.engine, &schema, &table, &where_clause, &order_by, limit, 0)
        };
        self.status = "Loading...".to_string();
        self.json_dirty = true;
        let pk_cols = self.pk_cols.clone();
        let conn_id = self.conn_id.clone();
        let need_est = self.row_estimate.is_none() && !is_kv;
        let weak = cx.entity().downgrade();

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = if is_kv {
                hub.fetch_redis_key(&profile, &table)
            } else {
                hub.execute_sql(&profile, &sql)
            };
            let est = if need_est {
                hub.estimate_row_count(&profile, &schema, &table)
            } else {
                None
            };
            let _ = tx.send((res, est));
        });

        let mut win_json = self.json_mode;
        cx.spawn_in(window, async move |_, cx| {
            let got = loop {
                match rx.try_recv() {
                    Ok(v) => break Some(v),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break None,
                }
            };
            let Some((res, est)) = got else { return };
            let _ = weak.update_in(cx, |this, window, cx| {
                if est.is_some() {
                    this.row_estimate = est;
                }
                match res {
                    Ok(mut data) => {
                        for col in &mut data.columns {
                            col.primary_key = pk_cols.iter().any(|p| p == &col.name);
                        }
                        let has_more = !is_kv && data.rows.len() >= limit;
                        let est_txt = this.row_estimate.map(|n| format!(" / ~{n}")).unwrap_or_default();
                        this.status = format!("{}{est_txt} rows · {} ms", data.rows.len(), data.elapsed_ms);
                        this.store.update(cx, |st, cx| {
                            st.record_query_summary(&conn_id, &data);
                            cx.notify();
                        });
                        this.dirty_count = 0;
                        this.grid.update(cx, |g, cx| {
                            g.total_estimate = this.row_estimate;
                            g.set_result(data, has_more, 0, cx);
                        });
                        win_json = this.json_mode;
                        if win_json {
                            this.refresh_json_lazy(window, cx);
                        } else {
                            this.json_dirty = true;
                        }
                        cx.emit(WorkbenchActionEvent::LogsUpdated);
                    }
                    Err(e) => {
                        this.status = format!("Error: {e}");
                        this.store.update(cx, |st, cx| {
                            st.push_problem(format!("Query error on '{}': {e}", this.table_name));
                            cx.notify();
                        });
                        cx.emit(WorkbenchActionEvent::LogsUpdated);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn load_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.store.read(cx).find_connection(&self.conn_id).cloned() else {
            return;
        };
        if matches!(profile.engine, EngineKind::Redis | EngineKind::Valkey) {
            return;
        }
        let next_page = self.page + 1;
        let limit = self.limit;
        let where_clause = self.where_input.read(cx).value().to_string();
        let order_by = self.order_input.read(cx).value().to_string();
        let sql = build_table_query(profile.engine, &self.schema, &self.table_name, &where_clause, &order_by, limit, next_page * limit);
        let hub = self.store.read(cx).hub.clone();
        self.status = "Loading next page...".to_string();
        let weak = cx.entity().downgrade();

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = hub.execute_sql(&profile, &sql);
            let _ = tx.send(res);
        });

        cx.spawn_in(window, async move |_, cx| {
            let got = loop {
                match rx.try_recv() {
                    Ok(v) => break Some(v),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break None,
                }
            };
            let Some(res) = got else { return };
            let _ = weak.update_in(cx, |this, window, cx| {
                match res {
                    Ok(more) => {
                        let has_more = more.rows.len() >= limit;
                        this.page = next_page;
                        this.grid.update(cx, |g, cx| g.append_rows(more, has_more, cx));
                        let (loaded, off) = {
                            let g = this.grid.read(cx);
                            (g.result.rows.len(), g.page_offset)
                        };
                        let est_txt = this.row_estimate.map(|n| format!(" / ~{n}")).unwrap_or_default();
                        this.status = if off > 0 {
                            format!("rows {}..{}{est_txt}", off + 1, off + loaded)
                        } else {
                            format!("{loaded}{est_txt} rows")
                        };
                        if this.json_mode {
                            this.refresh_json_lazy(window, cx);
                        } else {
                            this.json_dirty = true;
                        }
                    }
                    Err(e) => {
                        this.grid.update(cx, |g, cx| { g.loading_more = false; cx.notify(); });
                        this.status = format!("Load failed: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn preview_dml(&mut self, cx: &mut Context<Self>) {
        let engine = self.store.read(cx).find_connection(&self.conn_id).map(|c| c.engine).unwrap_or(EngineKind::Sqlite);
        match self.grid.read(cx).build_dml_statements(engine, &self.schema, &self.table_name, &self.pk_cols) {
            Ok(stmts) => {
                let body = if stmts.is_empty() {
                    "// No staged CRUD changes.".to_string()
                } else {
                    stmts.iter().map(|s| format!("{s};")).collect::<Vec<_>>().join("\n")
                };
                self.store.update(cx, |st, cx| {
                    st.inspector = InspectorPayload::Message { title: format!("SQL Preview ({} stmts)", stmts.len()), body };
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::InspectUpdated);
            }
            Err(e) => cx.emit(WorkbenchActionEvent::StatusMessage(e)),
        }
    }

    fn save_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.store.read(cx).find_connection(&self.conn_id).cloned() else {
            return;
        };
        let stmts = match self.grid.read(cx).build_dml_statements(profile.engine, &self.schema, &self.table_name, &self.pk_cols) {
            Ok(s) => s,
            Err(e) => {
                cx.emit(WorkbenchActionEvent::StatusMessage(e));
                return;
            }
        };
        if stmts.is_empty() {
            return;
        }
        let hub = self.store.read(cx).hub.clone();
        match hub.execute_batch_dml(&profile, &stmts) {
            Ok(affected) => {
                self.store.update(cx, |st, cx| {
                    st.push_log(format!("Committed {} CRUD statement(s) ({affected} rows affected) on '{}'", stmts.len(), self.table_name));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::StatusMessage(format!("Saved {affected} row change(s)")));
                self.reload(window, cx);
            }
            Err(e) => {
                self.status = format!("Save failed: {e}");
                self.store.update(cx, |st, cx| {
                    st.push_problem(format!("CRUD commit failed on '{}': {e}", self.table_name));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
                cx.emit(WorkbenchActionEvent::StatusMessage(format!("Save failed: {e}")));
                cx.notify();
            }
        }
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
        let (density, radius_px) = {
            let st = self.store.read(cx);
            (st.prefs.density, st.prefs.radius_px)
        };
        let ctrl_sz = control_size(density);
        let ctrl_r = px(control_radius(radius_px));
        let body_bg = cx.theme().tab_active;
        let muted = cx.theme().muted_foreground;
        let filter_sugs = match self.filter_sug_target {
            Some("where") => where_suggestions(&self.where_input.read(cx).value(), &self.grid.read(cx).result, 8),
            Some("order") => order_suggestions(&self.order_input.read(cx).value(), &self.grid.read(cx).result, 8),
            _ => Vec::new(),
        };
        let sug_tgt = self.filter_sug_target;
        let w_in_cb = self.where_input.clone();
        let o_in_cb = self.order_input.clone();

        v_flex()
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .child(
                v_flex().px_3().py_2().gap_1().bg(body_bg)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(Icon::new(LucideIcon::Funnel).small().text_color(muted))
                            .child(div().flex_1().min_w(px(230.)).px_2().rounded(ctrl_r).border_1().border_color(cx.theme().input).bg(cx.theme().background).child(Input::new(&self.where_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                            .child(div().w(px(195.)).min_w(px(150.)).px_2().rounded(ctrl_r).border_1().border_color(cx.theme().input).bg(cx.theme().background).child(Input::new(&self.order_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                            .child(
                                Button::new("tbl-apply")
                                    .icon(LucideIcon::Play)
                                    .label("Apply")
                                    .tooltip("Run WHERE and ORDER BY filter (Enter)")
                                    .primary()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filter_sug_target = None;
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
                                        this.filter_sug_target = None;
                                        this.where_input.update(cx, |i, cx| i.set_value("", window, cx));
                                        this.order_input.update(cx, |i, cx| i.set_value("", window, cx));
                                        this.page = 0;
                                        this.reload(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("tbl-limit")
                                    .label(format!("LIMIT {}", self.limit))
                                    .tooltip("Cycle batch size for scroll-to-load")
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
                    .when(!filter_sugs.is_empty(), |el| {
                        el.child(render_suggestion_list("tbl-flt-sug", &filter_sugs, 0, ctrl_r, cx, move |ins, window, cx| {
                            if sug_tgt == Some("order") {
                                o_in_cb.update(cx, |i, cx| {
                                    let next = replace_trailing_token(&i.value(), &ins);
                                    i.set_value(next, window, cx);
                                });
                            } else {
                                w_in_cb.update(cx, |i, cx| {
                                    let next = replace_trailing_token(&i.value(), &ins);
                                    i.set_value(next, window, cx);
                                });
                            }
                        }))
                    }),
            )
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .bg(body_bg)
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .flex_wrap()
                            .child(Button::new("tbl-mode-grid").icon(LucideIcon::Table2).label("Table").with_size(ctrl_sz).when(!self.json_mode, |b| b.primary()).when(self.json_mode, |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })))
                            .child(Button::new("tbl-mode-json").icon(LucideIcon::Braces).label("JSON").with_size(ctrl_sz).when(self.json_mode, |b| b.primary()).when(!self.json_mode, |b| b.ghost()).on_click(cx.listener(|this, _, window, cx| {
                                this.json_mode = true;
                                if this.json_dirty { this.refresh_json_lazy(window, cx); }
                                cx.notify();
                            })))
                            .child(Button::new("tbl-add-row").icon(LucideIcon::Plus).label("Row").tooltip("Insert blank row").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.grid.update(cx, |g, cx| g.insert_blank_row(cx)))))
                            .child(Button::new("tbl-del-row").icon(LucideIcon::Trash).label("Del").tooltip("Mark selected row(s) for deletion").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.grid.update(cx, |g, cx| g.toggle_delete_selected_rows(cx)))))
                            .child(Button::new("tbl-set-null").label("NULL").tooltip("Set selected cell(s) to NULL").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.grid.update(cx, |g, cx| g.set_selected_cells_null(cx)))))
                            .when(self.dirty_count > 0, |el| {
                                el.child(Button::new("tbl-preview-sql").icon(LucideIcon::CodeXml).label("SQL Diff").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.preview_dml(cx))))
                                    .child(Button::new("tbl-revert").icon(LucideIcon::RotateCcw).label("Revert").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.grid.update(cx, |g, cx| g.revert_all(cx)))))
                                    .child(Button::new("tbl-save-crud").icon(LucideIcon::Save).label(format!("Save ({})", self.dirty_count)).primary().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| this.save_changes(window, cx))))
                            })
                            .child(Button::new("tbl-copy-tsv").icon(LucideIcon::Copy).label("TSV").tooltip("Copy selected cells as TSV").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                let tsv = this.grid.read(cx).copy_selection_tsv();
                                cx.write_to_clipboard(ClipboardItem::new_string(tsv));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied selection as TSV".into()));
                            })))
                            .child(Button::new("tbl-copy-csv").label("CSV").tooltip("Copy rows as CSV").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                let csv = this.grid.read(cx).result.to_delimited(',');
                                cx.write_to_clipboard(ClipboardItem::new_string(csv));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied CSV".into()));
                            })))
                            .child(Button::new("tbl-copy-json").label("JSON").tooltip("Copy rows as JSON").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                let j = this.grid.read(cx).result.to_json_pretty();
                                cx.write_to_clipboard(ClipboardItem::new_string(j));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied JSON".into()));
                            })))
                            .child(Button::new("tbl-copy-sql").label("SQL").tooltip("Copy rows as INSERT SQL").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                let engine = this.store.read(cx).find_connection(&this.conn_id).map(|c| c.engine).unwrap_or(EngineKind::Sqlite);
                                let sql = this.grid.read(cx).result.to_sql_inserts(&this.table_name, engine);
                                cx.write_to_clipboard(ClipboardItem::new_string(sql));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied SQL INSERTs".into()));
                            }))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(ctrl_r)
                                    .bg(cx.theme().list_active)
                                    .border_1()
                                    .border_color(cx.theme().ring.opacity(0.6))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .child(self.selection_label.clone()),
                            )
                            .child(div().text_xs().text_color(muted).child(self.status.clone())),
                    ),
            )
            .child(
                div().flex_1().min_h_0().size_full().child(if self.json_mode {
                    Editor::new(&self.json_editor).size_full().readonly(true).bordered(false).into_any_element()
                } else {
                    self.grid.clone().into_any_element()
                }),
            )
    }
}

// ============================================================================
// 3. SQL Console Panel
// ============================================================================

pub struct SqlConsolePanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    script_id: Option<String>,
    script_name_in: Entity<InputState>,
    script_tags: Vec<String>,
    dirty: bool,
    tag_picker_open: bool,
    sug_open: bool,
    editor: Entity<EditorState>,
    grid: Entity<DataGridView>,
    json_editor: Entity<EditorState>,
    json_mode: bool,
    status: String,
    _subs: Vec<Subscription>,
}

impl SqlConsolePanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_sql = "-- Execute SQL with Cmd/Ctrl+Enter, Save script with Cmd/Ctrl+S\nSELECT o.order_number, g.name AS organization, o.status, o.total_cents, o.currency, o.metadata_json\nFROM orders o\nJOIN organizations g ON g.id = o.org_id\nORDER BY o.total_cents DESC;";
        let script_name_in = cx.new(|cx| InputState::new(window, cx).default_value("Untitled Query").placeholder("Script name"));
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
        let grid = cx.new(|cx| DataGridView::new(QueryResult::empty(""), false, window, cx));
        let sub_grid = cx.subscribe_in(&grid, window, |this, _, ev: &GridEvent, _, cx| {
            if let GridEvent::SelectionChanged { column, value, row_json, .. } = ev.clone() {
                this.store.update(cx, |st, cx| {
                    st.inspector = InspectorPayload::Cell { column, value, row_json };
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::InspectUpdated);
            }
        });
        let sub_ed = cx.subscribe_in(&editor, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.dirty = true;
                this.sug_open = true;
                cx.notify();
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            store,
            script_id: None,
            script_name_in,
            script_tags: Vec::new(),
            dirty: false,
            tag_picker_open: false,
            sug_open: false,
            editor,
            grid,
            json_editor,
            json_mode: false,
            status: "Ready".to_string(),
            _subs: vec![sub_grid, sub_ed],
        }
    }

    pub fn load_script(&mut self, script_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.store.read(cx).workspaces.sql.scripts.iter().find(|s| s.id == script_id).cloned();
        if let Some(s) = found {
            self.script_id = Some(s.id);
            self.script_tags = s.tags;
            self.script_name_in.update(cx, |i, cx| i.set_value(s.name, window, cx));
            self.editor.update(cx, |ed, cx| ed.set_value(s.sql, window, cx));
            self.dirty = false;
            self.sug_open = false;
            self.status = "Loaded script".into();
            cx.notify();
        }
    }

    pub fn save_script(&mut self, cx: &mut Context<Self>) {
        let name = self.script_name_in.read(cx).value().trim().to_string();
        let sql = self.editor.read(cx).value().to_string();
        let id = self.script_id.clone().unwrap_or_else(|| format!("sql-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        let conn_id = self.store.read(cx).active_connection_id.clone();
        let script = SqlScript {
            id: id.clone(),
            name: if name.is_empty() { "Untitled Query".into() } else { name },
            folder: "Saved".into(),
            conn_id,
            sql,
            tags: self.script_tags.clone(),
            updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        };
        self.script_id = Some(id.clone());
        self.dirty = false;
        self.store.update(cx, |st, _| {
            if let Some(ex) = st.workspaces.sql.scripts.iter_mut().find(|s| s.id == id) {
                let prev_folder = ex.folder.clone();
                *ex = script;
                ex.folder = prev_folder;
            } else {
                st.workspaces.sql.scripts.insert(0, script);
            }
            st.workspaces.active_sql_script_id = Some(id);
            st.workspaces.save_sql();
        });
        self.status = "Saved".into();
        cx.emit(WorkbenchActionEvent::SqlScriptsChanged);
        cx.emit(WorkbenchActionEvent::StatusMessage("Saved SQL script".into()));
        cx.notify();
    }

    fn export_sql(&mut self, cx: &mut Context<Self>) {
        let raw_name = self.script_name_in.read(cx).value().to_string();
        let safe: String = raw_name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        let dir = data_dir().join("exports");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}.sql", if safe.trim_matches('_').is_empty() { "query" } else { safe.trim_matches('_') }));
        let sql = self.editor.read(cx).value().to_string();
        match std::fs::write(&path, sql) {
            Ok(()) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                cx.emit(WorkbenchActionEvent::StatusMessage(format!("Exported {}", path.display())));
            }
            Err(e) => cx.emit(WorkbenchActionEvent::StatusMessage(format!("Export failed: {e}"))),
        }
    }

    pub fn run_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sug_open = false;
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
                self.grid.update(cx, |g, cx| g.set_result(data, false, 0, cx));
                if self.json_mode {
                    self.json_editor.update(cx, |ed, cx| ed.set_value(json_pretty, window, cx));
                }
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
        tab_title_with_icon(LucideIcon::CodeXml, if self.dirty { "SQL Console •" } else { "SQL Console" })
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for SqlConsolePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active_name, density, radius_px, schema, all_tags) = {
            let st = self.store.read(cx);
            let sch = st.active_connection_id.as_ref().and_then(|cid| st.schema_cache.get(cid).cloned());
            (
                st.active_connection().map(|c| c.name.clone()).unwrap_or_else(|| "None".into()),
                st.prefs.density,
                st.prefs.radius_px,
                sch,
                st.workspaces.tags.tags.clone(),
            )
        };
        let has_result = !self.grid.read(cx).result.columns.is_empty();
        let ctrl_sz = control_size(density);
        let ctrl_r = px(control_radius(radius_px));
        let body_bg = cx.theme().tab_active;
        let muted = cx.theme().muted_foreground;
        let sql_text = self.editor.read(cx).value().to_string();
        let sugs = if self.sug_open {
            sql_suggestions(&sql_text, schema.as_ref(), 8)
        } else {
            Vec::new()
        };
        let ed_cb = self.editor.clone();

        v_flex()
            .id("sql-console-root")
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let m = ev.keystroke.modifiers;
                if (m.platform || m.control) && ev.keystroke.key == "enter" {
                    this.run_sql(window, cx);
                    cx.stop_propagation();
                } else if (m.platform || m.control) && ev.keystroke.key == "s" {
                    this.save_script(cx);
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" && this.sug_open {
                    this.sug_open = false;
                    cx.notify();
                }
            }))
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .bg(body_bg)
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .flex_wrap()
                            .child(Button::new("sql-run").icon(LucideIcon::Play).label("Run").tooltip("Execute SQL (Cmd/Ctrl+Enter)").primary().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| this.run_sql(window, cx))))
                            .child(div().w(px(170.)).px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input.opacity(0.6)).child(Input::new(&self.script_name_in).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                            .child(Button::new("sql-save").icon(LucideIcon::Save).label(if self.dirty { "Save •" } else { "Save" }).tooltip("Save SQL script (Cmd/Ctrl+S)").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.save_script(cx))))
                            .child(Button::new("sql-tag-btn").icon(LucideIcon::Tag).tooltip("Tag script").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| { this.tag_picker_open = !this.tag_picker_open; cx.notify(); })))
                            .child(Button::new("sql-export").icon(LucideIcon::Download).label(".sql").tooltip("Export SQL script file").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| this.export_sql(cx))))
                            .child(Button::new("sql-sug-btn").icon(LucideIcon::Sparkles).tooltip("Toggle SQL suggestions").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| { this.sug_open = !this.sug_open; cx.notify(); })))
                            .child(Button::new("sql-mode-tbl").label("Table").with_size(ctrl_sz).when(!self.json_mode, |b| b.primary()).when(self.json_mode, |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.json_mode = false; cx.notify(); })))
                            .child(Button::new("sql-mode-json").label("JSON").with_size(ctrl_sz).when(self.json_mode, |b| b.primary()).when(!self.json_mode, |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.json_mode = true; cx.notify(); })))
                            .child(Button::new("sql-copy-csv").icon(LucideIcon::Copy).label("TSV").tooltip("Copy selected cells as TSV").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                let tsv = this.grid.read(cx).copy_selection_tsv();
                                cx.write_to_clipboard(ClipboardItem::new_string(tsv));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied selection as TSV".into()));
                            }))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .children(self.script_tags.iter().filter_map(|tid| all_tags.iter().find(|t| &t.id == tid)).map(|t| {
                                let c = parse_hex_color(&t.color).unwrap_or(muted);
                                div().px_1p5().py_0p5().rounded(ctrl_r).bg(c.opacity(0.18)).border_1().border_color(c.opacity(0.5)).text_xs().text_color(c).child(t.name.clone())
                            }))
                            .child(div().text_xs().text_color(muted).child(format!("Target: {active_name}")))
                            .child(div().text_xs().text_color(muted).child(self.status.clone())),
                    ),
            )
            .when(self.tag_picker_open, |el| {
                el.child(h_flex().px_3().pb_1p5().gap_1p5().flex_wrap().children(all_tags.into_iter().map(|t| {
                    let tid = t.id.clone();
                    let active = self.script_tags.contains(&tid);
                    let c = parse_hex_color(&t.color).unwrap_or(muted);
                    div().id(SharedString::from(format!("sql-tp-{tid}"))).px_2().py_0p5().rounded(ctrl_r).cursor_pointer()
                        .bg(c.opacity(if active { 0.32 } else { 0.12 })).border_1().border_color(c.opacity(if active { 0.9 } else { 0.35 }))
                        .text_xs().text_color(c)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(pos) = this.script_tags.iter().position(|x| x == &tid) { this.script_tags.remove(pos); }
                            else { this.script_tags.push(tid.clone()); }
                            if let Some(sid) = this.script_id.clone() {
                                this.store.update(cx, |st, _| st.workspaces.toggle_script_tag(&sid, &tid));
                                cx.emit(WorkbenchActionEvent::SqlScriptsChanged);
                            }
                            cx.notify();
                        }))
                        .child(format!("{} {}", if active { "✓" } else { "+" }, t.name))
                })))
            })
            .when(!sugs.is_empty(), |el| {
                el.child(
                    div().px_3().pb_1().child(render_suggestion_list("sql-sug", &sugs, 0, ctrl_r, cx, move |ins, window, cx| {
                        ed_cb.update(cx, |ed, cx| {
                            let next = replace_trailing_token(&ed.value(), &ins);
                            ed.set_value(next, window, cx);
                        });
                    })),
                )
            })
            .child(
                div().flex_1().min_h_0().size_full().child(
                    v_resizable("sql-split")
                        .with_handle_appearance(std::rc::Rc::new(|handle, _, cx| {
                            let active = !matches!(handle.state(), gpui_kit::base::ResizeHandleState::Idle);
                            Some(div().flex_none().w_full().h(px(6.)).mt(px(-3.)).mb(px(-3.)).cursor_row_resize().flex().items_center().child(div().w_full().h(px(if active { 2.0 } else { 0.0 })).bg(cx.theme().ring)).into_any_element())
                        }))
                        .child(
                            resizable_panel()
                                .size(px(220.))
                                .size_range(px(90.)..px(600.))
                                .child(div().size_full().child(Editor::new(&self.editor).size_full().bordered(false))),
                        )
                        .child(
                            resizable_panel().child(div().size_full().child(if !has_result && !self.json_mode {
                                v_flex()
                                    .size_full()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .p_6()
                                    .child(Icon::new(LucideIcon::Play).small().text_color(muted))
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(cx.theme().foreground).child("No query results yet"))
                                    .child(div().text_xs().text_color(muted).child("Press Cmd/Ctrl+Enter to run, Cmd/Ctrl+S to save script."))
                                    .into_any_element()
                            } else if self.json_mode {
                                Editor::new(&self.json_editor).size_full().readonly(true).bordered(false).into_any_element()
                            } else {
                                self.grid.clone().into_any_element()
                            })),
                        ),
                ),
            )
    }
}

// ============================================================================
// 4. Inspector Panel (Secondary Side Bar — selectable cell & JSON viewer)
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
        let is_empty = matches!(self.store.read(cx).inspector, InspectorPayload::Message { .. });
        let _border = cx.theme().border;
        let muted = cx.theme().muted_foreground;

        v_flex()
            .size_full()
            .bg(cx.theme().tab_active)
            .overflow_hidden()
            .when(!is_empty, |el| {
                el.child(
                    h_flex()
                        .h(px(28.))
                        .px_3()
                        .bg(cx.theme().tab_active)
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).truncate().child(self.heading.clone()))
                        .child(
                            Button::new("ins-copy")
                                .icon(LucideIcon::Copy)
                                .tooltip("Copy inspected content")
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(this.editor.read(cx).value().to_string()));
                                })),
                        ),
                )
            })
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
            })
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
        let _border = cx.theme().border;
        v_flex()
            .size_full()
            .bg(cx.theme().tab_active)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_active)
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
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false)))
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
        let _border = cx.theme().border;
        v_flex()
            .size_full()
            .bg(cx.theme().tab_active)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_active)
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
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false)))
    }
}

// ============================================================================
// 7. MCP Server Panel
// ============================================================================

pub struct McpPanel {
    focus_handle: FocusHandle,
    _store: Entity<WorkbenchStore>,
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
        Self { focus_handle: cx.focus_handle(), _store: store, focus_slot, editor }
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
        let _ = self.focus_slot;
        let _border = cx.theme().border;
        v_flex()
            .size_full()
            .bg(cx.theme().tab_active)
            .overflow_hidden()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .bg(cx.theme().tab_active)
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
            .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.editor).size_full().readonly(true).bordered(false)))
    }
}
