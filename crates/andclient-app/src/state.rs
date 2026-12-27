//! Shared workbench state: registry, live DB session pool tracker, full schema hierarchy cache,
//! Volcano Cobalt theme tokens, focus ring tracking, layout customization, logs, and marketplace sync.

use crate::workspace_store::WorkspaceStores;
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

/// Single unified corner radius shared by ALL buttons, inputs, selects, and inline pills.
pub fn control_radius(radius_px: f32) -> f32 {
    radius_px.clamp(0.0, 8.0)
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

pub struct BuiltinThemeSpec {
    pub name: &'static str,
    pub dark: bool,
    pub high_contrast: bool,
    pub background: u32,
    pub surface: u32,
    pub elevated: u32,
    pub tab_bar: u32,
    pub border: u32,
    pub input_border: u32,
    pub foreground: u32,
    pub muted_fg: u32,
    pub primary: u32,
    pub primary_hover: u32,
    pub primary_active: u32,
    pub ring: u32,
    pub selection: u32,
    pub button_bg: u32,
}

/// 10 full-token built-in themes covering dark, high-contrast, and light aesthetics.
pub fn builtin_themes() -> &'static [BuiltinThemeSpec] {
    &[
        BuiltinThemeSpec {
            name: "Volcano Cobalt",
            dark: true, high_contrast: false,
            background: 0x0c0e16ff, surface: 0x151822ff, elevated: 0x1c202eff, tab_bar: 0x10131cff,
            border: 0x333a4dff, input_border: 0x3f465cff, foreground: 0xe8eaf3ff, muted_fg: 0x9ca3b8ff,
            primary: 0x2563ebff, primary_hover: 0x3b82f6ff, primary_active: 0x1d4ed8ff,
            ring: 0x60a5faff, selection: 0x2563eb44, button_bg: 0x242836ff,
        },
        BuiltinThemeSpec {
            name: "High Contrast",
            dark: true, high_contrast: true,
            background: 0x000000ff, surface: 0x000000ff, elevated: 0x0d1117ff, tab_bar: 0x000000ff,
            border: 0x6fc3dfff, input_border: 0x6fc3dfff, foreground: 0xffffffff, muted_fg: 0xccccccff,
            primary: 0x04395eff, primary_hover: 0x094771ff, primary_active: 0x062f4aff,
            ring: 0xf38518ff, selection: 0x04395eff, button_bg: 0x000000ff,
        },
        BuiltinThemeSpec {
            name: "High Contrast Light",
            dark: false, high_contrast: true,
            background: 0xffffffff, surface: 0xffffffff, elevated: 0xf1f5f9ff, tab_bar: 0xf8fafcff,
            border: 0x0f172aff, input_border: 0x0f172aff, foreground: 0x000000ff, muted_fg: 0x334155ff,
            primary: 0x0052ccff, primary_hover: 0x0747a6ff, primary_active: 0x003884ff,
            ring: 0x0052ccff, selection: 0xcce0ffff, button_bg: 0xe2e8f0ff,
        },
        BuiltinThemeSpec {
            name: "Daylight Cobalt",
            dark: false, high_contrast: false,
            background: 0xeef2f8ff, surface: 0xffffffff, elevated: 0xf8fafcff, tab_bar: 0xf1f5f9ff,
            border: 0xcbd5e1ff, input_border: 0x94a3b8ff, foreground: 0x0f172aff, muted_fg: 0x475569ff,
            primary: 0x2563ebff, primary_hover: 0x1d4ed8ff, primary_active: 0x1e40afff,
            ring: 0x2563ebff, selection: 0x2563eb26, button_bg: 0xe2e8f0ff,
        },
        BuiltinThemeSpec {
            name: "Obsidian Violet",
            dark: true, high_contrast: false,
            background: 0x0d0b14ff, surface: 0x161224ff, elevated: 0x1f1a31ff, tab_bar: 0x110e1cff,
            border: 0x3b3158ff, input_border: 0x4c3f70ff, foreground: 0xede9feff, muted_fg: 0xa79ec4ff,
            primary: 0x7c3aedff, primary_hover: 0x8b5cf6ff, primary_active: 0x6d28d9ff,
            ring: 0xa78bfaff, selection: 0x7c3aed44, button_bg: 0x241e38ff,
        },
        BuiltinThemeSpec {
            name: "Nordic Frost",
            dark: true, high_contrast: false,
            background: 0x151a22ff, surface: 0x1e2530ff, elevated: 0x26303fff, tab_bar: 0x19202aff,
            border: 0x364457ff, input_border: 0x475870ff, foreground: 0xe2edf8ff, muted_fg: 0x93a8c1ff,
            primary: 0x0284c7ff, primary_hover: 0x0ea5e9ff, primary_active: 0x0369a1ff,
            ring: 0x38bdf8ff, selection: 0x0284c744, button_bg: 0x283242ff,
        },
        BuiltinThemeSpec {
            name: "Forest Slate",
            dark: true, high_contrast: false,
            background: 0x0e1612ff, surface: 0x15221cff, elevated: 0x1d2e26ff, tab_bar: 0x111c17ff,
            border: 0x2d483bff, input_border: 0x3b5c4cff, foreground: 0xe6f4ecff, muted_fg: 0x93b8a5ff,
            primary: 0x059669ff, primary_hover: 0x10b981ff, primary_active: 0x047857ff,
            ring: 0x34d399ff, selection: 0x05966944, button_bg: 0x1f3128ff,
        },
        BuiltinThemeSpec {
            name: "Solarized Amber",
            dark: true, high_contrast: false,
            background: 0x001f27ff, surface: 0x052b35ff, elevated: 0x093642ff, tab_bar: 0x02252eff,
            border: 0x1a4f5eff, input_border: 0x276273ff, foreground: 0xeee8d5ff, muted_fg: 0x93a1a1ff,
            primary: 0xd97706ff, primary_hover: 0xf59e0bff, primary_active: 0xb45309ff,
            ring: 0xfbbf24ff, selection: 0xd9770644, button_bg: 0x0c3e4bff,
        },
        BuiltinThemeSpec {
            name: "Rose Quartz",
            dark: true, high_contrast: false,
            background: 0x170f16ff, surface: 0x221721ff, elevated: 0x2d1f2cff, tab_bar: 0x1c121bff,
            border: 0x4c3048ff, input_border: 0x5f3c5aff, foreground: 0xfce7f3ff, muted_fg: 0xc29db4ff,
            primary: 0xe11d48ff, primary_hover: 0xf43f5eff, primary_active: 0xbe123cff,
            ring: 0xfb7185ff, selection: 0xe11d4844, button_bg: 0x332231ff,
        },
        BuiltinThemeSpec {
            name: "Midnight Graphite",
            dark: true, high_contrast: false,
            background: 0x121214ff, surface: 0x1b1b1fff, elevated: 0x242429ff, tab_bar: 0x161619ff,
            border: 0x35353dff, input_border: 0x45454fff, foreground: 0xf4f4f5ff, muted_fg: 0xa1a1aaff,
            primary: 0x3b82f6ff, primary_hover: 0x60a5faff, primary_active: 0x2563ebff,
            ring: 0x60a5faff, selection: 0x3b82f644, button_bg: 0x27272dff,
        },
    ]
}

