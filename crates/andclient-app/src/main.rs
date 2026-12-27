//! andclient — extensible native cross-platform workbench shell.

mod detail_panels;
mod icons;
mod panels;
mod sidebar;
mod state;
mod table_view;

use andclient_core::{
    ActivityLocation, ConnProfile, EngineKind, PackageManifest, ThemePalette, process_rss_mb,
};
use detail_panels::{ExtensionWorkbenchPanel, PackageDetailPanel, SettingsPanel};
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
use icons::resolve_icon;
use panels::{
    ApiClientPanel, InspectorPanel, McpPanel, OutputPanel, ProblemsPanel, SqlConsolePanel,
    TableBrowserPanel, WelcomePanel, WorkbenchActionEvent,
};
use sidebar::PrimarySideBarPanel;
use state::{DependencyDenial, InstallOutcome, WorkbenchStore, parse_hex_color};
use std::rc::Rc;

actions!(
    andclient,
    [
        OpenPalette,
        OpenNewConnection,
        ToggleLeftDock,
        ToggleBottomDock,
        ToggleRightDock,
        ToggleThemeMode,
        OpenExtensions
    ]
);

struct WorkbenchShell {
    store: Entity<WorkbenchStore>,
    dock_area: Entity<DockArea>,
    _skin: Rc<DockSkin>,
    sidebar_panel: Entity<PrimarySideBarPanel>,
    inspector_panel: Entity<InspectorPanel>,
    output_panel: Entity<OutputPanel>,
    problems_panel: Entity<ProblemsPanel>,
    active_rail: String,
    // Command Palette overlay
    palette_open: bool,
    palette_input: Entity<InputState>,
    palette_query: String,
    // Dependency denial dialog (strict Extension -> Driver enforcement)
    dep_denial: Option<DependencyDenial>,
    // Uninstall dependent warning
    uninstall_prompt: Option<(String, Vec<String>)>,
    // Dynamic New Connection modal
    conn_modal_open: bool,
    conn_driver_id: String,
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
        let initial_radius = store.read(cx).prefs.radius_px;
        let initial_palette = store.read(cx).active_theme_palette();
        Theme::change(if initial_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
        Theme::global_mut(cx).radius = px(initial_radius);
        if let Some(pal) = initial_palette {
            Self::apply_palette_tokens(&pal, cx);
        }

        let (dock_area, skin) = DockSkin::dock_area("andclient-workbench-v2", Some(2), window, cx);
        let sidebar_panel = cx.new(|cx| PrimarySideBarPanel::new(store.clone(), window, cx));
        let inspector_panel = cx.new(|cx| InspectorPanel::new(store.clone(), window, cx));
        let output_panel = cx.new(|cx| OutputPanel::new(store.clone(), window, cx));
        let problems_panel = cx.new(|cx| ProblemsPanel::new(store.clone(), window, cx));
        let mcp_enabled = store.read(cx).registry.is_enabled("ext-mcp-tools");
        let db_enabled = store.read(cx).registry.is_enabled("ext-dbclient");
        let sqlite_enabled = store.read(cx).registry.is_enabled("driver-sqlite");
        let welcome = cx.new(|cx| WelcomePanel::new(store.clone(), cx));

        let sql_console = if db_enabled {
            Some(cx.new(|cx| SqlConsolePanel::new(store.clone(), window, cx)))
        } else {
            None
        };

        let first_table_panel = if db_enabled && sqlite_enabled {
            let st = store.read(cx);
            st.active_connection_id.clone().and_then(|cid| {
                st.tables_cache.get(&cid).and_then(|tables| {
                    tables.iter().find(|t| t.name == "orders").or_else(|| tables.first()).map(|t| {
                        (cid, t.schema.clone(), t.name.clone())
                    })
                })
            })
            .map(|(cid, schema, name)| {
                cx.new(|cx| TableBrowserPanel::new(store.clone(), cid, schema, name, window, cx))
            })
        } else {
            None
        };

        let mut center_tabs = DockLayout::tabs();
        if let Some(ref tbl) = first_table_panel {
            center_tabs = center_tabs.panel_view(panel_handle(tbl.clone()), cx);
        }
        if let Some(ref sql) = sql_console {
            center_tabs = center_tabs.panel_view(panel_handle(sql.clone()), cx);
        }
        center_tabs = center_tabs.panel_view(panel_handle(welcome.clone()), cx);

        let left_layout = DockLayout::tabs().panel_view(panel_handle(sidebar_panel.clone()), cx);
        let mut bottom_layout = DockLayout::tabs()
            .panel_view(panel_handle(output_panel.clone()), cx)
            .panel_view(panel_handle(problems_panel.clone()), cx);
        if mcp_enabled {
            let mcp_panel = cx.new(|cx| McpPanel::new(window, cx));
            bottom_layout = bottom_layout.panel_view(panel_handle(mcp_panel), cx);
        }
        let right_layout = DockLayout::tabs().panel_view(panel_handle(inspector_panel.clone()), cx);

        dock_area.update(cx, |dock, cx| {
            dock.set_bottom_dock_spans_sides(false, cx);
            dock.set_center(center_tabs, window, cx);
            dock.set_dock(DockPlacement::Left, left_layout, window, cx);
            dock.set_dock_size(DockPlacement::Left, px(274.), window, cx);
            dock.set_dock(DockPlacement::Bottom, bottom_layout, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, px(165.), window, cx);
            dock.set_dock(DockPlacement::Right, right_layout, window, cx);
            dock.set_dock_size(DockPlacement::Right, px(288.), window, cx);
            for pl in [DockPlacement::Left, DockPlacement::Bottom, DockPlacement::Right] {
                dock.set_dock_collapsible(pl, true, window, cx);
            }
        });

        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command or action..."));
        let conn_name_in = cx.new(|cx| InputState::new(window, cx).placeholder("Workspace Connection"));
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
        subs.push(cx.subscribe_in(&sidebar_panel, window, Self::on_panel_event));
        subs.push(cx.subscribe_in(&welcome, window, Self::on_panel_event));
        if let Some(sql) = sql_console {
            subs.push(cx.subscribe_in(&sql, window, Self::on_panel_event));
        }
        if let Some(tbl) = first_table_panel {
            subs.push(cx.subscribe_in(&tbl, window, Self::on_panel_event));
        }

        // Background non-blocking marketplace catalog sync on startup
        let market_url = store.read(cx).prefs.marketplace_url.clone();
        let store_weak = store.downgrade();
        cx.spawn(async move |_, cx| {
            let fetched = std::thread::spawn(move || {
                andclient_drivers::fetch_marketplace_manifests(&market_url)
            })
            .join()
            .unwrap_or_else(|_| Err(andclient_core::CoreError::Connection("sync thread failed".into())));
            if let Ok(items) = fetched {
                let count = items.len();
                let _ = store_weak.update(cx, |st, cx| {
                    st.marketplace_catalog = items;
                    st.marketplace_status = format!("Synced {count} packages from marketplace");
                    st.push_log(format!("Background sync loaded {count} manifests"));
                    cx.notify();
                });
            }
        })
        .detach();

        let initial_rail = if db_enabled { "dbclient-explorer".to_string() } else { "explorer".to_string() };
        sidebar_panel.update(cx, |sb, cx| sb.set_container(initial_rail.clone(), cx));

        Self {
            store,
            dock_area,
            _skin: skin,
            sidebar_panel,
            inspector_panel,
            output_panel,
            problems_panel,
            active_rail: initial_rail,
            palette_open: false,
            palette_input,
            palette_query: String::new(),
            dep_denial: None,
            uninstall_prompt: None,
            conn_modal_open: false,
            conn_driver_id: "driver-sqlite".to_string(),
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

    fn apply_palette_tokens(pal: &ThemePalette, cx: &mut App) {
        let colors = &mut Theme::global_mut(cx).colors;
        if let Some(c) = parse_hex_color(&pal.background) { colors.background = c; }
        if let Some(c) = parse_hex_color(&pal.surface) { colors.secondary = c; colors.popover = c; }
        if let Some(c) = parse_hex_color(&pal.sidebar) { colors.sidebar = c; }
        if let Some(c) = parse_hex_color(&pal.border) { colors.border = c; }
        if let Some(c) = parse_hex_color(&pal.primary) { colors.primary = c; }
        if let Some(c) = parse_hex_color(&pal.foreground) { colors.foreground = c; }
        if let Some(c) = parse_hex_color(&pal.muted_foreground) { colors.muted_foreground = c; }
        if let Some(c) = parse_hex_color(&pal.accent) { colors.accent = c; colors.list_active = c.opacity(0.22); }
        if let Some(c) = parse_hex_color(&pal.success) { colors.success = c; }
        if let Some(c) = parse_hex_color(&pal.warning) { colors.warning = c; }
        if let Some(c) = parse_hex_color(&pal.danger) { colors.danger = c; }
        if let Some(c) = parse_hex_color(&pal.info) { colors.info = c; }
    }

    fn sync_logs_and_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output_panel.update(cx, |o, cx| o.sync_from_store(window, cx));
        self.problems_panel.update(cx, |p, cx| p.sync_from_store(window, cx));
    }

    fn click_activity_item(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Left);
        if self.active_rail == id && is_open {
            self.dock_area.update(cx, |dock, cx| dock.toggle_dock(DockPlacement::Left, window, cx));
        } else {
            self.active_rail = id.clone();
            self.sidebar_panel.update(cx, |sb, cx| sb.set_container(id, cx));
            if !is_open {
                self.dock_area.update(cx, |dock, cx| dock.toggle_dock(DockPlacement::Left, window, cx));
            }
        }
        cx.notify();
    }

