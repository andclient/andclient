//! Shared workbench state: registry, live DB session pool tracker, full schema hierarchy cache,
//! Volcano Cobalt theme tokens, focus ring tracking, layout customization, logs, and marketplace sync.

use andclient_core::{
    ConnProfile, DatabaseSchemaInfo, DbSession, DensityPreset, InstallError, InstalledPackage,
    PackageManifest, QueryResult, RegistryState, ReleaseManifest, SessionState, TableInfo,
    ThemePalette, UiPreferences, config_dir, data_dir, load_json, process_rss_mb, save_json,
};
use andclient_drivers::{
    DriverHub, create_sample_sqlite_db, download_and_cache_package, fetch_marketplace_manifests,
    report_package_download,
};
use gpui_kit::component::{Size, Theme};
use gpui_kit::{App, Hsla, px, rgba};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum InspectorPayload {
    Cell { column: String, value: String, row_json: String },
    Message { title: String, body: String },
}

#[derive(Clone, Debug)]
pub struct DependencyDenial {
    pub driver: PackageManifest,
    pub required_extension_id: String,
    pub required_extension_name: String,
}

#[derive(Clone, Debug)]
pub enum InstallOutcome {
    Installed(InstalledPackage),
    MissingExtension(DependencyDenial),
    Failed(String),
}

pub fn parse_hex_color(raw: &str) -> Option<Hsla> {
    let s = raw.trim().trim_start_matches('#');
    let val = if s.len() == 6 {
        u32::from_str_radix(&format!("{s}ff"), 16).ok()?
    } else if s.len() == 8 {
        u32::from_str_radix(s, 16).ok()?
    } else {
        return None;
    };
    Some(rgba(val).into())
}

/// Maps DensityPreset to gpui-component control size (bigger, comfortable defaults).
pub fn control_size(density: DensityPreset) -> Size {
    match density {
        DensityPreset::Compact => Size::XSmall,
        DensityPreset::Normal => Size::Small,
        DensityPreset::Relaxed => Size::Medium,
    }
}

/// Maps DensityPreset to sidebar tree / list row height in pixels.
pub fn row_height_px(density: DensityPreset) -> f32 {
    match density {
        DensityPreset::Compact => 24.0,
        DensityPreset::Normal => 30.0,
        DensityPreset::Relaxed => 36.0,
    }
}

/// Mirrors Theme::colors onto Theme::tokens (used by Button::primary, TabBar, Dock, etc.)
/// and pushes updated colors/radii down to gpui-base scrollbars & handles.
pub fn sync_theme_tokens(cx: &mut App) {
    {
        let theme = Theme::global_mut(cx);
        let c = theme.colors;
        let t = &mut theme.tokens;
        t.background = c.background.into();
        t.foreground = c.foreground.into();
        t.border = c.border.into();
        t.input = c.input.into();
        t.ring = c.ring.into();
        t.primary = c.primary.into();
        t.primary_hover = c.primary_hover.into();
        t.primary_active = c.primary_active.into();
        t.primary_foreground = c.primary_foreground.into();
        t.secondary = c.secondary.into();
        t.secondary_hover = c.secondary_hover.into();
        t.secondary_active = c.secondary_active.into();
        t.secondary_foreground = c.secondary_foreground.into();
        t.muted = c.muted.into();
        t.muted_foreground = c.muted_foreground.into();
        t.accent = c.accent.into();
        t.accent_foreground = c.accent_foreground.into();
        t.popover = c.popover.into();
        t.popover_foreground = c.popover_foreground.into();
        t.sidebar = c.sidebar.into();
        t.sidebar_accent = c.sidebar_accent.into();
        t.sidebar_border = c.sidebar_border.into();
        t.sidebar_foreground = c.sidebar_foreground.into();
        t.sidebar_primary = c.sidebar_primary.into();
        t.sidebar_primary_foreground = c.sidebar_primary_foreground.into();
        t.title_bar = c.title_bar.into();
        t.title_bar_border = c.title_bar_border.into();
        t.status_bar = c.status_bar.into();
        t.status_bar_border = c.status_bar_border.into();
        t.button = c.button.into();
        t.button_hover = c.button_hover.into();
        t.button_active = c.button_active.into();
        t.button_foreground = c.button_foreground.into();
        t.button_primary = c.button_primary.into();
        t.button_primary_hover = c.button_primary_hover.into();
        t.button_primary_active = c.button_primary_active.into();
        t.button_primary_foreground = c.button_primary_foreground.into();
        t.button_secondary = c.button_secondary.into();
        t.button_secondary_hover = c.button_secondary_hover.into();
        t.button_secondary_active = c.button_secondary_active.into();
        t.button_secondary_foreground = c.button_secondary_foreground.into();
        t.tab_bar = c.tab_bar.into();
        t.tab = c.tab.into();
        t.tab_active = c.tab_active.into();
        t.tab_foreground = c.tab_foreground.into();
        t.tab_active_foreground = c.tab_active_foreground.into();
        t.list_active = c.list_active.into();
        t.list_active_border = c.list_active_border.into();
        t.list_hover = c.list_hover.into();
        t.selection = c.selection.into();
        t.table = c.table.into();
        t.table_even = c.table_even.into();
        t.table_head = c.table_head.into();
        t.table_head_foreground = c.table_head_foreground.into();
        t.table_hover = c.table_hover.into();
        t.table_active = c.table_active.into();
        t.table_active_border = c.table_active_border.into();
        t.table_row_border = c.table_row_border.into();
    }
    Theme::sync_base(cx);
}

