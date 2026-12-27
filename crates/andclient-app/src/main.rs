//! andclient — original native cross-platform database, API, and infrastructure workbench.

mod panels;
mod state;
mod table_view;

use andclient_core::{ConnProfile, EngineKind, process_rss_mb};
use gpui_kit::assets::{AllAssets, IconName as LucideIcon};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{
    ClosePanel, DockArea, DockLayout, DockPlacement, DockSkin, ToggleZoom, panel_handle,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Root, Sizable as _, Theme, ThemeMode, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use panels::{
    ApiClientPanel, ExplorerPanel, InspectorPanel, MarketplacePanel, McpPanel, OutputPanel,
    SettingsPanel, SqlConsolePanel, TableBrowserPanel, WelcomePanel, WorkbenchActionEvent,
};
use state::WorkbenchStore;
use std::rc::Rc;

actions!(andclient, [OpenPalette, OpenNewConnection, ToggleLeftDock, ToggleBottomDock, ToggleRightDock, ToggleThemeMode]);

struct WorkbenchShell {
    store: Entity<WorkbenchStore>,
    dock_area: Entity<DockArea>,
    _skin: Rc<DockSkin>,
    inspector_panel: Entity<InspectorPanel>,
    output_panel: Entity<OutputPanel>,
    active_rail: &'static str,
    // Dock visibility flags
    left_open: bool,
    bottom_open: bool,
    right_open: bool,
    // Command Palette overlay
    palette_open: bool,
    palette_input: Entity<InputState>,
    palette_query: String,
    // New Connection modal overlay
    conn_modal_open: bool,
    conn_engine: EngineKind,
    conn_name_in: Entity<InputState>,
    conn_host_in: Entity<InputState>,
    conn_port_in: Entity<InputState>,
    conn_db_in: Entity<InputState>,
    conn_user_in: Entity<InputState>,
    conn_pass_in: Entity<InputState>,
    conn_file_in: Entity<InputState>,
    conn_url_in: Entity<InputState>,
    conn_tls: bool,
    conn_read_only: bool,
    conn_modal_msg: String,
    toast_msg: String,
    _subs: Vec<Subscription>,
}

impl WorkbenchShell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = cx.new(|_| WorkbenchStore::load());
        let initial_dark = store.read(cx).prefs.dark_mode;
        Theme::change(if initial_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
        let initial_radius = store.read(cx).prefs.radius_px;
        Theme::global_mut(cx).radius = px(initial_radius);

        let (dock_area, skin) = DockSkin::dock_area("andclient-main-dock", Some(1), window, cx);
        let explorer = cx.new(|cx| ExplorerPanel::new(store.clone(), window, cx));
        let inspector_panel = cx.new(|cx| InspectorPanel::new(store.clone(), window, cx));
        let output_panel = cx.new(|cx| OutputPanel::new(store.clone(), window, cx));
        let mcp_panel = cx.new(|cx| McpPanel::new(window, cx));
        let welcome = cx.new(|cx| WelcomePanel::new(store.clone(), cx));
        let sql_console = cx.new(|cx| SqlConsolePanel::new(store.clone(), window, cx));

        // Open the first table of the auto-created SQLite workspace DB immediately so it looks alive on frame 1!
        let first_table_panel = {
            let st = store.read(cx);
            st.active_connection_id.clone().and_then(|cid| {
                st.tables_cache.get(&cid).and_then(|tables| {
                    tables.iter().find(|t| t.name == "orders").or_else(|| tables.first()).map(|t| {
                        (cid, t.schema.clone(), t.name.clone())
                    })
                })
            })
        }
        .map(|(cid, schema, name)| {
            cx.new(|cx| TableBrowserPanel::new(store.clone(), cid, schema, name, window, cx))
        });

        let mut center_tabs = DockLayout::tabs();
        if let Some(ref tbl) = first_table_panel {
            center_tabs = center_tabs.panel_view(panel_handle(tbl.clone()), cx);
        }
        center_tabs = center_tabs
            .panel_view(panel_handle(sql_console.clone()), cx)
            .panel_view(panel_handle(welcome.clone()), cx);

        let left_layout = DockLayout::tabs().panel_view(panel_handle(explorer.clone()), cx);
        let bottom_layout = DockLayout::tabs()
            .panel_view(panel_handle(output_panel.clone()), cx)
            .panel_view(panel_handle(mcp_panel), cx);
        let right_layout = DockLayout::tabs().panel_view(panel_handle(inspector_panel.clone()), cx);

        dock_area.update(cx, |dock, cx| {
            dock.set_center(center_tabs, window, cx);
            dock.set_dock(DockPlacement::Left, left_layout, window, cx);
            dock.set_dock_size(DockPlacement::Left, px(260.), window, cx);
            dock.set_dock(DockPlacement::Bottom, bottom_layout, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, px(175.), window, cx);
            dock.set_dock(DockPlacement::Right, right_layout, window, cx);
            dock.set_dock_size(DockPlacement::Right, px(300.), window, cx);
            for pl in [DockPlacement::Left, DockPlacement::Bottom, DockPlacement::Right] {
                dock.set_dock_collapsible(pl, true, window, cx);
            }
        });

        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command (e.g. connect, sql, theme, settings)..."));
        let conn_name_in = cx.new(|cx| InputState::new(window, cx).placeholder("My Connection"));
        let conn_host_in = cx.new(|cx| InputState::new(window, cx).default_value("127.0.0.1"));
        let conn_port_in = cx.new(|cx| InputState::new(window, cx).default_value("5432"));
        let conn_db_in = cx.new(|cx| InputState::new(window, cx).default_value("postgres"));
        let conn_user_in = cx.new(|cx| InputState::new(window, cx).default_value("postgres"));
        let conn_pass_in = cx.new(|cx| InputState::new(window, cx).placeholder("password").masked(true));
        let conn_file_in = cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/database.db"));
        let conn_url_in = cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1:8123"));

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&palette_input, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.palette_query = s.read(cx).value().to_string();
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&explorer, window, Self::on_panel_event));
        subs.push(cx.subscribe_in(&welcome, window, Self::on_panel_event));
        subs.push(cx.subscribe_in(&sql_console, window, Self::on_panel_event));
        if let Some(tbl) = first_table_panel {
            subs.push(cx.subscribe_in(&tbl, window, Self::on_panel_event));
        }

        Self {
            store,
            dock_area,
            _skin: skin,
            inspector_panel,
            output_panel,
            active_rail: "explorer",
            left_open: true,
            bottom_open: true,
            right_open: true,
            palette_open: false,
            palette_input,
            palette_query: String::new(),
            conn_modal_open: false,
            conn_engine: EngineKind::Postgres,
            conn_name_in,
            conn_host_in,
            conn_port_in,
            conn_db_in,
            conn_user_in,
            conn_pass_in,
            conn_file_in,
            conn_url_in,
            conn_tls: false,
            conn_read_only: false,
            conn_modal_msg: String::new(),
            toast_msg: "Ready".to_string(),
            _subs: subs,
        }
    }

    fn on_panel_event<T: 'static>(
        &mut self,
        _: &Entity<T>,
        event: &WorkbenchActionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            WorkbenchActionEvent::OpenTable { conn_id, schema, table } => {
                self.open_table_tab(conn_id, schema, table, window, cx);
            }
            WorkbenchActionEvent::OpenSqlConsole => self.open_sql_tab(window, cx),
            WorkbenchActionEvent::OpenNewConnection => {
                self.conn_modal_open = true;
                self.conn_modal_msg.clear();
                cx.notify();
            }
            WorkbenchActionEvent::OpenApiClient => self.open_api_tab(window, cx),
            WorkbenchActionEvent::OpenMarketplace => self.open_marketplace_tab(window, cx),
            WorkbenchActionEvent::OpenSettings => self.open_settings_tab(window, cx),
            WorkbenchActionEvent::CreateSampleSqlite => {
                let res = self.store.update(cx, |st, cx| {
                    let r = st.create_and_select_sample_sqlite();
                    cx.notify();
                    r
                });
                match res {
                    Ok(p) => {
                        self.toast_msg = format!("Created {}", p.name);
                        self.open_table_tab(p.id, "main".into(), "orders".into(), window, cx);
                    }
                    Err(e) => self.toast_msg = format!("Error: {e}"),
                }
                self.output_panel.update(cx, |o, cx| o.sync_from_store(window, cx));
                cx.notify();
            }
            WorkbenchActionEvent::InspectUpdated => {
                self.inspector_panel.update(cx, |ins, cx| ins.sync_from_store(window, cx));
            }
            WorkbenchActionEvent::LogsUpdated => {
                self.output_panel.update(cx, |o, cx| o.sync_from_store(window, cx));
            }
            WorkbenchActionEvent::PreferencesChanged => {
                let prefs = self.store.read(cx).prefs.clone();
                Theme::change(if prefs.dark_mode { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
                Theme::global_mut(cx).radius = px(prefs.radius_px);
                cx.refresh_windows();
            }
            WorkbenchActionEvent::StatusMessage(msg) => {
                self.toast_msg = msg;
                cx.notify();
            }
        }
    }

    fn open_table_tab(&mut self, conn_id: String, schema: String, table: String, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| TableBrowserPanel::new(self.store.clone(), conn_id, schema, table.clone(), window, cx));
        let sub = cx.subscribe_in(&panel, window, Self::on_panel_event);
        self._subs.push(sub);
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel(panel, DockPlacement::Center, None, window, cx);
        });
        self.toast_msg = format!("Opened table {table}");
        cx.notify();
    }

    fn open_sql_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| SqlConsolePanel::new(self.store.clone(), window, cx));
        let sub = cx.subscribe_in(&panel, window, Self::on_panel_event);
        self._subs.push(sub);
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel(panel, DockPlacement::Center, None, window, cx);
        });
        self.active_rail = "sql";
        cx.notify();
    }

    fn open_api_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| ApiClientPanel::new(self.store.clone(), window, cx));
        let sub = cx.subscribe_in(&panel, window, Self::on_panel_event);
        self._subs.push(sub);
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel(panel, DockPlacement::Center, None, window, cx);
        });
        self.active_rail = "api";
        cx.notify();
    }

    fn open_marketplace_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| MarketplacePanel::new(self.store.clone(), window, cx));
        let sub = cx.subscribe_in(&panel, window, Self::on_panel_event);
        self._subs.push(sub);
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel(panel, DockPlacement::Center, None, window, cx);
        });
        self.active_rail = "marketplace";
        cx.notify();
    }

    fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| SettingsPanel::new(self.store.clone(), cx));
        let sub = cx.subscribe_in(&panel, window, Self::on_panel_event);
        self._subs.push(sub);
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel(panel, DockPlacement::Center, None, window, cx);
        });
        self.active_rail = "settings";
        cx.notify();
    }

    fn toggle_dock(&mut self, placement: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |dock, cx| {
            dock.toggle_dock(placement, window, cx);
        });
        match placement {
            DockPlacement::Left => self.left_open = !self.left_open,
            DockPlacement::Bottom => self.bottom_open = !self.bottom_open,
            DockPlacement::Right => self.right_open = !self.right_open,
            _ => {}
        }
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = self.store.update(cx, |st, cx| {
            st.prefs.dark_mode = !st.prefs.dark_mode;
            st.save_prefs();
            cx.notify();
            st.prefs.dark_mode
        });
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
        cx.refresh_windows();
    }

    fn build_profile_from_modal(&self, cx: &App) -> ConnProfile {
        let name = self.conn_name_in.read(cx).value().trim().to_string();
        let display_name = if name.is_empty() { format!("{} Connection", self.conn_engine.label()) } else { name };
        let port = self.conn_port_in.read(cx).value().trim().parse::<u16>().ok().or_else(|| self.conn_engine.default_port());
        ConnProfile {
            id: format!("c_{}", uuid::Uuid::new_v4().simple()),
            name: display_name,
            engine: self.conn_engine,
            host: self.conn_host_in.read(cx).value().trim().to_string(),
            port,
            database: self.conn_db_in.read(cx).value().trim().to_string(),
            username: self.conn_user_in.read(cx).value().trim().to_string(),
            password: self.conn_pass_in.read(cx).value().to_string(),
            file_path: self.conn_file_in.read(cx).value().trim().to_string(),
            url: self.conn_url_in.read(cx).value().trim().to_string(),
            use_tls: self.conn_tls,
            read_only: self.conn_read_only,
        }
    }

    fn run_palette_command(&mut self, cmd_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.palette_open = false;
        match cmd_id {
            "new_conn" => { self.conn_modal_open = true; self.conn_modal_msg.clear(); }
            "sample_db" => {
                if let Ok(p) = self.store.update(cx, |st, cx| { let r = st.create_and_select_sample_sqlite(); cx.notify(); r }) {
                    self.open_table_tab(p.id, "main".into(), "orders".into(), window, cx);
                }
            }
            "sql" => self.open_sql_tab(window, cx),
            "api" => self.open_api_tab(window, cx),
            "marketplace" => self.open_marketplace_tab(window, cx),
            "settings" => self.open_settings_tab(window, cx),
            "theme" => self.toggle_theme(window, cx),
            "left" => self.toggle_dock(DockPlacement::Left, window, cx),
            "bottom" => self.toggle_dock(DockPlacement::Bottom, window, cx),
            "right" => self.toggle_dock(DockPlacement::Right, window, cx),
            _ => {}
        }
        cx.notify();
    }

    fn render_activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: &[(&'static str, LucideIcon, &'static str)] = &[
            ("explorer", LucideIcon::Database, "Explorer (Connections & Schema)"),
            ("sql", LucideIcon::CodeXml, "New SQL Console"),
            ("api", LucideIcon::Globe, "API Client"),
            ("marketplace", LucideIcon::Store, "Marketplace"),
            ("mcp", LucideIcon::Bot, "Toggle MCP / Output"),
            ("settings", LucideIcon::Settings, "Settings & Appearance"),
        ];
        let border = cx.theme().border;
        let bg = cx.theme().sidebar;
        let accent = cx.theme().primary;

        v_flex()
            .w(px(46.))
            .h_full()
            .bg(bg)
            .border_r_1()
            .border_color(border)
            .py_2()
            .items_center()
            .justify_between()
            .child(
                v_flex()
                    .gap_1p5()
                    .items_center()
                    .children(items.iter().map(|(id, icon, tip)| {
                        let active = self.active_rail == *id;
                        let key = *id;
                        h_flex()
                            .relative()
                            .items_center()
                            .when(active, |el| {
                                el.child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(2.)).bg(accent).rounded_r_sm())
                            })
                            .child(
                                Button::new(SharedString::from(format!("rail-{key}")))
                                    .icon(icon.clone())
                                    .tooltip(*tip)
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.active_rail = key;
                                        match key {
                                            "explorer" => this.toggle_dock(DockPlacement::Left, window, cx),
                                            "sql" => this.open_sql_tab(window, cx),
                                            "api" => this.open_api_tab(window, cx),
                                            "marketplace" => this.open_marketplace_tab(window, cx),
                                            "mcp" => this.toggle_dock(DockPlacement::Bottom, window, cx),
                                            "settings" => this.open_settings_tab(window, cx),
                                            _ => {}
                                        }
                                    })),
                            )
                    })),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("rail-add")
                            .icon(LucideIcon::Plus)
                            .tooltip("New Connection")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.conn_modal_open = true;
                                this.conn_modal_msg.clear();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("rail-theme")
                            .icon(if self.store.read(cx).prefs.dark_mode { LucideIcon::Sun } else { LucideIcon::Moon })
                            .tooltip("Toggle Dark / Light theme")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
                    ),
            )
    }

    fn render_palette_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.palette_query.trim().to_ascii_lowercase();
        let all = [
            ("new_conn", "Connection: New Connection", LucideIcon::Plus),
            ("sample_db", "Connection: Create Sample SQLite Database", LucideIcon::Database),
            ("sql", "Editor: Open SQL Console", LucideIcon::CodeXml),
            ("api", "Network: Open API Client", LucideIcon::Globe),
            ("marketplace", "Extensions: Browse Marketplace", LucideIcon::Store),
            ("settings", "Preferences: Open Settings & Theme Studio", LucideIcon::Settings),
            ("theme", "Appearance: Toggle Dark / Light Mode", LucideIcon::Moon),
            ("left", "View: Toggle Left Explorer Dock", LucideIcon::PanelLeft),
            ("bottom", "View: Toggle Bottom Output / MCP Dock", LucideIcon::PanelBottom),
            ("right", "View: Toggle Right Inspector Dock", LucideIcon::PanelRight),
        ];
        let hits: Vec<_> = all.into_iter().filter(|(_, label, _)| q.is_empty() || label.to_ascii_lowercase().contains(&q)).collect();

        div()
            .id("palette-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.45))
            .flex()
            .justify_center()
            .pt(px(64.))
            .on_click(cx.listener(|this, _, _, cx| { this.palette_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .w(px(540.))
                    .max_h(px(400.))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_lg()
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().p_2().border_b_1().border_color(cx.theme().border).child(Input::new(&self.palette_input).small()))
                    .child(
                        v_flex()
                            .p_1()
                            .gap_0p5()
                            .children(hits.into_iter().map(|(id, label, icon)| {
                                h_flex()
                                    .id(SharedString::from(format!("pal-{id}")))
                                    .px_3()
                                    .py_2()
                                    .gap_2()
                                    .rounded_md()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_active))
                                    .on_click(cx.listener(move |this, _, window, cx| this.run_palette_command(id, window, cx)))
                                    .child(Icon::new(icon).small().text_color(cx.theme().muted_foreground))
                                    .child(div().text_sm().text_color(cx.theme().foreground).child(label))
                            })),
                    ),
            )
    }

    fn render_connection_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let eng = self.conn_engine;
        let is_sqlite = eng == EngineKind::Sqlite;
        let is_url = matches!(eng, EngineKind::Clickhouse | EngineKind::HttpApi);

        div()
            .id("conn-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.5))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.conn_modal_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .w(px(560.))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_lg()
                    .shadow_lg()
                    .p_5()
                    .gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child("New Connection"))
                            .child(Button::new("cm-close").icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(|this, _, _, cx| { this.conn_modal_open = false; cx.notify(); }))),
                    )
                    .child(
                        h_flex().gap_1p5().flex_wrap().children(
                            [EngineKind::Postgres, EngineKind::Mysql, EngineKind::Sqlite, EngineKind::Redis, EngineKind::Valkey, EngineKind::Clickhouse, EngineKind::HttpApi]
                                .into_iter()
                                .map(|kind| {
                                    Button::new(SharedString::from(format!("cm-eng-{}", kind.label())))
                                        .label(kind.label())
                                        .xsmall()
                                        .when(self.conn_engine == kind, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.conn_engine = kind;
                                            if let Some(port) = kind.default_port() {
                                                this.conn_port_in.update(cx, |i, cx| i.set_value(port.to_string(), window, cx));
                                            }
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Display Name")).child(Input::new(&self.conn_name_in).small()))
                    .when(is_sqlite, |el| {
                        el.child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("SQLite File Path")).child(Input::new(&self.conn_file_in).small()))
                    })
                    .when(is_url, |el| {
                        el.child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Endpoint URL")).child(Input::new(&self.conn_url_in).small()))
                    })
                    .when(!is_sqlite && !is_url, |el| {
                        el.child(
                            h_flex().gap_2()
                                .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Host")).child(Input::new(&self.conn_host_in).small()))
                                .child(v_flex().w(px(110.)).gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Port")).child(Input::new(&self.conn_port_in).small())),
                        )
                        .child(
                            h_flex().gap_2()
                                .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Database")).child(Input::new(&self.conn_db_in).small()))
                                .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Username")).child(Input::new(&self.conn_user_in).small())),
                        )
                        .child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Password")).child(Input::new(&self.conn_pass_in).small()))
                    })
                    .child(
                        h_flex().gap_4()
                            .child(Switch::new("cm-tls").checked(self.conn_tls).label("TLS").on_click(cx.listener(|this, c, _, cx| { this.conn_tls = *c; cx.notify(); })))
                            .child(Switch::new("cm-ro").checked(self.conn_read_only).label("Read-only guardrail").on_click(cx.listener(|this, c, _, cx| { this.conn_read_only = *c; cx.notify(); }))),
                    )
                    .when(!self.conn_modal_msg.is_empty(), |el| {
                        el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(self.conn_modal_msg.clone()))
                    })
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(
                                Button::new("cm-test").label("Test Connection").small().on_click(cx.listener(|this, _, _, cx| {
                                    let profile = this.build_profile_from_modal(cx);
                                    let hub = this.store.read(cx).hub.clone();
                                    this.conn_modal_msg = match hub.ping(&profile) {
                                        Ok(ms) => format!("Connected successfully in {ms} ms"),
                                        Err(e) => format!("Connection failed: {e}"),
                                    };
                                    cx.notify();
                                })),
                            )
                            .child(
                                Button::new("cm-save").label("Save Connection").primary().small().on_click(cx.listener(|this, _, window, cx| {
                                    let profile = this.build_profile_from_modal(cx);
                                    let pid = profile.id.clone();
                                    this.store.update(cx, |st, cx| {
                                        st.connections.push(profile);
                                        st.active_connection_id = Some(pid.clone());
                                        st.save_connections();
                                        let _ = st.refresh_tables(&pid);
                                        cx.notify();
                                    });
                                    this.output_panel.update(cx, |o, cx| o.sync_from_store(window, cx));
                                    this.conn_modal_open = false;
                                    this.toast_msg = "Saved connection".to_string();
                                    cx.notify();
                                })),
                            ),
                    ),
            )
    }
}

