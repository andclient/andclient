//! andclient — extensible native workbench with floating rounded cards, curved volcano tabs,
//! live focus rings, hierarchical DB session controls, integrated terminal, and dynamic plugins.

mod api_client;
mod autocomplete;
mod data_grid;
mod detail_panels;
mod dock_skin;
mod icons;
mod panels;
mod sidebar;
mod state;
mod terminal;
mod workspace_store;

use andclient_core::{
    ActivityLocation, ConnProfile, DensityPreset, EngineKind, PackageManifest, ThemePalette,
    process_rss_mb,
};
use api_client::ApiClientPanel;
use detail_panels::{ExtensionWorkbenchPanel, PackageDetailPanel, SettingsPanel};
use dock_skin::WorkbenchDockSkin;
use gpui_kit::assets::{AllAssets, IconName as LucideIcon};
use gpui_kit::base::dock::PanelId;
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
use icons::{engine_badge, resolve_icon};
use panels::{
    InspectorPanel, McpPanel, OutputPanel, ProblemsPanel, SqlConsolePanel,
    TableBrowserPanel, WelcomePanel, WorkbenchActionEvent,
};
use sidebar::PrimarySideBarPanel;
use state::{
    DependencyDenial, InstallOutcome, WorkbenchStore, apply_named_theme, builtin_themes,
    control_radius, control_size, parse_hex_color, sync_theme_tokens,
};
use std::collections::BTreeMap;
use terminal::TerminalPanel;