/// Applies the rounded Midnight / Cobalt / High Contrast / Light workbench palette to ThemeColor + ThemeTokens.
/// Title Bar and Status Bar are intentionally borderless so the 4 outer panel cards float cleanly.
pub fn apply_workbench_theme(dark: bool, high_contrast: bool, radius_px: f32, cx: &mut App) {
    {
        let theme = Theme::global_mut(cx);
        theme.radius = px(radius_px);
        theme.radius_lg = px((radius_px * 1.25).max(radius_px));
        let c = &mut theme.colors;
        let transparent: Hsla = rgba(0x00000000).into();
        if high_contrast && dark {
            c.background = rgba(0x000000ff).into();
            c.title_bar = rgba(0x000000ff).into();
            c.title_bar_border = transparent;
            c.status_bar = rgba(0x000000ff).into();
            c.status_bar_border = transparent;
            c.sidebar = rgba(0x000000ff).into();
            c.sidebar_border = rgba(0x6fc3dfff).into();
            c.sidebar_accent = rgba(0x04395eff).into();
            c.sidebar_foreground = rgba(0xffffffff).into();
            c.sidebar_primary = rgba(0x2563ebff).into();
            c.sidebar_primary_foreground = rgba(0xffffffff).into();
            c.secondary = rgba(0x000000ff).into();
            c.secondary_hover = rgba(0x111827ff).into();
            c.secondary_active = rgba(0x04395eff).into();
            c.secondary_foreground = rgba(0xffffffff).into();
            c.popover = rgba(0x05070aff).into();
            c.popover_foreground = rgba(0xffffffff).into();
            c.border = rgba(0x6fc3dfff).into();
            c.input = rgba(0x6fc3dfff).into();
            c.foreground = rgba(0xffffffff).into();
            c.muted = rgba(0x0a1018ff).into();
            c.muted_foreground = rgba(0xd1d5dbff).into();
            c.primary = rgba(0x2563ebff).into();
            c.primary_hover = rgba(0x3b82f6ff).into();
            c.primary_active = rgba(0x1d4ed8ff).into();
            c.primary_foreground = rgba(0xffffffff).into();
            c.button = rgba(0x0c1118ff).into();
            c.button_hover = rgba(0x142438ff).into();
            c.button_active = rgba(0x04395eff).into();
            c.button_foreground = rgba(0xffffffff).into();
            c.button_primary = rgba(0x2563ebff).into();
            c.button_primary_hover = rgba(0x3b82f6ff).into();
            c.button_primary_active = rgba(0x1d4ed8ff).into();
            c.button_primary_foreground = rgba(0xffffffff).into();
            c.button_secondary = rgba(0x0c1118ff).into();
            c.button_secondary_hover = rgba(0x142438ff).into();
            c.button_secondary_active = rgba(0x04395eff).into();
            c.button_secondary_foreground = rgba(0xffffffff).into();
            c.accent = rgba(0x04395eff).into();
            c.accent_foreground = rgba(0xffffffff).into();
            c.ring = rgba(0xf59e0bff).into(); // crisp amber focus ring matching high-contrast active box
            c.selection = rgba(0x2563eb88).into();
            c.list_active = rgba(0x04395eff).into();
            c.list_active_border = rgba(0xf59e0bff).into();
            c.list_hover = rgba(0x0f172aff).into();
            c.tab_bar = rgba(0x000000ff).into();
            c.tab = rgba(0x000000ff).into();
            c.tab_foreground = rgba(0xd1d5dbff).into();
            c.tab_active = rgba(0x000000ff).into();
            c.tab_active_foreground = rgba(0xffffffff).into();
            c.table = rgba(0x000000ff).into();
            c.table_even = rgba(0x080c12ff).into();
            c.table_head = rgba(0x000000ff).into();
            c.table_head_foreground = rgba(0xffffffff).into();
            c.table_hover = rgba(0x04395eff).into();
            c.table_active = rgba(0x04395eff).into();
            c.table_active_border = rgba(0xf59e0bff).into();
            c.table_row_border = rgba(0x2b3e50ff).into();
            c.success = rgba(0x4ade80ff).into();
            c.warning = rgba(0xfbbf24ff).into();
            c.danger = rgba(0xf87171ff).into();
            c.info = rgba(0x6fc3dfff).into();
        } else if dark {
            c.background = rgba(0x0c0e16ff).into(); // outer panel canvas
            c.title_bar = rgba(0x0c0e16ff).into();
            c.title_bar_border = transparent;
            c.status_bar = rgba(0x0c0e16ff).into();
            c.status_bar_border = transparent;
            c.sidebar = rgba(0x151822ff).into();
            c.sidebar_border = rgba(0x333a4dff).into();
            c.sidebar_accent = rgba(0x252a38ff).into();
            c.sidebar_foreground = rgba(0xe8eaf3ff).into();
            c.sidebar_primary = rgba(0x2563ebff).into();
            c.sidebar_primary_foreground = rgba(0xffffffff).into();
            c.secondary = rgba(0x151822ff).into();
            c.secondary_hover = rgba(0x222633ff).into();
            c.secondary_active = rgba(0x2c3242ff).into();
            c.secondary_foreground = rgba(0xe8eaf3ff).into();
            c.popover = rgba(0x1b1f2cff).into();
            c.popover_foreground = rgba(0xe8eaf3ff).into();
            c.border = rgba(0x333a4dff).into();
            c.input = rgba(0x3f465cff).into();
            c.foreground = rgba(0xe8eaf3ff).into();
            c.muted = rgba(0x252a38ff).into();
            c.muted_foreground = rgba(0x9ca3b8ff).into();
            c.primary = rgba(0x2563ebff).into();
            c.primary_hover = rgba(0x3b82f6ff).into();
            c.primary_active = rgba(0x1d4ed8ff).into();
            c.primary_foreground = rgba(0xffffffff).into();
            c.button = rgba(0x242836ff).into();
            c.button_hover = rgba(0x2e3345ff).into();
            c.button_active = rgba(0x383e54ff).into();
            c.button_foreground = rgba(0xe8eaf3ff).into();
            c.button_primary = rgba(0x2563ebff).into();
            c.button_primary_hover = rgba(0x3b82f6ff).into();
            c.button_primary_active = rgba(0x1d4ed8ff).into();
            c.button_primary_foreground = rgba(0xffffffff).into();
            c.button_secondary = rgba(0x242836ff).into();
            c.button_secondary_hover = rgba(0x2e3345ff).into();
            c.button_secondary_active = rgba(0x383e54ff).into();
            c.button_secondary_foreground = rgba(0xe8eaf3ff).into();
            c.accent = rgba(0x2a3b6bff).into();
            c.accent_foreground = rgba(0xf1f5ffff).into();
            c.ring = rgba(0x60a5faff).into(); // crisp cobalt focus ring
            c.selection = rgba(0x2563eb66).into();
            c.list_active = rgba(0x2563eb33).into();
            c.list_active_border = rgba(0x60a5faff).into();
            c.list_hover = rgba(0x252a38ff).into();
            c.tab_bar = rgba(0x10131cff).into();
            c.tab = rgba(0x10131cff).into();
            c.tab_foreground = rgba(0x9ca3b8ff).into();
            c.tab_active = rgba(0x191d29ff).into();
            c.tab_active_foreground = rgba(0xf1f5ffff).into();
            c.table = rgba(0x151822ff).into();
            c.table_even = rgba(0x1b1f2c88).into();
            c.table_head = rgba(0x10131cff).into();
            c.table_head_foreground = rgba(0xcfd4e3ff).into();
            c.table_hover = rgba(0x252a38ff).into();
            c.table_active = rgba(0x2563eb55).into();
            c.table_active_border = rgba(0x60a5faff).into();
            c.table_row_border = rgba(0x252a38ff).into();
            c.success = rgba(0x4ade80ff).into();
            c.warning = rgba(0xfbbf24ff).into();
            c.danger = rgba(0xf87171ff).into();
            c.info = rgba(0x60a5faff).into();
        } else {
            c.background = rgba(0xeef2f8ff).into();
            c.title_bar = rgba(0xeef2f8ff).into();
            c.title_bar_border = transparent;
            c.status_bar = rgba(0xeef2f8ff).into();
            c.status_bar_border = transparent;
            c.sidebar = rgba(0xffffffff).into();
            c.sidebar_border = rgba(0xcbd5e1ff).into();
            c.secondary = rgba(0xffffffff).into();
            c.secondary_hover = rgba(0xf1f5f9ff).into();
            c.secondary_active = rgba(0xe2e8f0ff).into();
            c.secondary_foreground = rgba(0x0f172aff).into();
            c.popover = rgba(0xffffffff).into();
            c.border = rgba(0xcbd5e1ff).into();
            c.input = rgba(0x94a3b8ff).into();
            c.foreground = rgba(0x0f172aff).into();
            c.muted_foreground = rgba(0x475569ff).into();
            c.primary = rgba(0x2563ebff).into();
            c.primary_hover = rgba(0x1d4ed8ff).into();
            c.primary_active = rgba(0x1e40afff).into();
            c.primary_foreground = rgba(0xffffffff).into();
            c.button = rgba(0xe2e8f0ff).into();
            c.button_hover = rgba(0xcbd5e1ff).into();
            c.button_active = rgba(0xb4c0d0ff).into();
            c.button_foreground = rgba(0x0f172aff).into();
            c.button_primary = rgba(0x2563ebff).into();
            c.button_primary_hover = rgba(0x1d4ed8ff).into();
            c.button_primary_active = rgba(0x1e40afff).into();
            c.button_primary_foreground = rgba(0xffffffff).into();
            c.ring = rgba(0x2563ebff).into();
            c.selection = rgba(0x2563eb33).into();
            c.list_active = rgba(0x2563eb1e).into();
            c.list_active_border = rgba(0x2563ebff).into();
            c.tab_bar = rgba(0xf1f5f9ff).into();
            c.tab_active = rgba(0xffffffff).into();
            c.tab_active_foreground = rgba(0x0f172aff).into();
            c.table = rgba(0xffffffff).into();
            c.table_even = rgba(0xf8fafcff).into();
            c.table_head = rgba(0xf1f5f9ff).into();
            c.table_active = rgba(0x2563eb33).into();
            c.table_active_border = rgba(0x2563ebff).into();
            c.success = rgba(0x16a34aff).into();
            c.warning = rgba(0xd97706ff).into();
            c.danger = rgba(0xdc2626ff).into();
            c.info = rgba(0x0284c7ff).into();
        }
    }
    sync_theme_tokens(cx);
}