impl Render for WorkbenchShell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (active_label, engine_label, keymap_label, rss_mb) = {
            let st = self.store.read(cx);
            let conn = st.active_connection();
            (
                conn.map(|c| c.name.clone()).unwrap_or_else(|| "No Connection".to_string()),
                conn.map(|c| c.engine.label().to_string()).unwrap_or_else(|| "—".to_string()),
                st.prefs.keymap.label(),
                process_rss_mb(),
            )
        };
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let ok_col = cx.theme().success;
        let danger_col = cx.theme().danger;
        let rss_col = if rss_mb <= 200.0 { ok_col } else { danger_col };

        v_flex()
            .size_full()
            .relative()
            .bg(cx.theme().background)
            .on_action(cx.listener(|this, _: &OpenPalette, _, cx| { this.palette_open = !this.palette_open; cx.notify(); }))
            .on_action(cx.listener(|this, _: &OpenNewConnection, _, cx| { this.conn_modal_open = true; cx.notify(); }))
            .on_action(cx.listener(|this, _: &ToggleLeftDock, window, cx| this.toggle_dock(DockPlacement::Left, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleBottomDock, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRightDock, window, cx| this.toggle_dock(DockPlacement::Right, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleThemeMode, window, cx| this.toggle_theme(window, cx)))
            .child(
                TitleBar::new()
                    .child(
                        h_flex()
                            .flex_1()
                            .items_center()
                            .justify_between()
                            .pr_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Icon::new(LucideIcon::Database).small().text_color(cx.theme().primary))
                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("andclient"))
                                    .child(div().text_xs().text_color(muted).child(format!("— {active_label}"))),
                            )
                            .child(
                                Button::new("tb-palette")
                                    .icon(LucideIcon::Search)
                                    .label("Search commands...  Cmd/Ctrl+P")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, _, cx| { this.palette_open = true; cx.notify(); })),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(Button::new("tb-left").icon(LucideIcon::PanelLeft).tooltip("Toggle Left Dock").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Left, window, cx))))
                                    .child(Button::new("tb-bottom").icon(LucideIcon::PanelBottom).tooltip("Toggle Bottom Dock").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx))))
                                    .child(Button::new("tb-right").icon(LucideIcon::PanelRight).tooltip("Toggle Right Dock").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Right, window, cx))))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(border)
                                            .text_xs()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_color(rss_col)
                                            .child(format!("{rss_mb:.1} MB")),
                                    ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_activity_bar(cx))
                    .child(div().flex_1().min_w_0().h_full().child(self.dock_area.clone())),
            )
            .child(
                StatusBar::new()
                    .left(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(div().size(px(8.)).rounded_full().bg(ok_col))
                                    .child(div().text_xs().child(format!("{active_label} ({engine_label})"))),
                            )
                            .child(div().text_xs().text_color(muted).child(self.toast_msg.clone())),
                    )
                    .right(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(div().text_xs().text_color(muted).child(format!("Keymap: {keymap_label}")))
                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(rss_col).child(format!("RSS {rss_mb:.1}/200 MB")))
                            .child(div().text_xs().text_color(muted).child(format!("v{}", env!("CARGO_PKG_VERSION")))),
                    ),
            )
            .when(self.palette_open, |el| el.child(self.render_palette_overlay(cx)))
            .when(self.conn_modal_open, |el| el.child(self.render_connection_modal(cx)))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp") && args.get(2).map(String::as_str) == Some("serve") {
        if let Err(e) = andclient_mcp::serve_stdio() {
            eprintln!("MCP server error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--headless-check") {
        let store = WorkbenchStore::load();
        let rss = process_rss_mb();
        let tables_total: usize = store.tables_cache.values().map(Vec::len).sum();
        println!(
            "{}",
            serde_json::json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "connections": store.connections.len(),
                "tables": tables_total,
                "rss_mb": (rss * 100.0).round() / 100.0,
                "within_200mb_budget": rss <= 200.0
            })
        );
        return;
    }

    let app = gpui_kit::application().with_assets(AllAssets);
    app.run(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-p", OpenPalette, None),
            KeyBinding::new("cmd-shift-p", OpenPalette, None),
            KeyBinding::new("ctrl-p", OpenPalette, None),
            KeyBinding::new("ctrl-shift-p", OpenPalette, None),
            KeyBinding::new("cmd-shift-n", OpenNewConnection, None),
            KeyBinding::new("cmd-b", ToggleLeftDock, None),
            KeyBinding::new("ctrl-b", ToggleLeftDock, None),
            KeyBinding::new("cmd-j", ToggleBottomDock, None),
            KeyBinding::new("ctrl-j", ToggleBottomDock, None),
            KeyBinding::new("cmd-shift-b", ToggleRightDock, None),
            KeyBinding::new("shift-escape", ToggleZoom, None),
            KeyBinding::new("ctrl-w", ClosePanel, None),
        ]);

        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1360.), px(860.)), cx)),
            window_min_size: Some(size(px(820.), px(520.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            let shell = cx.new(|cx| WorkbenchShell::new(window, cx));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