    fn open_sidebar_container(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Left);
        self.active_rail = id.clone();
        self.sidebar_panel.update(cx, |sb, cx| sb.set_container(id, cx));
        if !is_open {
            self.dock_area.update(cx, |dock, cx| dock.toggle_dock(DockPlacement::Left, window, cx));
        }
        cx.notify();
    }

    fn on_panel_event<T: 'static>(
        &mut self,
        _: &Entity<T>,
        event: &WorkbenchActionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            WorkbenchActionEvent::OpenTable { conn_id, schema, table } => self.open_table_tab(conn_id, schema, table, window, cx),
            WorkbenchActionEvent::OpenSqlConsole => self.open_sql_tab(window, cx),
            WorkbenchActionEvent::OpenNewConnection { initial_driver_id } => self.open_new_conn_modal(initial_driver_id, cx),
            WorkbenchActionEvent::OpenApiClient => self.open_api_tab(window, cx),
            WorkbenchActionEvent::OpenMcpTab => self.open_mcp_tab(window, cx),
            WorkbenchActionEvent::OpenPackageDetail(manifest) => self.open_package_detail_tab(manifest, false, window, cx),
            WorkbenchActionEvent::OpenExtensionWorkbench(manifest) => self.open_ext_workbench_tab(manifest, window, cx),
            WorkbenchActionEvent::OpenSettings { section } => self.open_settings_tab(section, window, cx),
            WorkbenchActionEvent::OpenSidebar(id) => self.open_sidebar_container(id, window, cx),
            WorkbenchActionEvent::InstallPackage(manifest) => self.handle_install(manifest, window, cx),
            WorkbenchActionEvent::UninstallPackage { id, cascade } => self.handle_uninstall(id, cascade, window, cx),
            WorkbenchActionEvent::TogglePackageEnabled { id, enabled } => self.handle_toggle_enabled(id, enabled, window, cx),
            WorkbenchActionEvent::ApplyTheme(pal) => self.apply_theme_live(pal, window, cx),
            WorkbenchActionEvent::RunCommand { handler, target, owner_id } => self.execute_command(&handler, &target, &owner_id, window, cx),
            WorkbenchActionEvent::CreateSampleSqlite => self.handle_sample_sqlite(window, cx),
            WorkbenchActionEvent::RefreshMarketplace => {
                let res = self.store.update(cx, |st, cx| { let r = st.refresh_marketplace(); cx.notify(); r });
                self.toast_msg = match res {
                    Ok(n) => format!("Synced {n} marketplace packages"),
                    Err(e) => e,
                };
                self.sync_logs_and_problems(window, cx);
                cx.notify();
            }
            WorkbenchActionEvent::InspectUpdated => {
                self.inspector_panel.update(cx, |ins, cx| ins.sync_from_store(window, cx));
            }
            WorkbenchActionEvent::LogsUpdated => self.sync_logs_and_problems(window, cx),
            WorkbenchActionEvent::PreferencesChanged => {
                let prefs = self.store.read(cx).prefs.clone();
                let pal = self.store.read(cx).active_theme_palette();
                Theme::change(if prefs.dark_mode { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
                Theme::global_mut(cx).radius = px(prefs.radius_px);
                if let Some(p) = pal {
                    Self::apply_palette_tokens(&p, cx);
                }
                cx.refresh_windows();
            }
            WorkbenchActionEvent::StatusMessage(msg) => {
                self.toast_msg = msg;
                cx.notify();
            }
        }
    }

    fn apply_theme_live(&mut self, pal: ThemePalette, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if pal.mode.eq_ignore_ascii_case("light") { ThemeMode::Light } else { ThemeMode::Dark };
        self.store.update(cx, |st, cx| {
            st.prefs.dark_mode = mode == ThemeMode::Dark;
            st.prefs.theme_name = pal.name.clone();
            st.prefs.active_theme_id = Some(pal.id.clone());
            st.save_prefs();
            st.push_log(format!("Applied theme '{}'", pal.name));
            cx.notify();
        });
        Theme::change(mode, Some(window), cx);
        Self::apply_palette_tokens(&pal, cx);
        self.toast_msg = format!("Applied theme: {}", pal.name);
        self.sync_logs_and_problems(window, cx);
        cx.refresh_windows();
    }

    fn handle_install(&mut self, manifest: PackageManifest, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = self.store.update(cx, |st, cx| {
            let out = st.install_manifest(manifest);
            cx.notify();
            out
        });
        match outcome {
            InstallOutcome::Installed(installed) => {
                self.toast_msg = format!("Installed {} v{}", installed.manifest.name, installed.manifest.version);
                self.open_package_detail_tab(installed.manifest.clone(), true, window, cx);
                if let Some(first_act) = installed.manifest.activity_items.first() {
                    self.active_rail = first_act.id.clone();
                    self.sidebar_panel.update(cx, |sb, cx| sb.set_container(first_act.id.clone(), cx));
                }
                if let Some(first_theme) = installed.manifest.themes.first().cloned() {
                    self.apply_theme_live(first_theme, window, cx);
                }
                self.sync_logs_and_problems(window, cx);
                cx.refresh_windows();
            }
            InstallOutcome::MissingExtension(denial) => {
                self.toast_msg = format!("Denied: install '{}' first", denial.required_extension_name);
                self.dep_denial = Some(denial);
                self.sync_logs_and_problems(window, cx);
                cx.notify();
            }
            InstallOutcome::Failed(err) => {
                self.toast_msg = err;
                self.sync_logs_and_problems(window, cx);
                cx.notify();
            }
        }
    }

    fn handle_uninstall(&mut self, id: String, cascade: bool, window: &mut Window, cx: &mut Context<Self>) {
        let res = self.store.update(cx, |st, cx| {
            let r = st.registry.uninstall(&id, cascade);
            if let Ok(ref removed) = r {
                st.push_log(format!("Uninstalled: {}", removed.join(", ")));
            }
            cx.notify();
            r
        });
        match res {
            Ok(removed) => {
                self.uninstall_prompt = None;
                self.toast_msg = format!("Uninstalled {}", removed.join(", "));
                self.open_sidebar_container("extensions".to_string(), window, cx);
            }
            Err(andclient_core::InstallError::HasDependents(ext_id, deps)) => {
                self.uninstall_prompt = Some((ext_id, deps));
            }
            Err(e) => {
                self.toast_msg = e.to_string();
            }
        }
        self.sync_logs_and_problems(window, cx);
        cx.notify();
    }

    fn handle_toggle_enabled(&mut self, id: String, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let res = self.store.update(cx, |st, cx| {
            let r = st.registry.set_enabled(&id, enabled);
            if r.is_ok() {
                st.push_log(format!("{} package '{}'", if enabled { "Enabled" } else { "Disabled" }, id));
            }
            cx.notify();
            r
        });
        match res {
            Ok(()) => self.toast_msg = format!("{} {id}", if enabled { "Enabled" } else { "Disabled" }),
            Err(andclient_core::InstallError::HasDependents(ext_id, deps)) => {
                self.uninstall_prompt = Some((ext_id, deps));
                self.toast_msg = format!("Cannot disable '{id}' while dependent drivers are enabled");
            }
            Err(e) => self.toast_msg = e.to_string(),
        }
        self.sync_logs_and_problems(window, cx);
        cx.notify();
    }

    fn execute_command(&mut self, handler: &str, target: &str, owner_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match handler {
            "new-connection" => self.open_new_conn_modal(None, cx),
            "open-sql" => self.open_sql_tab(window, cx),
            "open-api" => self.open_api_tab(window, cx),
            "open-mcp" => self.open_mcp_tab(window, cx),
            "create-sample-sqlite" => self.handle_sample_sqlite(window, cx),
            "refresh-schemas" => {
                if let Some(cid) = self.store.read(cx).active_connection_id.clone() {
                    let _ = self.store.update(cx, |st, cx| {
                        let _ = st.refresh_tables(&cid);
                        cx.notify();
                    });
                    self.sync_logs_and_problems(window, cx);
                }
            }
            "open-settings" => self.open_settings_tab(if target.is_empty() { Some(owner_id.to_string()) } else { Some(target.to_string()) }, window, cx),
            "open-details" => {
                let lookup = if target.is_empty() { owner_id } else { target };
                if let Some(m) = self.store.read(cx).find_catalog_manifest(lookup) {
                    self.open_package_detail_tab(m, false, window, cx);
                }
            }
            _ => {
                if let Some(m) = self.store.read(cx).find_catalog_manifest(owner_id) {
                    self.open_ext_workbench_tab(m, window, cx);
                }
            }
        }
    }

    fn handle_sample_sqlite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            Err(e) => self.toast_msg = e,
        }
        self.sync_logs_and_problems(window, cx);
        cx.notify();
    }

    fn open_new_conn_modal(&mut self, initial_driver_id: Option<String>, cx: &mut Context<Self>) {
        let installed_db_drivers: Vec<_> = self
            .store
            .read(cx)
            .registry
            .installed_drivers_for_slot("database")
            .into_iter()
            .filter_map(|p| p.manifest.engine_kind().map(|_| p.manifest.id.clone()))
            .collect();
        if let Some(did) = initial_driver_id {
            self.conn_driver_id = did;
        } else if let Some(first) = installed_db_drivers.first() {
            self.conn_driver_id = first.clone();
        }
        self.conn_modal_open = true;
        self.conn_modal_msg.clear();
        cx.notify();
    }

    fn open_table_tab(&mut self, conn_id: String, schema: String, table: String, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| TableBrowserPanel::new(self.store.clone(), conn_id, schema, table.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        self.toast_msg = format!("Opened {table}");
        cx.notify();
    }

    fn open_sql_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| SqlConsolePanel::new(self.store.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_api_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| ApiClientPanel::new(self.store.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_mcp_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| McpPanel::new(window, cx));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_package_detail_tab(&mut self, manifest: PackageManifest, just_installed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| PackageDetailPanel::new(self.store.clone(), manifest.clone(), just_installed, window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_ext_workbench_tab(&mut self, manifest: PackageManifest, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| ExtensionWorkbenchPanel::new(manifest, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_settings_tab(&mut self, section: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| SettingsPanel::new(self.store.clone(), section, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        self.dock_area.update(cx, |dock, cx| dock.add_panel(panel, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn toggle_dock(&mut self, placement: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |dock, cx| dock.toggle_dock(placement, window, cx));
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = self.store.update(cx, |st, cx| {
            st.prefs.dark_mode = !st.prefs.dark_mode;
            st.prefs.active_theme_id = None;
            st.save_prefs();
            cx.notify();
            st.prefs.dark_mode
        });
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
        cx.refresh_windows();
    }

    fn build_profile_from_modal(&self, cx: &App) -> ConnProfile {
        let engine = self
            .store
            .read(cx)
            .registry
            .find(&self.conn_driver_id)
            .and_then(|p| p.manifest.engine_kind())
            .unwrap_or(EngineKind::Sqlite);
        let name = self.conn_name_in.read(cx).value().trim().to_string();
        let display_name = if name.is_empty() { format!("{} Connection", engine.label()) } else { name };
        let port = self.conn_port_in.read(cx).value().trim().parse::<u16>().ok().or_else(|| engine.default_port());
        ConnProfile {
            id: format!("c_{}", uuid::Uuid::new_v4().simple()),
            name: display_name,
            engine,
            host: self.conn_host_in.read(cx).value().trim().to_string(),
            port,
            database: self.conn_db_in.read(cx).value().trim().to_string(),
            username: self.conn_user_in.read(cx).value().trim().to_string(),
            password: self.conn_pass_in.read(cx).value().to_string(),
            file_path: self.conn_file_in.read(cx).value().trim().to_string(),
            url: self.conn_url_in.read(cx).value().trim().to_string(),
            use_tls: self.conn_tls,
            read_only: self.conn_read_only,
            extra_fields: std::collections::BTreeMap::new(),
        }
    }

    fn render_activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dynamic_items = self.store.read(cx).registry.contributed_activities(ActivityLocation::Primary);
        let left_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Left);
        let border = cx.theme().border;
        let bg = cx.theme().sidebar;
        let accent = cx.theme().primary;

        let mut rail_entries: Vec<(String, LucideIcon, String)> = vec![
            ("explorer".to_string(), LucideIcon::FolderTree, "Explorer — Workspace & Active Packages".to_string()),
            ("search".to_string(), LucideIcon::Search, "Search — Objects, Commands & Marketplace".to_string()),
            ("extensions".to_string(), LucideIcon::Blocks, "Extensions — Install Extensions, Drivers & Themes".to_string()),
        ];
        for entry in dynamic_items {
            rail_entries.push((
                entry.item.id,
                resolve_icon(&entry.item.icon),
                if entry.item.tooltip.is_empty() { entry.item.label } else { entry.item.tooltip },
            ));
        }

        v_flex()
            .w(px(48.))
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
                    .children(rail_entries.into_iter().map(|(id, icon, tip)| {
                        let active = left_open && self.active_rail == id;
                        let key = id.clone();
                        h_flex()
                            .relative()
                            .w(px(48.))
                            .justify_center()
                            .items_center()
                            .when(active, |el| {
                                el.child(div().absolute().left_0().top(px(5.)).bottom(px(5.)).w(px(2.5)).bg(accent).rounded_r_sm())
                            })
                            .child(
                                Button::new(SharedString::from(format!("rail-{key}")))
                                    .icon(icon)
                                    .tooltip(tip)
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.click_activity_item(key.clone(), window, cx);
                                    })),
                            )
                    })),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("rail-theme")
                            .icon(if self.store.read(cx).prefs.dark_mode { LucideIcon::Sun } else { LucideIcon::Moon })
                            .tooltip("Toggle Dark / Light Theme")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))),
                    )
                    .child(
                        Button::new("rail-settings")
                            .icon(LucideIcon::Settings)
                            .tooltip("Settings & Appearance Studio")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.open_settings_tab(None, window, cx))),
                    ),
            )
    }

    fn render_palette_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.palette_query.trim().to_ascii_lowercase();
        let mut entries: Vec<(String, String, LucideIcon, String, String, String)> = vec![
            ("core-ext".into(), "Extensions: Browse & Install Extensions, Drivers, Themes".into(), LucideIcon::Blocks, "sidebar".into(), "extensions".into(), String::new()),
            ("core-settings".into(), "Preferences: Open Dynamic Settings".into(), LucideIcon::Settings, "open-settings".into(), String::new(), String::new()),
            ("core-theme".into(), "Appearance: Toggle Dark / Light Mode".into(), LucideIcon::Moon, "toggle-theme".into(), String::new(), String::new()),
            ("core-left".into(), "View: Toggle Primary Side Bar (Cmd/Ctrl+B)".into(), LucideIcon::PanelLeft, "dock-left".into(), String::new(), String::new()),
            ("core-bottom".into(), "View: Toggle Bottom Panel (Cmd/Ctrl+J)".into(), LucideIcon::PanelBottom, "dock-bottom".into(), String::new(), String::new()),
            ("core-right".into(), "View: Toggle Secondary Inspector Side Bar".into(), LucideIcon::PanelRight, "dock-right".into(), String::new(), String::new()),
        ];
        for c in self.store.read(cx).registry.contributed_commands() {
            entries.push((
                c.command.id,
                format!("{}: {}", if c.command.category.is_empty() { c.owner_name } else { c.command.category }, c.command.title),
                resolve_icon(&c.command.icon),
                c.command.handler,
                c.command.target,
                c.owner_id,
            ));
        }
        let hits: Vec<_> = entries.into_iter().filter(|(_, label, ..)| q.is_empty() || label.to_ascii_lowercase().contains(&q)).take(14).collect();

        div()
            .id("palette-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.45))
            .flex()
            .justify_center()
            .pt(px(60.))
            .on_click(cx.listener(|this, _, _, cx| { this.palette_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .w(px(560.))
                    .max_h(px(420.))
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
                            .children(hits.into_iter().map(|(id, label, icon, handler, target, owner)| {
                                h_flex()
                                    .id(SharedString::from(format!("pal-{id}")))
                                    .px_3().py_2().gap_2().rounded_md().items_center().cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_active))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.palette_open = false;
                                        match handler.as_str() {
                                            "sidebar" => this.open_sidebar_container(target.clone(), window, cx),
                                            "toggle-theme" => this.toggle_theme(window, cx),
                                            "dock-left" => this.toggle_dock(DockPlacement::Left, window, cx),
                                            "dock-bottom" => this.toggle_dock(DockPlacement::Bottom, window, cx),
                                            "dock-right" => this.toggle_dock(DockPlacement::Right, window, cx),
                                            other => this.execute_command(other, &target, &owner, window, cx),
                                        }
                                        cx.notify();
                                    }))
                                    .child(Icon::new(icon).small().text_color(cx.theme().muted_foreground))
                                    .child(div().text_sm().text_color(cx.theme().foreground).child(label))
                            })),
                    ),
            )
    }

    fn render_dependency_denial_modal(&self, denial: &DependencyDenial, cx: &mut Context<Self>) -> impl IntoElement {
        let req_id = denial.required_extension_id.clone();
        let req_name = denial.required_extension_name.clone();
        let req_manifest = self.store.read(cx).find_catalog_manifest(&req_id);
        let drv_manifest = denial.driver.clone();
        let warn = cx.theme().warning;

        div()
            .id("dep-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.55))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.dep_denial = None; cx.notify(); }))
            .child(
                v_flex()
                    .w(px(520.))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(warn)
                    .rounded_lg()
                    .shadow_lg()
                    .p_5()
                    .gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(LucideIcon::TriangleAlert).text_color(warn))
                            .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child("Required Extension Missing")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().foreground)
                            .child(format!(
                                "Direct installation of '{}' ({}) was denied because its parent extension '{}' ({}) is not installed or enabled.",
                                drv_manifest.name, drv_manifest.id, req_name, req_id
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Drivers attach to an extension's UI, sidebar, menu, and settings slot. Install the suggested extension first, or install both together."),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("dep-cancel").label("Cancel").ghost().small()
                                    .on_click(cx.listener(|this, _, _, cx| { this.dep_denial = None; cx.notify(); })),
                            )
                            .when_some(req_manifest.clone(), |row, rm| {
                                let rm_only = rm.clone();
                                let rm_both = rm;
                                let drv_both = drv_manifest.clone();
                                row.child(
                                    Button::new("dep-inst-ext").label(format!("Install {req_name}")).small()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dep_denial = None;
                                            this.handle_install(rm_only.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("dep-inst-both").icon(LucideIcon::Download).label("Install Extension + Driver").primary().small()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dep_denial = None;
                                            this.handle_install(rm_both.clone(), window, cx);
                                            if this.store.read(cx).registry.is_enabled(&rm_both.id) {
                                                this.handle_install(drv_both.clone(), window, cx);
                                            }
                                        })),
                                )
                            }),
                    ),
            )
    }

    fn render_uninstall_prompt(&self, ext_id: &str, deps: &[String], cx: &mut Context<Self>) -> impl IntoElement {
        let id = ext_id.to_string();
        div()
            .id("un-backdrop")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.55))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.uninstall_prompt = None; cx.notify(); }))
            .child(
                v_flex()
                    .w(px(480.))
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().warning)
                    .rounded_lg()
                    .shadow_lg()
                    .p_5()
                    .gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child("Dependent Drivers Installed"))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!(
                        "Extension '{ext_id}' is required by: {}. Remove all dependent drivers along with it?",
                        deps.join(", ")
                    )))
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(Button::new("un-cancel").label("Cancel").ghost().small().on_click(cx.listener(|this, _, _, cx| { this.uninstall_prompt = None; cx.notify(); })))
                            .child(Button::new("un-cascade").label("Uninstall All").primary().small().on_click(cx.listener(move |this, _, window, cx| {
                                this.handle_uninstall(id.clone(), true, window, cx);
                            }))),
                    ),
            )
    }

    fn render_connection_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let installed_drivers: Vec<PackageManifest> = self
            .store
            .read(cx)
            .registry
            .installed_drivers_for_slot("database")
            .into_iter()
            .filter_map(|p| p.manifest.engine_kind().map(|_| p.manifest.clone()))
            .collect();
        let selected_engine = self
            .store
            .read(cx)
            .registry
            .find(&self.conn_driver_id)
            .and_then(|p| p.manifest.engine_kind())
            .unwrap_or(EngineKind::Sqlite);
        let is_sqlite = selected_engine == EngineKind::Sqlite;
        let is_url = matches!(selected_engine, EngineKind::Clickhouse | EngineKind::HttpApi);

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
                            .child(div().text_lg().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child("New Connection (Installed Drivers)"))
                            .child(Button::new("cm-close").icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(|this, _, _, cx| { this.conn_modal_open = false; cx.notify(); }))),
                    )
                    .child(
                        h_flex().gap_1p5().flex_wrap()
                            .children(installed_drivers.into_iter().map(|dm| {
                                let did = dm.id.clone();
                                let eng = dm.engine_kind().unwrap_or(EngineKind::Sqlite);
                                Button::new(SharedString::from(format!("cm-drv-{did}")))
                                    .icon(resolve_icon(dm.display_icon()))
                                    .label(dm.name)
                                    .xsmall()
                                    .when(self.conn_driver_id == did, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.conn_driver_id = did.clone();
                                        if let Some(port) = eng.default_port() {
                                            this.conn_port_in.update(cx, |i, cx| i.set_value(port.to_string(), window, cx));
                                        }
                                        cx.notify();
                                    }))
                            }))
                            .child(
                                Button::new("cm-get-more")
                                    .icon(LucideIcon::Download)
                                    .label("Get More Drivers")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.conn_modal_open = false;
                                        this.open_sidebar_container("extensions".to_string(), window, cx);
                                    })),
                            ),
                    )
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Only installed drivers appear here. Install PostgreSQL, MySQL, Redis, Valkey, ClickHouse, and more from Extensions."))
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
                                        Ok(ms) => format!("Connected in {ms} ms"),
                                        Err(e) => format!("Failed: {e}"),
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
                                    this.sync_logs_and_problems(window, cx);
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
        let (active_label, engine_label, keymap_label, counts, left_status, right_status, rss_mb) = {
            let st = self.store.read(cx);
            let conn = st.active_connection();
            (
                conn.map(|c| c.name.clone()).unwrap_or_else(|| "No Connection".to_string()),
                conn.map(|c| c.engine.label().to_string()).unwrap_or_else(|| "—".to_string()),
                st.prefs.keymap.label(),
                st.registry.counts(),
                st.registry.contributed_status_items("left"),
                st.registry.contributed_status_items("right"),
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
            .on_action(cx.listener(|this, _: &OpenNewConnection, _, cx| this.open_new_conn_modal(None, cx)))
            .on_action(cx.listener(|this, _: &OpenExtensions, window, cx| this.open_sidebar_container("extensions".into(), window, cx)))
            .on_action(cx.listener(|this, _: &ToggleLeftDock, window, cx| this.toggle_dock(DockPlacement::Left, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleBottomDock, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRightDock, window, cx| this.toggle_dock(DockPlacement::Right, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleThemeMode, window, cx| this.toggle_theme(window, cx)))
            .child(
                TitleBar::new().child(
                    h_flex()
                        .flex_1()
                        .items_center()
                        .justify_between()
                        .pr_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(LucideIcon::Layers).small().text_color(cx.theme().primary))
                                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("andclient"))
                                .child(div().text_xs().text_color(muted).child(format!("— {active_label}"))),
                        )
                        .child(
                            Button::new("tb-palette")
                                .icon(LucideIcon::Search)
                                .label("Search commands...  Cmd/Ctrl+P")
                                .tooltip("Open Command Center")
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| { this.palette_open = true; cx.notify(); })),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(Button::new("tb-left").icon(LucideIcon::PanelLeft).tooltip("Toggle Primary Side Bar (Cmd/Ctrl+B)").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Left, window, cx))))
                                .child(Button::new("tb-bottom").icon(LucideIcon::PanelBottom).tooltip("Toggle Bottom Panel (Cmd/Ctrl+J)").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx))))
                                .child(Button::new("tb-right").icon(LucideIcon::PanelRight).tooltip("Toggle Secondary Side Bar").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Right, window, cx))))
                                .child(
                                    div()
                                        .px_2().py_0p5().rounded_md().border_1().border_color(border)
                                        .text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(rss_col)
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
                                h_flex().gap_1p5().items_center()
                                    .child(div().size(px(8.)).rounded_full().bg(ok_col))
                                    .child(div().text_xs().child(format!("{active_label} ({engine_label})"))),
                            )
                            .children(left_status.into_iter().map(|s| {
                                div().text_xs().text_color(muted).child(s.item.text)
                            }))
                            .child(div().text_xs().text_color(muted).child(self.toast_msg.clone())),
                    )
                    .right(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .children(right_status.into_iter().map(|s| {
                                div().text_xs().text_color(muted).child(s.item.text)
                            }))
                            .child(div().text_xs().text_color(muted).child(format!("{} ext · {} drv · {} thm", counts.0, counts.1, counts.2)))
                            .child(div().text_xs().text_color(muted).child(format!("Keymap: {keymap_label}")))
                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(rss_col).child(format!("RSS {rss_mb:.1}/200 MB")))
                            .child(div().text_xs().text_color(muted).child(format!("v{}", env!("CARGO_PKG_VERSION")))),
                    ),
            )
            .when(self.palette_open, |el| el.child(self.render_palette_overlay(cx)))
            .when_some(self.dep_denial.as_ref(), |el, d| el.child(self.render_dependency_denial_modal(d, cx)))
            .when_some(self.uninstall_prompt.as_ref(), |el, (ext_id, deps)| el.child(self.render_uninstall_prompt(ext_id, deps, cx)))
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
        let (exts, drvs, themes) = store.registry.counts();
        let tables_total: usize = store.tables_cache.values().map(Vec::len).sum();
        println!(
            "{}",
            serde_json::json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "extensions_enabled": exts,
                "drivers_enabled": drvs,
                "themes_enabled": themes,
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
            KeyBinding::new("cmd-shift-x", OpenExtensions, None),
            KeyBinding::new("ctrl-shift-x", OpenExtensions, None),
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
            window_bounds: Some(WindowBounds::centered(None, size(px(1380.), px(880.)), cx)),
            window_min_size: Some(size(px(860.), px(540.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            let shell = cx.new(|cx| WorkbenchShell::new(window, cx));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