pub struct WorkbenchStore {
    pub hub: Arc<DriverHub>,
    pub prefs: UiPreferences,
    pub registry: RegistryState,
    pub connections: Vec<ConnProfile>,
    pub active_connection_id: Option<String>,
    pub tables_cache: BTreeMap<String, Vec<TableInfo>>,
    pub schema_cache: BTreeMap<String, DatabaseSchemaInfo>,
    pub sessions: Vec<DbSession>,
    pub expanded_nodes: BTreeSet<String>,
    pub selected_tree_key: Option<String>,
    pub drivers_expanded: bool,
    pub left_panel_width: f32,
    pub focused_pane: String, // "left" | "center" | "bottom" | "right"
    pub logs: Vec<String>,
    pub problems: Vec<String>,
    pub inspector: InspectorPayload,
    pub marketplace_catalog: Vec<PackageManifest>,
    pub marketplace_status: String,
    pub latest_release: Option<ReleaseManifest>,
    pub release_status: String,
    pub last_query_summary: String,
}

impl WorkbenchStore {
    pub fn prefs_path() -> PathBuf { config_dir().join("preferences.json") }
    pub fn connections_path() -> PathBuf { config_dir().join("connections.json") }
    pub fn sample_db_path() -> PathBuf { data_dir().join("workspace-sample.db") }