actions!(
    andclient,
    [
        OpenPalette,
        OpenNewConnection,
        OpenNewTerminal,
        OpenSettings,
        NextTab,
        PrevTab,
        CancelOverlay,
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
    sidebar_panel: Entity<PrimarySideBarPanel>,
    inspector_panel: Entity<InspectorPanel>,
    output_panel: Entity<OutputPanel>,
    problems_panel: Entity<ProblemsPanel>,
    terminal_panels: Vec<(String, Entity<TerminalPanel>, PanelId)>,
    api_client_panel: Option<Entity<ApiClientPanel>>,
    sql_panel: Option<Entity<SqlConsolePanel>>,
    active_rail: String,
    open_tabs: BTreeMap<String, PanelId>,
    center_cycle_ix: usize,
    // Overlays / Popovers
    palette_open: bool,
    palette_input: Entity<InputState>,
    palette_query: String,
    palette_selected_ix: usize,
    customize_open: bool,
    menu_open: bool,
    gear_open: bool,
    // Dependency denial & uninstall dialogs
    dep_denial: Option<DependencyDenial>,
    uninstall_prompt: Option<(String, Vec<String>)>,
    // New Connection modal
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
        let (initial_dark, initial_preset, initial_radius, initial_palette) = {
            let st = store.read(cx);
            (st.prefs.dark_mode, st.prefs.theme_preset.clone(), st.prefs.radius_px, st.active_theme_palette())
        };
        Theme::change(if initial_dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
        apply_named_theme(&initial_preset, initial_radius, cx);
        if let Some(pal) = initial_palette {
            Self::apply_palette_tokens(&pal, cx);
        }

        let dock_area = cx.new(|cx| {
            let inner = DockSkin::new(cx);
            DockArea::new("andclient-workbench-v6", Some(6), window, cx)
                .with_renderer(WorkbenchDockSkin::new(inner, store.clone()))
        });

        let sidebar_panel = cx.new(|cx| PrimarySideBarPanel::new(store.clone(), window, cx));
        let inspector_panel = cx.new(|cx| InspectorPanel::new(store.clone(), window, cx));
        let output_panel = cx.new(|cx| OutputPanel::new(store.clone(), window, cx));
        let problems_panel = cx.new(|cx| ProblemsPanel::new(store.clone(), window, cx));
        let terminal_panel = cx.new(|cx| TerminalPanel::new(store.clone(), window, cx));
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
                    tables.iter().find(|t| t.name == "orders").or_else(|| tables.first()).map(|t| (cid, t.schema.clone(), t.name.clone()))
                })
            })
            .map(|(cid, schema, name)| cx.new(|cx| TableBrowserPanel::new(store.clone(), cid, schema, name, window, cx)))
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

        let terminal_handle = panel_handle(terminal_panel.clone());
        let initial_term_pid = terminal_handle.panel_id(cx);
        let initial_term_id = terminal_panel.read(cx).session_id.clone();

        let left_layout = DockLayout::tabs().panel_view(panel_handle(sidebar_panel.clone()), cx);
        let mut bottom_layout = DockLayout::tabs()
            .panel_view(terminal_handle, cx)
            .panel_view(panel_handle(output_panel.clone()), cx)
            .panel_view(panel_handle(problems_panel.clone()), cx);
        if mcp_enabled {
            let mcp_panel = cx.new(|cx| McpPanel::new(store.clone(), "bottom", window, cx));
            bottom_layout = bottom_layout.panel_view(panel_handle(mcp_panel), cx);
        }
        let right_layout = DockLayout::tabs().panel_view(panel_handle(inspector_panel.clone()), cx);

        dock_area.update(cx, |dock, cx| {
            dock.set_bottom_dock_spans_sides(false, cx);
            dock.set_center(center_tabs, window, cx);
            dock.set_dock(DockPlacement::Left, left_layout, window, cx);
            dock.set_dock_size(DockPlacement::Left, px(292.), window, cx);
            dock.set_dock(DockPlacement::Bottom, bottom_layout, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, px(185.), window, cx);
            dock.set_dock(DockPlacement::Right, right_layout, window, cx);
            dock.set_dock_size(DockPlacement::Right, px(285.), window, cx);
            for pl in [DockPlacement::Left, DockPlacement::Bottom, DockPlacement::Right] {
                dock.set_dock_collapsible(pl, true, window, cx);
            }
        });

        let palette_input = cx.new(|cx| InputState::new(window, cx).placeholder("Type a command, action, or extension..."));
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
                this.palette_selected_ix = 0;
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&sidebar_panel, window, Self::on_panel_event));
        subs.push(cx.subscribe_in(&welcome, window, Self::on_panel_event));
        subs.push(cx.subscribe_in(&terminal_panel, window, Self::on_panel_event));
        if let Some(ref sql) = sql_console {
            subs.push(cx.subscribe_in(sql, window, Self::on_panel_event));
        }
        if let Some(tbl) = first_table_panel {
            subs.push(cx.subscribe_in(&tbl, window, Self::on_panel_event));
        }

        // Non-blocking startup marketplace catalog sync
        let market_url = store.read(cx).prefs.marketplace_url.clone();
        let store_weak = store.downgrade();
        cx.spawn(async move |_, cx| {
            let fetched = std::thread::spawn(move || andclient_drivers::fetch_marketplace_manifests(&market_url))
                .join()
                .unwrap_or_else(|_| Err(andclient_core::CoreError::Connection("sync failed".into())));
            if let Ok(items) = fetched {
                let count = items.len();
                let _ = store_weak.update(cx, |st, cx| {
                    st.marketplace_catalog = items;
                    st.marketplace_status = format!("Synced {count} packages");
                    st.push_log(format!("Synced {count} marketplace manifests"));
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
            sidebar_panel,
            inspector_panel,
            output_panel,
            problems_panel,
            terminal_panels: vec![(initial_term_id, terminal_panel, initial_term_pid)],
            api_client_panel: None,
            sql_panel: sql_console,
            active_rail: initial_rail,
            open_tabs: BTreeMap::new(),
            center_cycle_ix: 0,
            palette_open: false,
            palette_input,
            palette_query: String::new(),
            palette_selected_ix: 0,
            customize_open: false,
            menu_open: false,
            gear_open: false,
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
        if let Some(c) = parse_hex_color(&pal.background) { colors.background = c; colors.title_bar = c; colors.status_bar = c; colors.tab_bar = c; }
        if let Some(c) = parse_hex_color(&pal.surface) { colors.secondary = c; colors.popover = c; colors.tab_active = c; colors.table = c; }
        if let Some(c) = parse_hex_color(&pal.sidebar) { colors.sidebar = c; }
        let transparent: Hsla = rgba(0x00000000).into();
        if let Some(c) = parse_hex_color(&pal.border) {
            colors.border = c;
            colors.title_bar_border = transparent;
            colors.status_bar_border = transparent;
        }
        if let Some(c) = parse_hex_color(&pal.primary) {
            colors.primary = c; colors.button_primary = c; colors.ring = c;
            colors.list_active = c.opacity(0.22); colors.table_active = c.opacity(0.28);
        }
        if let Some(c) = parse_hex_color(&pal.foreground) { colors.foreground = c; colors.tab_active_foreground = c; }
        if let Some(c) = parse_hex_color(&pal.muted_foreground) { colors.muted_foreground = c; }
        if let Some(c) = parse_hex_color(&pal.accent) { colors.accent = c; }
        if let Some(c) = parse_hex_color(&pal.success) { colors.success = c; }
        if let Some(c) = parse_hex_color(&pal.warning) { colors.warning = c; }
        if let Some(c) = parse_hex_color(&pal.danger) { colors.danger = c; }
        if let Some(c) = parse_hex_color(&pal.info) { colors.info = c; }
        sync_theme_tokens(cx);
    }

    fn sync_visual_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (dark, preset, radius, pal) = {
            let st = self.store.read(cx);
            (st.prefs.dark_mode, st.prefs.theme_preset.clone(), st.prefs.radius_px, st.active_theme_palette())
        };
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
        apply_named_theme(&preset, radius, cx);
        if let Some(p) = pal {
            Self::apply_palette_tokens(&p, cx);
        }
        cx.refresh_windows();
    }

    fn close_popovers(&mut self) {
        self.menu_open = false;
        self.gear_open = false;
        self.customize_open = false;
    }

    fn sync_logs_and_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.output_panel.update(cx, |o, cx| o.sync_from_store(window, cx));
        self.problems_panel.update(cx, |p, cx| p.sync_from_store(window, cx));
    }

    fn click_activity_item(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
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
        self.store.update(cx, |st, _| st.focused_pane = "left".into());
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

    fn open_terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_terminal_with_shell(None, window, cx);
    }

    fn open_terminal_with_shell(&mut self, shell: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        let bottom_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Bottom);
        if !bottom_open {
            self.dock_area.update(cx, |dock, cx| dock.toggle_dock(DockPlacement::Bottom, window, cx));
        }
        let term = cx.new(|cx| TerminalPanel::new_with_shell(self.store.clone(), shell, None, window, cx));
        let sid = term.read(cx).session_id.clone();
        self._subs.push(cx.subscribe_in(&term, window, Self::on_panel_event));
        let handle = panel_handle(term.clone());
        let pid = handle.panel_id(cx);
        self.terminal_panels.push((sid, term, pid));
        self.dock_area.update(cx, |dock, cx| {
            dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
        });
        self.store.update(cx, |st, _| st.focused_pane = "bottom".into());
        self.sidebar_panel.update(cx, |_, cx| cx.notify());
        self.toast_msg = "Opened Terminal session".into();
        cx.notify();
    }

    fn focus_terminal_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let bottom_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Bottom);
        if !bottom_open {
            self.dock_area.update(cx, |dock, cx| dock.toggle_dock(DockPlacement::Bottom, window, cx));
        }
        if let Some((_, term, pid)) = self.terminal_panels.iter().find(|(sid, _, _)| sid == id).cloned() {
            self.dock_area.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
            term.update(cx, |t, cx| t.focus_pty(window, cx));
            self.store.update(cx, |st, _| {
                st.workspaces.active_terminal_id = Some(id.to_string());
                st.focused_pane = "bottom".into();
            });
            self.sidebar_panel.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
    }

    fn close_terminal_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pos) = self.terminal_panels.iter().position(|(sid, _, _)| sid == id) {
            let (_, term, _) = self.terminal_panels.remove(pos);
            self.dock_area.update(cx, |dock, cx| dock.remove_panel(term, window, cx));
        }
        self.store.update(cx, |st, _| {
            st.workspaces.terminal_sessions.retain(|s| s.id != id);
            if st.workspaces.active_terminal_id.as_deref() == Some(id) {
                st.workspaces.active_terminal_id = st.workspaces.terminal_sessions.last().map(|s| s.id.clone());
            }
        });
        self.sidebar_panel.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn run_terminal_snippet(&mut self, cmd: String, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.store.read(cx).workspaces.active_terminal_id.clone();
        if let Some((_, term, _)) = active.as_deref().and_then(|id| self.terminal_panels.iter().find(|(sid, _, _)| sid == id)).or_else(|| self.terminal_panels.last()).cloned() {
            let sid = term.read(cx).session_id.clone();
            self.focus_terminal_by_id(&sid, window, cx);
            term.read(cx).send_command(&cmd);
        } else {
            self.open_terminal_with_shell(None, window, cx);
            if let Some((_, term, _)) = self.terminal_panels.last() {
                term.read(cx).send_command(&cmd);
            }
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
            WorkbenchActionEvent::OpenTable { conn_id, schema, table } => self.open_table_tab(conn_id, schema, table, window, cx),
            WorkbenchActionEvent::OpenSqlConsole => self.open_sql_tab(window, cx),
            WorkbenchActionEvent::OpenNewConnection { initial_driver_id } => self.open_new_conn_modal(initial_driver_id, cx),
            WorkbenchActionEvent::OpenApiRequest(req_id) => {
                self.open_api_tab(window, cx);
                if let Some(ref p) = self.api_client_panel {
                    p.update(cx, |api, cx| api.load_request_by_id(&req_id, window, cx));
                }
            }
            WorkbenchActionEvent::ApiWorkspaceChanged => {
                if let Some(ref p) = self.api_client_panel {
                    p.update(cx, |api, cx| api.sync_from_store(cx));
                }
                self.sidebar_panel.update(cx, |_, cx| cx.notify());
            }
            WorkbenchActionEvent::OpenMcpTab => self.open_mcp_tab(window, cx),
            WorkbenchActionEvent::OpenTerminal => self.open_terminal_tab(window, cx),
            WorkbenchActionEvent::NewTerminal { shell } => self.open_terminal_with_shell(shell, window, cx),
            WorkbenchActionEvent::FocusTerminal(id) => self.focus_terminal_by_id(&id, window, cx),
            WorkbenchActionEvent::CloseTerminal(id) => self.close_terminal_by_id(&id, window, cx),
            WorkbenchActionEvent::RunTerminalSnippet(cmd) => self.run_terminal_snippet(cmd, window, cx),
            WorkbenchActionEvent::OpenSqlScript(sid) => {
                if let Some(sql) = self.sql_panel.clone() {
                    if !self.focus_existing_center_tab("sql-console", window, cx) {
                        let h = panel_handle(sql.clone());
                        let pid = h.panel_id(cx);
                        self.open_tabs.insert("sql-console".into(), pid);
                        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(h, DockPlacement::Center, None, window, cx));
                    }
                    sql.update(cx, |s, cx| s.load_script(&sid, window, cx));
                } else {
                    self.open_sql_tab(window, cx);
                    if let Some(sql) = self.sql_panel.clone() {
                        sql.update(cx, |s, cx| s.load_script(&sid, window, cx));
                    }
                }
            }
            WorkbenchActionEvent::SqlScriptsChanged => {
                self.sidebar_panel.update(cx, |_, cx| cx.notify());
            }
            WorkbenchActionEvent::OpenCustomizeLayout => { self.close_popovers(); self.customize_open = true; cx.notify(); }
            WorkbenchActionEvent::OpenPackageDetail(manifest) => self.open_package_detail_tab(manifest, false, window, cx),
            WorkbenchActionEvent::OpenExtensionWorkbench(manifest) => {
                if manifest.id == "ext-terminal" || manifest.id == "driver-pty-shell" {
                    self.open_terminal_tab(window, cx);
                } else {
                    self.open_ext_workbench_tab(manifest, window, cx);
                }
            }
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
                self.toast_msg = match res { Ok(n) => format!("Synced {n} packages"), Err(e) => e };
                self.sync_logs_and_problems(window, cx);
                cx.notify();
            }
            WorkbenchActionEvent::InspectUpdated => {
                self.inspector_panel.update(cx, |ins, cx| ins.sync_from_store(window, cx));
            }
            WorkbenchActionEvent::LogsUpdated => self.sync_logs_and_problems(window, cx),
            WorkbenchActionEvent::PreferencesChanged => self.sync_visual_prefs(window, cx),
            WorkbenchActionEvent::StatusMessage(msg) => { self.toast_msg = msg; cx.notify(); }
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
        self.sync_visual_prefs(window, cx);
        // Apply directly so even previewing an uninstalled marketplace theme takes effect immediately.
        Self::apply_palette_tokens(&pal, cx);
        cx.refresh_windows();
        self.toast_msg = format!("Applied theme: {}", pal.name);
        self.sync_logs_and_problems(window, cx);
    }

    fn handle_install(&mut self, manifest: PackageManifest, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = self.store.update(cx, |st, cx| { let out = st.install_manifest(manifest); cx.notify(); out });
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
            if let Ok(ref removed) = r { st.push_log(format!("Uninstalled: {}", removed.join(", "))); }
            cx.notify();
            r
        });
        match res {
            Ok(removed) => {
                self.uninstall_prompt = None;
                self.toast_msg = format!("Uninstalled {}", removed.join(", "));
                self.open_sidebar_container("extensions".to_string(), window, cx);
            }
            Err(andclient_core::InstallError::HasDependents(ext_id, deps)) => self.uninstall_prompt = Some((ext_id, deps)),
            Err(e) => self.toast_msg = e.to_string(),
        }
        self.sync_logs_and_problems(window, cx);
        cx.notify();
    }

    fn handle_toggle_enabled(&mut self, id: String, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let res = self.store.update(cx, |st, cx| {
            let r = st.registry.set_enabled(&id, enabled);
            if r.is_ok() { st.push_log(format!("{} package '{}'", if enabled { "Enabled" } else { "Disabled" }, id)); }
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
        self.close_popovers();
        match handler {
            "new-connection" => self.open_new_conn_modal(None, cx),
            "open-sql" => self.open_sql_tab(window, cx),
            "open-api" => self.open_api_tab(window, cx),
            "open-mcp" => self.open_mcp_tab(window, cx),
            "open-terminal" => self.open_terminal_tab(window, cx),
            "create-sample-sqlite" => self.handle_sample_sqlite(window, cx),
            "refresh-schemas" => {
                if let Some(cid) = self.store.read(cx).active_connection_id.clone() {
                    let _ = self.store.update(cx, |st, cx| { let _ = st.refresh_tables(&cid); cx.notify(); });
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
            "open-workbench" if owner_id == "ext-terminal" || owner_id == "driver-pty-shell" => {
                self.open_terminal_tab(window, cx);
            }
            _ => {
                if let Some(m) = self.store.read(cx).find_catalog_manifest(owner_id) {
                    self.open_ext_workbench_tab(m, window, cx);
                }
            }
        }
    }

    fn handle_sample_sqlite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let res = self.store.update(cx, |st, cx| { let r = st.create_and_select_sample_sqlite(); cx.notify(); r });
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
        let installed: Vec<_> = self.store.read(cx).registry.installed_drivers_for_slot("database").into_iter().filter_map(|p| p.manifest.engine_kind().map(|_| p.manifest.id.clone())).collect();
        if let Some(did) = initial_driver_id { self.conn_driver_id = did; }
        else if let Some(first) = installed.first() { self.conn_driver_id = first.clone(); }
        self.conn_modal_open = true;
        self.conn_modal_msg.clear();
        cx.notify();
    }

    fn focus_existing_center_tab(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(&pid) = self.open_tabs.get(key) else {
            return false;
        };
        let exists = self
            .dock_area
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|t| t.find_panel_node(pid))
            .is_some();
        if exists {
            self.dock_area.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
            self.store.update(cx, |st, _| st.focused_pane = "center".into());
            cx.notify();
            true
        } else {
            self.open_tabs.remove(key);
            false
        }
    }

    fn cycle_center_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<PanelId> = self
            .dock_area
            .read(cx)
            .layout(DockPlacement::Center)
            .map(|t| t.panels().collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let next = if forward {
            (self.center_cycle_ix + 1) % ids.len()
        } else {
            (self.center_cycle_ix + ids.len() - 1) % ids.len()
        };
        self.center_cycle_ix = next;
        let pid = ids[next];
        self.dock_area.update(cx, |dock, cx| dock.select_panel(pid, window, cx));
        cx.notify();
    }

    fn open_table_tab(&mut self, conn_id: String, schema: String, table: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab_key = format!("table:{conn_id}:{schema}:{table}");
        if self.focus_existing_center_tab(&tab_key, window, cx) {
            self.toast_msg = format!("Focused {table}");
            return;
        }
        let panel = cx.new(|cx| TableBrowserPanel::new(self.store.clone(), conn_id, schema, table.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel);
        let pid = handle.panel_id(cx);
        self.open_tabs.insert(tab_key, pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        self.toast_msg = format!("Opened {table}");
        cx.notify();
    }

    fn open_sql_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| SqlConsolePanel::new(self.store.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel.clone());
        let pid = handle.panel_id(cx);
        self.sql_panel = Some(panel);
        self.open_tabs.insert("sql-console".into(), pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        cx.notify();
    }

    fn open_api_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_existing_center_tab("api-client", window, cx) { return; }
        let panel = cx.new(|cx| ApiClientPanel::new(self.store.clone(), window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel.clone());
        let pid = handle.panel_id(cx);
        self.api_client_panel = Some(panel);
        self.open_tabs.insert("api-client".into(), pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        cx.notify();
    }

    fn open_mcp_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_existing_center_tab("mcp-server", window, cx) { return; }
        let panel = cx.new(|cx| McpPanel::new(self.store.clone(), "center", window, cx));
        let handle = panel_handle(panel);
        let pid = handle.panel_id(cx);
        self.open_tabs.insert("mcp-server".into(), pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        cx.notify();
    }

    fn open_package_detail_tab(&mut self, manifest: PackageManifest, just_installed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tab_key = format!("pkg:{}", manifest.id);
        if !just_installed && self.focus_existing_center_tab(&tab_key, window, cx) {
            return;
        }
        let panel = cx.new(|cx| PackageDetailPanel::new(self.store.clone(), manifest, just_installed, window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel);
        let pid = handle.panel_id(cx);
        self.open_tabs.insert(tab_key, pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        cx.notify();
    }

    fn open_ext_workbench_tab(&mut self, manifest: PackageManifest, window: &mut Window, cx: &mut Context<Self>) {
        let tab_key = format!("wb:{}", manifest.id);
        if self.focus_existing_center_tab(&tab_key, window, cx) { return; }
        let panel = cx.new(|cx| ExtensionWorkbenchPanel::new(self.store.clone(), manifest, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel);
        let pid = handle.panel_id(cx);
        self.open_tabs.insert(tab_key, pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        cx.notify();
    }

    fn open_settings_tab(&mut self, section: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        if section.is_none() && self.focus_existing_center_tab("settings", window, cx) { return; }
        let panel = cx.new(|cx| SettingsPanel::new(self.store.clone(), section, window, cx));
        self._subs.push(cx.subscribe_in(&panel, window, Self::on_panel_event));
        let handle = panel_handle(panel);
        let pid = handle.panel_id(cx);
        self.open_tabs.insert("settings".into(), pid);
        self.dock_area.update(cx, |dock, cx| dock.add_panel_view(handle, DockPlacement::Center, None, window, cx));
        self.store.update(cx, |st, _| st.focused_pane = "center".into());
        cx.notify();
    }

    fn toggle_dock(&mut self, placement: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |dock, cx| dock.toggle_dock(placement, window, cx));
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.store.update(cx, |st, _| {
            let next = match st.prefs.theme_preset.as_str() {
                "Volcano Cobalt" => ("High Contrast", true, true),
                "High Contrast" => ("Daylight Cobalt", false, false),
                "Daylight Cobalt" => ("High Contrast Light", false, true),
                _ => ("Volcano Cobalt", true, false),
            };
            st.prefs.theme_preset = next.0.into();
            st.prefs.theme_name = next.0.into();
            st.prefs.dark_mode = next.1;
            st.prefs.high_contrast = next.2;
            st.prefs.active_theme_id = None;
            st.save_prefs();
        });
        self.sync_visual_prefs(window, cx);
    }

    fn apply_builtin_theme(&mut self, preset: &str, window: &mut Window, cx: &mut Context<Self>) {
        let spec = builtin_themes().iter().find(|t| t.name == preset);
        let (dark, hc) = spec.map(|s| (s.dark, s.high_contrast)).unwrap_or((true, false));
        self.store.update(cx, |st, _| {
            st.prefs.theme_preset = preset.to_string();
            st.prefs.theme_name = preset.to_string();
            st.prefs.dark_mode = dark;
            st.prefs.high_contrast = hc;
            st.prefs.active_theme_id = None;
            st.save_prefs();
        });
        self.toast_msg = format!("Theme: {preset}");
        self.sync_visual_prefs(window, cx);
    }

    fn build_profile_from_modal(&self, cx: &App) -> ConnProfile {
        let engine = self.store.read(cx).registry.find(&self.conn_driver_id).and_then(|p| p.manifest.engine_kind()).unwrap_or(EngineKind::Sqlite);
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
        let (dynamic_items, prefs, _focused_left) = {
            let st = self.store.read(cx);
            (
                st.registry.contributed_activities(ActivityLocation::Primary),
                st.prefs.clone(),
                st.focused_pane == "left",
            )
        };
        let left_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Left);
        let gapped = prefs.gapped_mode;
        let gap_half = if gapped { (prefs.dock_gap_px * 0.5).clamp(2.0, 8.0) } else { 0.0 };
        let radius = prefs.radius_px;
        let _ring_px = prefs.focus_ring_px;
        let border_col = cx.theme().border;
        let bg = cx.theme().sidebar;
        let active_box_col = cx.theme().ring;

        let mut rail_entries: Vec<(String, LucideIcon, String)> = vec![
            ("explorer".into(), LucideIcon::FolderTree, "Explorer — Workspace & Active Packages".into()),
            ("search".into(), LucideIcon::Search, "Search — Objects, Commands & Marketplace".into()),
            ("extensions".into(), LucideIcon::Blocks, "Extensions — Install Extensions, Drivers & Themes".into()),
        ];
        for entry in dynamic_items {
            rail_entries.push((entry.item.id, resolve_icon(&entry.item.icon), if entry.item.tooltip.is_empty() { entry.item.label } else { entry.item.tooltip }));
        }

        // Attached flush to Primary Side Bar as ONE unified rounded panel when open;
        // standalone rounded rail when the side bar is closed.
        div()
            .h_full()
            .when(gapped, |el| el.py(px(gap_half)).pl(px(gap_half)).when(!left_open, |e| e.pr(px(gap_half))))
            .bg(cx.theme().background)
            .child(
                v_flex()
                    .w(px(48.))
                    .h_full()
                    .bg(bg)
                    .when(left_open, |el| {
                        el.relative()
                            .when(gapped, |e| e.rounded_l(px(radius.clamp(0.0, 12.0))))
                            .border_t_1()
                            .border_l_1()
                            .border_b_1()
                            .border_color(border_col)
                            // Clean vertical separator between Activity Bar and extending Side Bar panel
                            .child(div().absolute().top_0().bottom_0().right_0().w(px(1.)).bg(border_col))
                    })
                    .when(!left_open, |el| {
                        el.when(gapped, |e| e.rounded(px(radius.clamp(0.0, 12.0))))
                            .border_1()
                            .border_color(border_col)
                    })
                    .overflow_hidden()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex().gap_2().items_center().children(rail_entries.into_iter().map(|(id, icon, tip)| {
                            let active = left_open && self.active_rail == id;
                            let key = id.clone();
                            div()
                                .size(px(36.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_1()
                                .border_color(if active { active_box_col } else { Hsla::from(rgba(0x00000000)) })
                                .when(!active, |el| {
                                    el.hover(|s| s.bg(cx.theme().muted.opacity(0.45)))
                                })
                                .child(
                                    Button::new(SharedString::from(format!("rail-{key}")))
                                        .icon(Icon::new(icon).text_color(if active { cx.theme().foreground } else { cx.theme().muted_foreground }))
                                        .tooltip(tip)
                                        .ghost()
                                        .small()
                                        .on_click(cx.listener(move |this, _, window, cx| this.click_activity_item(key.clone(), window, cx))),
                                )
                        })),
                    )
                    .child(
                        v_flex().gap_1p5().items_center()
                            .child(Button::new("rail-term").icon(Icon::new(LucideIcon::SquareTerminal).text_color(cx.theme().muted_foreground)).tooltip("New Terminal (⌃`)").ghost().small().on_click(cx.listener(|this, _, window, cx| this.open_terminal_tab(window, cx))))
                            .child(Button::new("rail-theme").icon(Icon::new(if prefs.dark_mode { if prefs.high_contrast { LucideIcon::Sparkles } else { LucideIcon::Sun } } else { LucideIcon::Moon }).text_color(cx.theme().muted_foreground)).tooltip("Cycle Theme (⌘⇧L)").ghost().small().on_click(cx.listener(|this, _, window, cx| this.toggle_theme(window, cx))))
                            .child(Button::new("rail-gear").icon(Icon::new(LucideIcon::Settings).text_color(cx.theme().muted_foreground)).tooltip("Manage — Settings, Themes, Layout").ghost().small().on_click(cx.listener(|this, _, _, cx| {
                                this.menu_open = false;
                                this.customize_open = false;
                                this.gear_open = !this.gear_open;
                                cx.notify();
                            }))),
                    ),
            )
    }

    fn render_menu_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: &[(&'static str, &'static str, &'static str, LucideIcon)] = &[
            ("new_conn", "New Connection...", "⌘⇧N", LucideIcon::Plus),
            ("new_sql", "New SQL Console", "", LucideIcon::CodeXml),
            ("new_term", "New Terminal", "⌃`", LucideIcon::SquareTerminal),
            ("extensions", "Extensions & Drivers", "⌘⇧X", LucideIcon::Blocks),
            ("customize", "Customize Layout & Tabs...", "", LucideIcon::SlidersHorizontal),
            ("settings", "Settings", "⌘,", LucideIcon::Settings),
            ("theme", "Toggle Color Theme", "", LucideIcon::Palette),
        ];
        div()
            .id("menu-backdrop").absolute().inset_0()
            .on_click(cx.listener(|this, _, _, cx| { this.menu_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .absolute().top(px(38.)).left(px(56.)).w(px(268.))
                    .bg(cx.theme().popover).border_1().border_color(cx.theme().border).rounded_lg().shadow_lg().p_1p5().gap_0p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(items.iter().map(|(id, label, shortcut, icon)| {
                        let k = *id;
                        h_flex()
                            .id(SharedString::from(format!("mnu-{k}")))
                            .px_2p5().py_1p5().gap_2().rounded_md().items_center().justify_between().cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_active))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.menu_open = false;
                                match k {
                                    "new_conn" => this.open_new_conn_modal(None, cx),
                                    "new_sql" => this.open_sql_tab(window, cx),
                                    "new_term" => this.open_terminal_tab(window, cx),
                                    "extensions" => this.open_sidebar_container("extensions".into(), window, cx),
                                    "customize" => { this.customize_open = true; cx.notify(); }
                                    "settings" => this.open_settings_tab(None, window, cx),
                                    "theme" => this.toggle_theme(window, cx),
                                    _ => {}
                                }
                            }))
                            .child(h_flex().gap_2().items_center().child(Icon::new(icon.clone()).xsmall().text_color(cx.theme().muted_foreground)).child(div().text_xs().text_color(cx.theme().foreground).child(*label)))
                            .when(!shortcut.is_empty(), |r| r.child(div().px_1().rounded_sm().bg(cx.theme().background).border_1().border_color(cx.theme().border).text_xs().text_color(cx.theme().muted_foreground).child(*shortcut)))
                    })),
            )
    }

    fn render_gear_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let items: &[(&'static str, &'static str, &'static str, LucideIcon)] = &[
            ("palette", "Command Palette...", "⌘⇧P", LucideIcon::Command),
            ("settings", "Settings", "⌘,", LucideIcon::Settings),
            ("extensions", "Extensions", "⌘⇧X", LucideIcon::Blocks),
            ("themes", "Color Themes", "⌘K ⌘T", LucideIcon::Palette),
            ("customize", "Layout Density & Rounding", "", LucideIcon::SlidersHorizontal),
            ("term", "New Terminal", "⌃`", LucideIcon::SquareTerminal),
        ];
        div()
            .id("gear-backdrop").absolute().inset_0()
            .on_click(cx.listener(|this, _, _, cx| { this.gear_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .absolute().bottom(px(34.)).left(px(52.)).w(px(268.))
                    .bg(cx.theme().popover).border_1().border_color(cx.theme().border).rounded_lg().shadow_lg().p_1p5().gap_0p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(items.iter().map(|(id, label, sc, icon)| {
                        let k = *id;
                        h_flex()
                            .id(SharedString::from(format!("gr-{k}")))
                            .px_2p5().py_1p5().gap_2().rounded_md().items_center().justify_between().cursor_pointer()
                            .hover(|s| s.bg(cx.theme().list_active))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.gear_open = false;
                                match k {
                                    "palette" => { this.palette_open = true; cx.notify(); }
                                    "settings" => this.open_settings_tab(None, window, cx),
                                    "extensions" => this.open_sidebar_container("extensions".into(), window, cx),
                                    "themes" => this.open_settings_tab(Some("themes".into()), window, cx),
                                    "customize" => { this.customize_open = true; cx.notify(); }
                                    "term" => this.open_terminal_tab(window, cx),
                                    _ => {}
                                }
                            }))
                            .child(h_flex().gap_2().items_center().child(Icon::new(icon.clone()).xsmall().text_color(cx.theme().muted_foreground)).child(div().text_xs().text_color(cx.theme().foreground).child(*label)))
                            .when(!sc.is_empty(), |r| r.child(div().text_xs().text_color(cx.theme().muted_foreground).child(*sc)))
                    })),
            )
    }

    fn render_customize_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = self.store.read(cx).prefs.clone();
        let left_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Left);
        let bottom_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Bottom);
        let right_open = self.dock_area.read(cx).is_dock_open(DockPlacement::Right);

        div()
            .id("cust-backdrop").absolute().inset_0()
            .on_click(cx.listener(|this, _, _, cx| { this.customize_open = false; cx.notify(); }))
            .child(
                v_flex()
                    .absolute().top(px(40.)).right(px(16.)).w(px(360.))
                    .bg(cx.theme().popover).border_1().border_color(cx.theme().ring).rounded_lg().shadow_lg().p_4().gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child("Customize Layout & Look"))
                        .child(Button::new("cu-x").icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(|this, _, _, cx| { this.customize_open = false; cx.notify(); }))))
                    .child(v_flex().gap_1p5()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(cx.theme().muted_foreground).child("VISIBILITY"))
                        .child(Switch::new("cu-act").checked(prefs.show_activity_bar).label("Activity Bar").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.show_activity_bar = *c; st.save_prefs(); }); cx.notify(); })))
                        .child(Switch::new("cu-left").checked(left_open).label("Primary Side Bar").on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Left, window, cx))))
                        .child(Switch::new("cu-bot").checked(bottom_open).label("Bottom Panel & Terminal").on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx))))
                        .child(Switch::new("cu-right").checked(right_open).label("Secondary Inspector").on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Right, window, cx))))
                        .child(Switch::new("cu-stat").checked(prefs.show_status_bar).label("Status Bar").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.show_status_bar = *c; st.save_prefs(); }); cx.notify(); }))))
                    .child(v_flex().gap_1p5()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(cx.theme().muted_foreground).child("PANEL GAPS, ROUNDING & VOLCANO TABS"))
                        .child(Switch::new("cu-gap-on").checked(prefs.gapped_mode).label("Outer panel gaps").on_click(cx.listener(|this, c, window, cx| { this.store.update(cx, |st, _| { st.prefs.gapped_mode = *c; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))
                        .child(Switch::new("cu-volc").checked(prefs.volcano_tabs).label("Curved volcano active tabs").on_click(cx.listener(|this, c, window, cx| { this.store.update(cx, |st, _| { st.prefs.volcano_tabs = *c; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))
                        .child(v_flex().gap_1().w_full()
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Color Theme (10 built-in):"))
                            .child(h_flex().gap_1().flex_wrap().children(builtin_themes().iter().map(|spec| {
                                let name = spec.name;
                                let active = prefs.active_theme_id.is_none() && prefs.theme_preset.eq_ignore_ascii_case(name);
                                let short = match name {
                                    "Volcano Cobalt" => "Cobalt",
                                    "High Contrast" => "HC Dark",
                                    "High Contrast Light" => "HC Light",
                                    "Daylight Cobalt" => "Daylight",
                                    "Obsidian Violet" => "Violet",
                                    "Nordic Frost" => "Nordic",
                                    "Forest Slate" => "Forest",
                                    "Solarized Amber" => "Solarized",
                                    "Rose Quartz" => "Rose",
                                    "Midnight Graphite" => "Graphite",
                                    other => other,
                                };
                                Button::new(SharedString::from(format!("cut-{name}")))
                                    .label(short)
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_builtin_theme(name, window, cx);
                                    }))
                            }))))
                        .child(h_flex().gap_1().items_center().flex_wrap().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Panel Gap:"))
                            .children([0.0f32, 2.0, 4.0, 6.0, 8.0].into_iter().map(|g| Button::new(SharedString::from(format!("cug-{g}"))).label(format!("{g:.0}")).small().when((prefs.dock_gap_px - g).abs() < 0.1, |b| b.primary()).on_click(cx.listener(move |this, _, window, cx| { this.store.update(cx, |st, _| { st.prefs.dock_gap_px = g; st.prefs.gapped_mode = g > 0.0; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))))
                        .child(h_flex().gap_1().items_center().flex_wrap().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Rounding (panels + tabs):"))
                            .children([0.0f32, 4.0, 6.0, 8.0, 12.0, 16.0].into_iter().map(|r| Button::new(SharedString::from(format!("cur-{r}"))).label(format!("{r:.0}")).small().when((prefs.radius_px - r).abs() < 0.1, |b| b.primary()).on_click(cx.listener(move |this, _, window, cx| { this.store.update(cx, |st, _| { st.prefs.radius_px = r; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))))
                        .child(h_flex().gap_1().items_center().flex_wrap().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Focus Ring:"))
                            .children([0.0f32, 1.0, 1.5, 2.0].into_iter().map(|w| Button::new(SharedString::from(format!("cuw-{w}"))).label(format!("{w}")).small().when((prefs.focus_ring_px - w).abs() < 0.1, |b| b.primary()).on_click(cx.listener(move |this, _, window, cx| { this.store.update(cx, |st, _| { st.prefs.focus_ring_px = w; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))))
                        .child(h_flex().gap_1().items_center().flex_wrap().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Density:"))
                            .children([DensityPreset::Compact, DensityPreset::Normal, DensityPreset::Relaxed].into_iter().map(|d| Button::new(SharedString::from(format!("cud-{d:?}"))).label(format!("{d:?}")).small().when(prefs.density == d, |b| b.primary()).on_click(cx.listener(move |this, _, window, cx| { this.store.update(cx, |st, _| { st.prefs.density = d; st.save_prefs(); }); this.sync_visual_prefs(window, cx); })))))),
            )
    }

    fn render_palette_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.palette_query.trim().to_ascii_lowercase();
        let mut entries: Vec<(String, String, String, LucideIcon, String, String, String)> = vec![
            ("core-term".into(), "Terminal: Open New Terminal".into(), "⌃`".into(), LucideIcon::SquareTerminal, "open-terminal".into(), String::new(), String::new()),
            ("core-ext".into(), "Extensions: Browse & Install Packages".into(), "⌘⇧X".into(), LucideIcon::Blocks, "sidebar".into(), "extensions".into(), String::new()),
            ("core-cust".into(), "View: Customize Layout, Gaps & Volcano Tabs".into(), String::new(), LucideIcon::SlidersHorizontal, "customize".into(), String::new(), String::new()),
            ("core-settings".into(), "Preferences: Open Settings".into(), "⌘,".into(), LucideIcon::Settings, "open-settings".into(), String::new(), String::new()),
            ("core-theme".into(), "Appearance: Cycle Dark / High Contrast / Light Theme".into(), "⌘⇧L".into(), LucideIcon::Moon, "toggle-theme".into(), String::new(), String::new()),
            ("core-left".into(), "View: Toggle Primary Side Bar".into(), "⌘B".into(), LucideIcon::PanelLeft, "dock-left".into(), String::new(), String::new()),
            ("core-bottom".into(), "View: Toggle Bottom Panel".into(), "⌘J".into(), LucideIcon::PanelBottom, "dock-bottom".into(), String::new(), String::new()),
            ("core-right".into(), "View: Toggle Secondary Inspector".into(), "⌘⇧B".into(), LucideIcon::PanelRight, "dock-right".into(), String::new(), String::new()),
        ];
        for spec in builtin_themes() {
            entries.push((
                format!("theme-{}", spec.name),
                format!("Color Theme: {}", spec.name),
                String::new(),
                LucideIcon::Palette,
                "apply-builtin-theme".into(),
                spec.name.to_string(),
                String::new(),
            ));
        }
        for c in self.store.read(cx).registry.contributed_commands() {
            entries.push((
                c.command.id,
                format!("{}: {}", if c.command.category.is_empty() { c.owner_name } else { c.command.category }, c.command.title),
                c.command.shortcut,
                resolve_icon(&c.command.icon),
                c.command.handler,
                c.command.target,
                c.owner_id,
            ));
        }
        let hits: Vec<_> = entries.into_iter().filter(|(_, label, ..)| q.is_empty() || label.to_ascii_lowercase().contains(&q)).take(14).collect();
        let hit_len = hits.len();
        let sel_ix = if hit_len == 0 { 0 } else { self.palette_selected_ix.min(hit_len - 1) };
        let hits_for_key: Vec<(String, String, String)> = hits.iter().map(|(_, _, _, _, h, t, o)| (h.clone(), t.clone(), o.clone())).collect();

        div()
            .id("palette-backdrop").absolute().inset_0().bg(hsla(0., 0., 0., 0.50)).flex().justify_center().pt(px(64.))
            .on_click(cx.listener(|this, _, _, cx| { this.palette_open = false; cx.notify(); }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "down" if hit_len > 0 => {
                        this.palette_selected_ix = (this.palette_selected_ix + 1) % hit_len;
                        cx.notify();
                    }
                    "up" if hit_len > 0 => {
                        this.palette_selected_ix = (this.palette_selected_ix + hit_len - 1) % hit_len;
                        cx.notify();
                    }
                    "escape" => {
                        this.palette_open = false;
                        cx.notify();
                    }
                    "enter" if !hits_for_key.is_empty() => {
                        let (handler, target, owner) = hits_for_key[sel_ix].clone();
                        this.palette_open = false;
                        match handler.as_str() {
                            "sidebar" => this.open_sidebar_container(target, window, cx),
                            "customize" => { this.customize_open = true; }
                            "toggle-theme" => this.toggle_theme(window, cx),
                            "apply-builtin-theme" => this.apply_builtin_theme(&target, window, cx),
                            "dock-left" => this.toggle_dock(DockPlacement::Left, window, cx),
                            "dock-bottom" => this.toggle_dock(DockPlacement::Bottom, window, cx),
                            "dock-right" => this.toggle_dock(DockPlacement::Right, window, cx),
                            other => this.execute_command(other, &target, &owner, window, cx),
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                v_flex()
                    .w(px(620.)).max_h(px(480.)).bg(cx.theme().popover).border_1().border_color(cx.theme().border).rounded_lg().shadow_lg().overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div().p_2().child(
                            h_flex()
                                .h(px(36.))
                                .px_2p5()
                                .gap_2()
                                .rounded(px(control_radius(self.store.read(cx).prefs.radius_px)))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().input)
                                .items_center()
                                .child(Icon::new(LucideIcon::Search).small().text_color(cx.theme().muted_foreground))
                                .child(div().flex_1().min_w_0().child(Input::new(&self.palette_input).appearance(false).focus_bordered(false).small())),
                        ),
                    )
                    .child(
                        v_flex().id("pal-scroll").overflow_y_scroll().max_h(px(360.)).px_1p5().pb_2().gap_0p5().children(hits.into_iter().enumerate().map(|(ix, (id, label, sc, icon, handler, target, owner))| {
                            let is_sel = ix == sel_ix;
                            h_flex()
                                .id(SharedString::from(format!("pal-{id}")))
                                .px_3().py_1p5().gap_2().rounded_md().items_center().justify_between().cursor_pointer()
                                .when(is_sel, |el| el.bg(cx.theme().list_active))
                                .hover(|s| s.bg(cx.theme().list_active))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.palette_open = false;
                                    match handler.as_str() {
                                        "sidebar" => this.open_sidebar_container(target.clone(), window, cx),
                                        "customize" => { this.customize_open = true; }
                                        "toggle-theme" => this.toggle_theme(window, cx),
                                        "apply-builtin-theme" => this.apply_builtin_theme(&target, window, cx),
                                        "dock-left" => this.toggle_dock(DockPlacement::Left, window, cx),
                                        "dock-bottom" => this.toggle_dock(DockPlacement::Bottom, window, cx),
                                        "dock-right" => this.toggle_dock(DockPlacement::Right, window, cx),
                                        other => this.execute_command(other, &target, &owner, window, cx),
                                    }
                                    cx.notify();
                                }))
                                .child(h_flex().gap_2().items_center().child(Icon::new(icon).small().text_color(Hsla::from(rgba(0x60a5faff)))).child(div().text_sm().text_color(cx.theme().foreground).child(label)))
                                .when(!sc.is_empty(), |r| r.child(div().px_1p5().py_0p5().rounded_sm().bg(cx.theme().background).border_1().border_color(cx.theme().border).text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().muted_foreground).child(sc)))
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
            .id("dep-backdrop").absolute().inset_0().bg(hsla(0., 0., 0., 0.55)).flex().items_center().justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.dep_denial = None; cx.notify(); }))
            .child(
                v_flex().w(px(520.)).bg(cx.theme().popover).border_1().border_color(warn).rounded_lg().shadow_lg().p_5().gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(h_flex().gap_2().items_center().child(Icon::new(LucideIcon::TriangleAlert).text_color(warn)).child(div().text_lg().font_weight(FontWeight::BOLD).child("Required Extension Missing")))
                    .child(div().text_sm().child(format!("Direct install of '{}' ({}) was denied because '{}' ({}) is not installed.", drv_manifest.name, drv_manifest.id, req_name, req_id)))
                    .child(h_flex().justify_end().gap_2()
                        .child(Button::new("dep-cancel").label("Cancel").ghost().small().on_click(cx.listener(|this, _, _, cx| { this.dep_denial = None; cx.notify(); })))
                        .when_some(req_manifest, |row, rm| {
                            let rm_only = rm.clone();
                            let rm_both = rm;
                            let drv_both = drv_manifest.clone();
                            row.child(Button::new("dep-inst-ext").label(format!("Install {req_name}")).small().on_click(cx.listener(move |this, _, window, cx| { this.dep_denial = None; this.handle_install(rm_only.clone(), window, cx); })))
                                .child(Button::new("dep-inst-both").icon(LucideIcon::Download).label("Install Both").primary().small().on_click(cx.listener(move |this, _, window, cx| {
                                    this.dep_denial = None;
                                    this.handle_install(rm_both.clone(), window, cx);
                                    if this.store.read(cx).registry.is_enabled(&rm_both.id) {
                                        this.handle_install(drv_both.clone(), window, cx);
                                    }
                                })))
                        })),
            )
    }

    fn render_uninstall_prompt(&self, ext_id: &str, deps: &[String], cx: &mut Context<Self>) -> impl IntoElement {
        let id = ext_id.to_string();
        div()
            .id("un-backdrop").absolute().inset_0().bg(hsla(0., 0., 0., 0.55)).flex().items_center().justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.uninstall_prompt = None; cx.notify(); }))
            .child(
                v_flex().w(px(480.)).bg(cx.theme().popover).border_1().border_color(cx.theme().warning).rounded_lg().shadow_lg().p_5().gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().text_lg().font_weight(FontWeight::BOLD).child("Dependent Drivers Installed"))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(format!("Extension '{ext_id}' is required by: {}. Remove all dependent drivers?", deps.join(", "))))
                    .child(h_flex().justify_end().gap_2()
                        .child(Button::new("un-cancel").label("Cancel").ghost().small().on_click(cx.listener(|this, _, _, cx| { this.uninstall_prompt = None; cx.notify(); })))
                        .child(Button::new("un-cascade").label("Uninstall All").primary().small().on_click(cx.listener(move |this, _, window, cx| this.handle_uninstall(id.clone(), true, window, cx))))),
            )
    }

    fn render_connection_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let installed_drivers: Vec<PackageManifest> = self.store.read(cx).registry.installed_drivers_for_slot("database").into_iter().filter_map(|p| p.manifest.engine_kind().map(|_| p.manifest.clone())).collect();
        let selected_engine = self.store.read(cx).registry.find(&self.conn_driver_id).and_then(|p| p.manifest.engine_kind()).unwrap_or(EngineKind::Sqlite);
        let is_sqlite = selected_engine == EngineKind::Sqlite;
        let is_url = matches!(selected_engine, EngineKind::Clickhouse | EngineKind::HttpApi);
        let ctrl_sz = control_size(self.store.read(cx).prefs.density);

        div()
            .id("conn-backdrop").absolute().inset_0().bg(hsla(0., 0., 0., 0.55)).flex().items_center().justify_center()
            .on_click(cx.listener(|this, _, _, cx| { this.conn_modal_open = false; cx.notify(); }))
            .child(
                v_flex().w(px(580.)).bg(cx.theme().popover).border_1().border_color(cx.theme().ring).rounded_lg().shadow_lg().p_5().gap_3p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_lg().font_weight(FontWeight::BOLD).child("New Connection (Installed Drivers)"))
                        .child(Button::new("cm-close").icon(LucideIcon::X).ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| { this.conn_modal_open = false; cx.notify(); }))))
                    .child(h_flex().gap_1p5().flex_wrap()
                        .children(installed_drivers.into_iter().map(|dm| {
                            let did = dm.id.clone();
                            let eng = dm.engine_kind().unwrap_or(EngineKind::Sqlite);
                            Button::new(SharedString::from(format!("cm-drv-{did}"))).icon(resolve_icon(dm.display_icon())).label(dm.name).with_size(ctrl_sz).when(self.conn_driver_id == did, |b| b.primary())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.conn_driver_id = did.clone();
                                    if let Some(port) = eng.default_port() { this.conn_port_in.update(cx, |i, cx| i.set_value(port.to_string(), window, cx)); }
                                    cx.notify();
                                }))
                        }))
                        .child(Button::new("cm-get-more").icon(LucideIcon::Download).label("Get Drivers").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| { this.conn_modal_open = false; this.open_sidebar_container("extensions".into(), window, cx); }))))
                    .child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Display Name")).child(Input::new(&self.conn_name_in).focus_bordered(false).with_size(ctrl_sz)))
                    .when(is_sqlite, |el| el.child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("SQLite File Path")).child(Input::new(&self.conn_file_in).focus_bordered(false).with_size(ctrl_sz))))
                    .when(is_url, |el| el.child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Endpoint URL")).child(Input::new(&self.conn_url_in).focus_bordered(false).with_size(ctrl_sz))))
                    .when(!is_sqlite && !is_url, |el| {
                        el.child(h_flex().gap_2p5()
                            .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Host")).child(Input::new(&self.conn_host_in).focus_bordered(false).with_size(ctrl_sz)))
                            .child(v_flex().w(px(120.)).gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Port")).child(Input::new(&self.conn_port_in).focus_bordered(false).with_size(ctrl_sz))))
                        .child(h_flex().gap_2p5()
                            .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Database")).child(Input::new(&self.conn_db_in).focus_bordered(false).with_size(ctrl_sz)))
                            .child(v_flex().flex_1().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Username")).child(Input::new(&self.conn_user_in).focus_bordered(false).with_size(ctrl_sz))))
                        .child(v_flex().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child("Password")).child(Input::new(&self.conn_pass_in).focus_bordered(false).with_size(ctrl_sz)))
                    })
                    .child(h_flex().gap_4()
                        .child(Switch::new("cm-tls").checked(self.conn_tls).label("TLS").on_click(cx.listener(|this, c, _, cx| { this.conn_tls = *c; cx.notify(); })))
                        .child(Switch::new("cm-ro").checked(self.conn_read_only).label("Read-only guardrail").on_click(cx.listener(|this, c, _, cx| { this.conn_read_only = *c; cx.notify(); }))))
                    .when(!self.conn_modal_msg.is_empty(), |el| el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(self.conn_modal_msg.clone())))
                    .child(h_flex().justify_end().gap_2()
                        .child(Button::new("cm-test").label("Test Connection").small().on_click(cx.listener(|this, _, _, cx| {
                            let profile = this.build_profile_from_modal(cx);
                            let hub = this.store.read(cx).hub.clone();
                            this.conn_modal_msg = match hub.ping(&profile) { Ok(ms) => format!("Connected in {ms} ms"), Err(e) => format!("Failed: {e}") };
                            cx.notify();
                        })))
                        .child(Button::new("cm-save").label("Save & Connect").primary().small().on_click(cx.listener(|this, _, window, cx| {
                            let profile = this.build_profile_from_modal(cx);
                            let pid = profile.id.clone();
                            let res = this.store.update(cx, |st, cx| {
                                st.connections.push(profile);
                                st.save_connections();
                                let r = st.connect_session(&pid);
                                cx.notify();
                                r
                            });
                            this.sync_logs_and_problems(window, cx);
                            match res {
                                Ok(n) => {
                                    this.conn_modal_open = false;
                                    this.toast_msg = format!("Saved & connected ({n} objects)");
                                }
                                Err(e) => {
                                    this.conn_modal_msg = format!("Saved profile, but connection failed: {e}");
                                    this.toast_msg = format!("Saved (connect failed: {e})");
                                }
                            }
                            cx.notify();
                        })))),
            )
    }
}