/// Applies any of the 10 built-in full-token themes.
/// Title Bar and Status Bar stay intentionally borderless so the 4 outer sections float cleanly.
pub fn apply_named_theme(name: &str, radius_px: f32, cx: &mut App) {
    let spec = builtin_themes()
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(&builtin_themes()[0]);
    {
        let theme = Theme::global_mut(cx);
        let ctrl_r = control_radius(radius_px);
        theme.radius = px(ctrl_r);
        theme.radius_lg = px(ctrl_r);
        let c = &mut theme.colors;
        let transparent: Hsla = rgba(0x00000000).into();
        let bg = rgba(spec.background).into();
        let surf = rgba(spec.surface).into();
        let elev = rgba(spec.elevated).into();
        let tbar = rgba(spec.tab_bar).into();
        let brd = rgba(spec.border).into();
        let inp = rgba(spec.input_border).into();
        let fg = rgba(spec.foreground).into();
        let mfg = rgba(spec.muted_fg).into();
        let pri = rgba(spec.primary).into();
        let prih = rgba(spec.primary_hover).into();
        let pria = rgba(spec.primary_active).into();
        let ring = rgba(spec.ring).into();
        let sel = rgba(spec.selection).into();
        let btn = rgba(spec.button_bg).into();
        let white: Hsla = rgba(0xffffffff).into();

        c.background = bg;
        c.title_bar = bg;
        c.title_bar_border = transparent;
        c.status_bar = bg;
        c.status_bar_border = transparent;
        c.sidebar = surf;
        c.sidebar_border = brd;
        c.sidebar_accent = elev;
        c.sidebar_foreground = fg;
        c.sidebar_primary = pri;
        c.sidebar_primary_foreground = white;
        c.secondary = surf;
        c.secondary_hover = elev;
        c.secondary_active = sel;
        c.secondary_foreground = fg;
        c.popover = elev;
        c.popover_foreground = fg;
        c.border = brd;
        c.input = inp;
        c.foreground = fg;
        c.muted = elev;
        c.muted_foreground = mfg;
        c.primary = pri;
        c.primary_hover = prih;
        c.primary_active = pria;
        c.primary_foreground = white;
        c.button = btn;
        c.button_hover = elev;
        c.button_active = sel;
        c.button_foreground = fg;
        c.button_primary = pri;
        c.button_primary_hover = prih;
        c.button_primary_active = pria;
        c.button_primary_foreground = white;
        c.button_secondary = btn;
        c.button_secondary_hover = elev;
        c.button_secondary_active = sel;
        c.button_secondary_foreground = fg;
        c.accent = sel;
        c.accent_foreground = fg;
        c.ring = ring;
        c.selection = sel;
        c.list_active = sel;
        c.list_active_border = ring;
        c.list_hover = elev;
        c.tab_bar = tbar;
        c.tab = tbar;
        c.tab_foreground = mfg;
        c.tab_active = surf;
        c.tab_active_foreground = fg;
        c.table = surf;
        c.table_even = elev.opacity(0.25);
        c.table_head = tbar;
        c.table_head_foreground = fg;
        c.table_hover = elev;
        c.table_active = sel;
        c.table_active_border = ring;
        c.table_row_border = brd.opacity(0.22);
        if spec.dark {
            c.success = rgba(0x4ade80ff).into();
            c.warning = rgba(0xfbbf24ff).into();
            c.danger = rgba(0xf87171ff).into();
            c.info = rgba(0x60a5faff).into();
        } else {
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
    pub workspaces: WorkspaceStores,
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
            workspaces: WorkspaceStores::load(),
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
            workspaces: WorkspaceStores {
                tags: crate::workspace_store::TagsStore::default(),
                sql: crate::workspace_store::SqlWorkspace::default(),
                terminal: crate::workspace_store::TerminalWorkspace::default(),
                api: crate::workspace_store::ApiWorkspace::default(),
                terminal_sessions: Vec::new(),
                active_terminal_id: None,
                active_api_request_id: None,
                active_sql_script_id: None,
            },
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