    pub fn load() -> Self {
        let hub = Arc::new(DriverHub::new().expect("initialize runtime"));
        let prefs: UiPreferences = load_json(&Self::prefs_path()).unwrap_or_default();
        let registry = RegistryState::load_or_init();
        let mut connections: Vec<ConnProfile> = load_json(&Self::connections_path()).unwrap_or_default();
        let mut tables_cache = BTreeMap::new();
        let mut schema_cache = BTreeMap::new();
        let mut sessions = Vec::new();
        let mut expanded_nodes = BTreeSet::new();

        let (ext_count, drv_count, theme_count) = registry.counts();
        let mut logs = vec![format!(
            "[{}] andclient v{} started — {:.1} MB RSS · {} ext, {} drv, {} theme packs",
            chrono::Local::now().format("%H:%M:%S"),
            env!("CARGO_PKG_VERSION"),
            process_rss_mb(),
            ext_count,
            drv_count,
            theme_count
        )];

        if connections.is_empty() && registry.is_enabled("driver-sqlite") {
            let db_path = Self::sample_db_path();
            if let Ok(profile) = create_sample_sqlite_db(&db_path) {
                logs.push(format!("Created local SQLite workspace DB at {}", db_path.display()));
                connections.push(profile);
                let _ = save_json(&Self::connections_path(), &connections);
            }
        }

        let active_connection_id = connections.first().map(|c| c.id.clone());
        if let Some(first) = connections.first() {
            expanded_nodes.insert(format!("conn:{}", first.id));
            expanded_nodes.insert(format!("schemas:{}", first.id));
            expanded_nodes.insert(format!("tables:{}", first.id));
            expanded_nodes.insert(format!("sessions:{}", first.id));
            if let Ok(info) = hub.inspect_schema(first) {
                let mut flat = info.tables.clone();
                flat.extend(info.views.clone());
                tables_cache.insert(first.id.clone(), flat);
                schema_cache.insert(first.id.clone(), info);
                sessions.push(DbSession {
                    id: format!("s_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
                    conn_id: first.id.clone(),
                    label: "main-session".to_string(),
                    state: SessionState::Active,
                    opened_at: chrono::Local::now().format("%H:%M:%S").to_string(),
                    queries_run: 1,
                    last_latency_ms: Some(0),
                    last_sql: "inspect_schema".to_string(),
                });
            }
        }

        Self {
            hub,
            prefs,
            registry,
            connections,
            selected_tree_key: active_connection_id.as_ref().map(|id| format!("conn:{id}")),
            active_connection_id,
            tables_cache,
            schema_cache,
            sessions,
            expanded_nodes,
            drivers_expanded: true,
            left_panel_width: 292.0,
            focused_pane: "center".to_string(),
            logs,
            problems: Vec::new(),
            inspector: InspectorPayload::Message {
                title: "Inspector".to_string(),
                body: "Click any cell, row, column, index, or foreign key to inspect full selectable details and JSON.".to_string(),
            },
            marketplace_catalog: Vec::new(),
            marketplace_status: "Not synced yet — click Refresh".to_string(),
            latest_release: None,
            release_status: format!("Current version: v{}", env!("CARGO_PKG_VERSION")),
            last_query_summary: "Ready".to_string(),
        }
    }

    pub fn save_prefs(&self) { let _ = save_json(&Self::prefs_path(), &self.prefs); }
    pub fn save_connections(&self) { let _ = save_json(&Self::connections_path(), &self.connections); }
    pub fn active_connection(&self) -> Option<&ConnProfile> {
        let id = self.active_connection_id.as_deref()?;
        self.connections.iter().find(|c| c.id == id)
    }
    pub fn find_connection(&self, id: &str) -> Option<&ConnProfile> {
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn toggle_node(&mut self, key: String) {
        if !self.expanded_nodes.remove(&key) {
            self.expanded_nodes.insert(key);
        }
    }

    pub fn is_expanded(&self, key: &str) -> bool {
        self.expanded_nodes.contains(key)
    }

    pub fn active_session_count(&self, conn_id: &str) -> usize {
        self.sessions.iter().filter(|s| s.conn_id == conn_id && s.state == SessionState::Active).count()
    }

    pub fn paused_session_count(&self, conn_id: &str) -> usize {
        self.sessions.iter().filter(|s| s.conn_id == conn_id && s.state == SessionState::Paused).count()
    }

    pub fn total_active_sessions(&self) -> usize {
        self.sessions.iter().filter(|s| s.state == SessionState::Active).count()
    }

    pub fn connect_session(&mut self, conn_id: &str) -> Result<usize, String> {
        // Refresh schema first so failed reconnects never falsely mark paused sessions Active.
        let count = self.refresh_tables(conn_id)?;
        let mut resumed = false;
        for s in &mut self.sessions {
            if s.conn_id == conn_id && s.state == SessionState::Paused {
                s.state = SessionState::Active;
                resumed = true;
            }
        }
        if !resumed && self.active_session_count(conn_id) == 0 {
            self.sessions.push(DbSession {
                id: format!("s_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
                conn_id: conn_id.to_string(),
                label: format!("session-{}", self.sessions.len() + 1),
                state: SessionState::Active,
                opened_at: chrono::Local::now().format("%H:%M:%S").to_string(),
                queries_run: 0,
                last_latency_ms: None,
                last_sql: "connected".to_string(),
            });
        }
        self.active_connection_id = Some(conn_id.to_string());
        self.expanded_nodes.insert(format!("conn:{conn_id}"));
        self.expanded_nodes.insert(format!("schemas:{conn_id}"));
        self.expanded_nodes.insert(format!("tables:{conn_id}"));
        self.push_log(format!("Session active for '{conn_id}' ({count} objects)"));
        Ok(count)
    }

    pub fn pause_conn(&mut self, conn_id: &str) {
        let mut n = 0;
        for s in &mut self.sessions {
            if s.conn_id == conn_id && s.state == SessionState::Active {
                s.state = SessionState::Paused;
                n += 1;
            }
        }
        self.push_log(format!("Paused {n} session(s) on '{conn_id}'"));
    }

    pub fn disconnect_conn(&mut self, conn_id: &str) {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.conn_id != conn_id);
        let closed = before - self.sessions.len();
        self.push_log(format!("Closed {closed} session(s) on '{conn_id}'"));
    }

    pub fn close_session(&mut self, session_id: &str) {
        self.sessions.retain(|s| s.id != session_id);
        self.push_log(format!("Closed session {session_id}"));
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        let stamp = chrono::Local::now().format("%H:%M:%S");
        self.logs.push(format!("[{stamp}] {}", msg.into()));
        if self.logs.len() > 600 {
            let overflow = self.logs.len() - 600;
            self.logs.drain(0..overflow);
        }
    }

    pub fn push_problem(&mut self, msg: impl Into<String>) {
        let stamp = chrono::Local::now().format("%H:%M:%S");
        let text = msg.into();
        self.problems.push(format!("[{stamp}] {text}"));
        self.push_log(format!("WARNING: {text}"));
        if self.problems.len() > 200 {
            let overflow = self.problems.len() - 200;
            self.problems.drain(0..overflow);
        }
    }

    pub fn logs_text(&self) -> String { self.logs.join("\n") }
    pub fn problems_text(&self) -> String {
        if self.problems.is_empty() { "No warnings or dependency issues.".to_string() } else { self.problems.join("\n") }
    }

    pub fn find_catalog_manifest(&self, id: &str) -> Option<PackageManifest> {
        self.marketplace_catalog
            .iter()
            .find(|m| m.id == id)
            .cloned()
            .or_else(|| self.registry.find(id).map(|p| p.manifest.clone()))
    }

    pub fn active_theme_palette(&self) -> Option<ThemePalette> {
        let id = self.prefs.active_theme_id.as_deref()?;
        self.registry.installed_themes().into_iter().find(|(_, t)| t.id == id).map(|(_, t)| t)
    }

    pub fn refresh_marketplace(&mut self) -> Result<usize, String> {
        let url = self.prefs.marketplace_url.clone();
        match fetch_marketplace_manifests(&url) {
            Ok(items) => {
                let count = items.len();
                self.marketplace_catalog = items;
                self.marketplace_status = format!("Synced {count} packages");
                self.push_log(format!("Synced {count} manifests from {url}"));
                Ok(count)
            }
            Err(e) => {
                let msg = format!("Marketplace sync failed: {e}");
                self.marketplace_status = msg.clone();
                self.push_problem(msg.clone());
                Err(msg)
            }
        }
    }

    pub fn install_manifest(&mut self, manifest: PackageManifest) -> InstallOutcome {
        if manifest.kind == andclient_core::PackageKind::Driver {
            match manifest.requires_extension.as_deref().filter(|s| !s.is_empty()) {
                None => {
                    let msg = format!("Denied installing driver '{}': no parent extension declared.", manifest.id);
                    self.push_problem(msg.clone());
                    return InstallOutcome::Failed(msg);
                }
                Some(req_id) if !self.registry.is_enabled(req_id) => {
                    let req_id = req_id.to_string();
                    let req_name = self.find_catalog_manifest(&req_id).map(|m| m.name).unwrap_or_else(|| req_id.clone());
                    self.push_problem(format!("Denied '{}': requires '{}' ({}) first.", manifest.name, req_name, req_id));
                    return InstallOutcome::MissingExtension(DependencyDenial {
                        driver: manifest,
                        required_extension_id: req_id,
                        required_extension_name: req_name,
                    });
                }
                Some(_) => {}
            }
        }

        let (local_path, verified_hash) = match download_and_cache_package(&manifest) {
            Ok(res) => res,
            Err(e) => {
                let msg = format!("Download failed for '{}': {e}", manifest.id);
                self.push_problem(msg.clone());
                return InstallOutcome::Failed(msg);
            }
        };

        let catalog_snapshot = self.marketplace_catalog.clone();
        match self.registry.install(manifest.clone(), &catalog_snapshot, local_path, verified_hash) {
            Ok(installed) => {
                let url = self.prefs.marketplace_url.clone();
                let pid = manifest.id.clone();
                std::thread::spawn(move || report_package_download(&url, &pid));
                self.push_log(format!("Installed {} '{}' v{}", manifest.kind.as_str(), manifest.name, manifest.version));
                InstallOutcome::Installed(installed)
            }
            Err(InstallError::MissingExtension { driver_id, required_extension_id, required_extension_name, .. }) => {
                self.push_problem(format!("Denied '{driver_id}': requires '{required_extension_name}'"));
                InstallOutcome::MissingExtension(DependencyDenial {
                    driver: manifest,
                    required_extension_id,
                    required_extension_name,
                })
            }
            Err(e) => {
                let msg = e.to_string();
                self.push_problem(msg.clone());
                InstallOutcome::Failed(msg)
            }
        }
    }

    pub fn refresh_tables(&mut self, conn_id: &str) -> Result<usize, String> {
        let Some(profile) = self.find_connection(conn_id).cloned() else {
            return Err("Connection not found".to_string());
        };
        let info = self.hub.inspect_schema(&profile).map_err(|e| e.to_string())?;
        let mut flat = info.tables.clone();
        flat.extend(info.views.clone());
        let count = flat.len();
        self.tables_cache.insert(conn_id.to_string(), flat);
        self.schema_cache.insert(conn_id.to_string(), info);
        self.push_log(format!("Inspected {count} tables/views on '{}'", profile.name));
        Ok(count)
    }

    pub fn create_and_select_sample_sqlite(&mut self) -> Result<ConnProfile, String> {
        if !self.registry.is_enabled("driver-sqlite") {
            return Err("SQLite Driver (driver-sqlite) is not installed or enabled.".to_string());
        }
        let db_path = data_dir().join(format!("sample-{}.db", uuid::Uuid::new_v4().simple()));
        let profile = create_sample_sqlite_db(&db_path).map_err(|e| e.to_string())?;
        let pid = profile.id.clone();
        self.connections.push(profile.clone());
        self.save_connections();
        let _ = self.connect_session(&pid);
        self.push_log(format!("Created SQLite sample DB: {}", db_path.display()));
        Ok(profile)
    }

    pub fn record_query_summary(&mut self, conn_id: &str, result: &QueryResult) {
        self.last_query_summary = format!("{} rows · {} ms", result.rows.len(), result.elapsed_ms);
        if let Some(sess) = self.sessions.iter_mut().find(|s| s.conn_id == conn_id && s.state == SessionState::Active) {
            sess.queries_run += 1;
            sess.last_latency_ms = Some(result.elapsed_ms);
            sess.last_sql = result.executed_sql.replace('\n', " ").chars().take(60).collect();
        }
        self.push_log(format!(
            "SQL ({} ms, {} rows): {}",
            result.elapsed_ms,
            result.rows.len(),
            result.executed_sql.replace('\n', " ").chars().take(120).collect::<String>()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_session_lifecycle_and_tree_expansion() {
        let db_path = std::env::temp_dir().join(format!("andclient-sess-{}.db", uuid::Uuid::new_v4().simple()));
        let profile = create_sample_sqlite_db(&db_path).unwrap();
        let cid = profile.id.clone();

        let registry = RegistryState {
            packages: andclient_core::default_installed_packages(),
            setting_values: BTreeMap::new(),
            persist: false,
        };
        let hub = Arc::new(DriverHub::new().unwrap());
        let mut store = WorkbenchStore {
            hub,
            prefs: UiPreferences::default(),
            registry,
            connections: vec![profile],
            active_connection_id: None,
            tables_cache: BTreeMap::new(),
            schema_cache: BTreeMap::new(),
            sessions: Vec::new(),
            expanded_nodes: BTreeSet::new(),
            selected_tree_key: None,
            drivers_expanded: true,
            left_panel_width: 292.0,
            focused_pane: "center".into(),
            logs: Vec::new(),
            problems: Vec::new(),
            inspector: InspectorPayload::Message { title: String::new(), body: String::new() },
            marketplace_catalog: Vec::new(),
            marketplace_status: String::new(),
            latest_release: None,
            release_status: String::new(),
            last_query_summary: String::new(),
        };

        assert_eq!(store.total_active_sessions(), 0);
        let obj_count = store.connect_session(&cid).expect("connect session");
        assert!(obj_count > 0);
        assert_eq!(store.active_session_count(&cid), 1);
        assert!(store.is_expanded(&format!("tables:{cid}")));

        store.toggle_node(format!("tables:{cid}"));
        assert!(!store.is_expanded(&format!("tables:{cid}")));
        store.toggle_node(format!("tables:{cid}"));
        assert!(store.is_expanded(&format!("tables:{cid}")));

        store.pause_conn(&cid);
        assert_eq!(store.active_session_count(&cid), 0);
        assert_eq!(store.paused_session_count(&cid), 1);

        let _ = store.connect_session(&cid).expect("resume paused session");
        assert_eq!(store.active_session_count(&cid), 1);
        assert_eq!(store.paused_session_count(&cid), 0);

        let sid = store.sessions[0].id.clone();
        store.close_session(&sid);
        assert_eq!(store.total_active_sessions(), 0);

        let _ = store.connect_session(&cid).expect("reopen session");
        store.disconnect_conn(&cid);
        assert!(store.sessions.is_empty());

        let _ = std::fs::remove_file(&db_path);
    }
}