impl Render for WorkbenchShell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(left_px) = self.dock_area.read(cx).dock_size(DockPlacement::Left) {
            let w: f32 = left_px.into();
            if (self.store.read(cx).left_panel_width - w).abs() > 1.0 {
                self.store.update(cx, |st, _| st.left_panel_width = w);
            }
        }
        let (active_label, active_conn_sess, engine_tag, _eng_fg, _eng_bg, active_sess, keymap_label, counts, left_status, right_status, rss_mb, prefs) = {
            let st = self.store.read(cx);
            let conn = st.active_connection();
            let conn_sess = conn.map(|c| st.active_session_count(&c.id)).unwrap_or(0);
            let (tag, tfg, tbg) = conn.map(|c| engine_badge(c.engine)).unwrap_or(("NONE", cx.theme().muted_foreground, cx.theme().secondary));
            (
                conn.map(|c| c.name.clone()).unwrap_or_else(|| "No Connection".into()),
                conn_sess,
                tag,
                tfg,
                tbg,
                st.total_active_sessions(),
                st.prefs.keymap.label(),
                st.registry.counts(),
                st.registry.contributed_status_items("left"),
                st.registry.contributed_status_items("right"),
                process_rss_mb(),
                st.prefs.clone(),
            )
        };
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let ok_col = cx.theme().success;
        let danger_col = cx.theme().danger;
        let _rss_col = if rss_mb <= 200.0 { ok_col } else { danger_col };
        let _ctrl_sz = control_size(prefs.density);

        v_flex()
            .size_full()
            .overflow_hidden()
            .relative()
            .bg(cx.theme().background)
            .on_action(cx.listener(|this, _: &OpenPalette, _, cx| {
                this.close_popovers();
                this.palette_selected_ix = 0;
                this.palette_open = !this.palette_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenNewConnection, _, cx| this.open_new_conn_modal(None, cx)))
            .on_action(cx.listener(|this, _: &OpenNewTerminal, window, cx| this.open_terminal_tab(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings_tab(None, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle_center_tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| this.cycle_center_tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &CancelOverlay, _, cx| {
                this.close_popovers();
                this.palette_open = false;
                this.conn_modal_open = false;
                this.dep_denial = None;
                this.uninstall_prompt = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenExtensions, window, cx| this.open_sidebar_container("extensions".into(), window, cx)))
            .on_action(cx.listener(|this, _: &ToggleLeftDock, window, cx| this.toggle_dock(DockPlacement::Left, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleBottomDock, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRightDock, window, cx| this.toggle_dock(DockPlacement::Right, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleThemeMode, window, cx| this.toggle_theme(window, cx)))
            .child(
                TitleBar::new().h(px(34.)).child(
                    h_flex()
                        .flex_1().items_center().justify_between().pr_3().gap_3()
                        .child(
                            h_flex().gap_1p5().items_center()
                                .child(Button::new("tb-menu").icon(LucideIcon::Menu).tooltip("Application Menu").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                    this.customize_open = false; this.gear_open = false; this.menu_open = !this.menu_open; cx.notify();
                                })))
                                .child(Icon::new(LucideIcon::Layers).xsmall().text_color(muted))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().foreground).child("andclient")),
                        )
                        // Clean centered command palette bar with unified control rounding
                        .child(
                            h_flex()
                                .id("tb-cmd-center")
                                .h(px(24.)).px_3().gap_2().rounded(px(control_radius(prefs.radius_px))).bg(cx.theme().background).border_1().border_color(border)
                                .min_w(px(340.)).max_w(px(520.)).flex_1().cursor_pointer().items_center().justify_center()
                                .hover(|s| s.border_color(cx.theme().ring))
                                .on_click(cx.listener(|this, _, _, cx| { this.close_popovers(); this.palette_selected_ix = 0; this.palette_open = true; cx.notify(); }))
                                .child(Icon::new(LucideIcon::Search).xsmall().text_color(muted))
                                .child(div().text_xs().text_color(muted).child("Search commands, tables, or extensions..."))
                                .child(div().text_xs().text_color(muted).child("⌘P")),
                        )
                        .child(
                            h_flex().gap_1().items_center()
                                .child(Button::new("tb-cust").icon(LucideIcon::SlidersHorizontal).tooltip("Customize Layout, Gaps, Rounding & Tabs").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                    this.menu_open = false; this.gear_open = false; this.customize_open = !this.customize_open; cx.notify();
                                })))
                                .child(Button::new("tb-left").icon(LucideIcon::PanelLeft).tooltip("Toggle Primary Side Bar (⌘B)").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Left, window, cx))))
                                .child(Button::new("tb-bottom").icon(LucideIcon::PanelBottom).tooltip("Toggle Bottom Panel (⌘J)").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Bottom, window, cx))))
                                .child(Button::new("tb-right").icon(LucideIcon::PanelRight).tooltip("Toggle Secondary Panel (⌘⇧B)").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| this.toggle_dock(DockPlacement::Right, window, cx)))),
                        ),
                ),
            )
            .child(
                h_flex().flex_1().min_h_0().overflow_hidden()
                    .when(prefs.show_activity_bar, |el| el.child(self.render_activity_bar(cx)))
                    .child(div().flex_1().min_w_0().h_full().overflow_hidden().child(self.dock_area.clone())),
            )
            .when(prefs.show_status_bar, |el| {
                el.child(
                    StatusBar::new()
                        .flex_none()
                        .h(px(24.))
                        .left(
                            h_flex().gap_3().items_center()
                                .child(h_flex().gap_1p5().items_center()
                                    .child(div().size(px(6.)).rounded_full().bg(if active_conn_sess > 0 { cx.theme().foreground } else { muted }))
                                    .child(div().text_xs().text_color(cx.theme().foreground).child(format!("{engine_tag} · {active_label}"))))
                                .child(div().text_xs().text_color(muted).child(format!("Sessions: {active_sess}")))
                                .children(left_status.into_iter().map(|s| div().text_xs().text_color(muted).child(s.item.text)))
                                .child(div().text_xs().text_color(muted).child(self.toast_msg.clone())),
                        )
                        .right(
                            h_flex().gap_3().items_center()
                                .children(right_status.into_iter().map(|s| div().text_xs().text_color(muted).child(s.item.text)))
                                .child(div().text_xs().text_color(muted).child(format!("{} ext · {} drv · {} thm", counts.0, counts.1, counts.2)))
                                .child(div().text_xs().text_color(muted).child(format!("Keymap: {keymap_label}")))
                                .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(if rss_mb <= 200.0 { muted } else { danger_col }).child(format!("MEM {rss_mb:.1}/200 MB")))
                                .child(div().text_xs().text_color(muted).child(format!("v{}", env!("CARGO_PKG_VERSION")))),
                        ),
                )
            })
            .when(self.menu_open, |el| el.child(self.render_menu_popover(cx)))
            .when(self.gear_open, |el| el.child(self.render_gear_popover(cx)))
            .when(self.customize_open, |el| el.child(self.render_customize_popover(cx)))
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
                "active_sessions": store.total_active_sessions(),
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
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
            KeyBinding::new("ctrl-`", OpenNewTerminal, None),
            KeyBinding::new("cmd-shift-x", OpenExtensions, None),
            KeyBinding::new("ctrl-shift-x", OpenExtensions, None),
            KeyBinding::new("cmd-shift-n", OpenNewConnection, None),
            KeyBinding::new("ctrl-shift-n", OpenNewConnection, None),
            KeyBinding::new("cmd-b", ToggleLeftDock, None),
            KeyBinding::new("ctrl-b", ToggleLeftDock, None),
            KeyBinding::new("cmd-j", ToggleBottomDock, None),
            KeyBinding::new("ctrl-j", ToggleBottomDock, None),
            KeyBinding::new("cmd-shift-b", ToggleRightDock, None),
            KeyBinding::new("ctrl-shift-b", ToggleRightDock, None),
            KeyBinding::new("cmd-shift-l", ToggleThemeMode, None),
            KeyBinding::new("ctrl-shift-l", ToggleThemeMode, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-shift-tab", PrevTab, None),
            KeyBinding::new("cmd-shift-]", NextTab, None),
            KeyBinding::new("cmd-shift-[", PrevTab, None),
            KeyBinding::new("shift-escape", ToggleZoom, None),
            KeyBinding::new("escape", CancelOverlay, None),
            KeyBinding::new("cmd-w", ClosePanel, None),
            KeyBinding::new("ctrl-w", ClosePanel, None),
        ]);

        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1420.), px(900.)), cx)),
            window_min_size: Some(size(px(880.), px(560.))),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(opts, cx, |window, cx| {
            let shell = cx.new(|cx| WorkbenchShell::new(window, cx));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
