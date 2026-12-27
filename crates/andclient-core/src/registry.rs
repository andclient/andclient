//! Unified manifest v2 schema, strict extension-to-driver dependency gate,
//! dynamic UI contribution aggregation, settings store, and built-in default packages.

use crate::{CoreError, EngineKind, config_dir, load_json, save_json};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use thiserror::Error;

pub const DEFAULT_DB_EXTENSION_ID: &str = "ext-dbclient";
pub const DEFAULT_MCP_EXTENSION_ID: &str = "ext-mcp-tools";
pub const DEFAULT_SQLITE_DRIVER_ID: &str = "driver-sqlite";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PackageKind {
    #[default]
    Extension,
    Driver,
    Theme,
    Keymap,
    Language,
    McpPack,
}

impl PackageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Extension => "extension",
            Self::Driver => "driver",
            Self::Theme => "theme",
            Self::Keymap => "keymap",
            Self::Language => "language",
            Self::McpPack => "mcp-pack",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Extension => "Extension",
            Self::Driver => "Driver",
            Self::Theme => "Theme",
            Self::Keymap => "Keymap",
            Self::Language => "Language",
            Self::McpPack => "MCP Pack",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ActivityLocation {
    #[default]
    Primary,
    Bottom,
    Secondary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityItem {
    pub id: String,
    #[serde(default = "default_icon_name")]
    pub icon: String,
    pub label: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default = "default_order")]
    pub order: i32,
    pub view_id: String,
    #[serde(default)]
    pub location: ActivityLocation,
}

fn default_icon_name() -> String {
    "package".to_string()
}

fn default_order() -> i32 {
    50
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidebarAction {
    pub id: String,
    pub label: String,
    #[serde(default = "default_icon_name")]
    pub icon: String,
    pub command_id: String,
    #[serde(default)]
    pub tooltip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidebarView {
    pub id: String,
    pub container_id: String,
    pub title: String,
    #[serde(default = "default_view_kind")]
    pub kind: String,
    #[serde(default)]
    pub empty_message: String,
    #[serde(default)]
    pub actions: Vec<SidebarAction>,
}

fn default_view_kind() -> String {
    "generic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuEntry {
    pub id: String,
    pub location: String,
    pub label: String,
    #[serde(default)]
    pub icon: String,
    pub command_id: String,
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandContribution {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub shortcut: String,
    #[serde(default)]
    pub handler: String,
    #[serde(default)]
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusContribution {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default = "default_align_left")]
    pub alignment: String,
    #[serde(default)]
    pub command_id: String,
}

fn default_align_left() -> String {
    "left".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum SettingFieldType {
    #[default]
    String,
    Boolean,
    Number,
    Select,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingField {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "type")]
    pub field_type: SettingFieldType,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionFieldType {
    #[default]
    Text,
    Password,
    Number,
    Boolean,
    Path,
    Url,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionField {
    pub key: String,
    pub label: String,
    #[serde(default, rename = "type")]
    pub field_type: ConnectionFieldType,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePalette {
    pub id: String,
    pub name: String,
    #[serde(default = "default_dark")]
    pub mode: String,
    pub background: String,
    pub surface: String,
    pub sidebar: String,
    pub border: String,
    pub primary: String,
    pub foreground: String,
    pub muted_foreground: String,
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub success: String,
    #[serde(default)]
    pub warning: String,
    #[serde(default)]
    pub danger: String,
    #[serde(default)]
    pub info: String,
}

fn default_dark() -> String {
    "dark".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub kind: PackageKind,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_author")]
    pub author: String,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub installed_by_default: bool,
    /// For extensions: declares the driver slot this extension owns (e.g. "database", "api-client", "terminal", "proxy").
    #[serde(default)]
    pub provides_driver_slot: Option<String>,
    /// For drivers: mandatory ID of the parent extension required before installing this driver.
    #[serde(default)]
    pub requires_extension: Option<String>,
    /// For drivers: engine identifier (e.g. "sqlite", "postgres", "mysql", "redis", "http-api").
    #[serde(default)]
    pub engine_type: Option<String>,
    /// Execution adapter: "builtin:sqlite", "builtin:postgres", "builtin:mysql", "builtin:redis", "builtin:valkey", "builtin:clickhouse", "builtin:http-api", or "external:stdio".
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub activity_items: Vec<ActivityItem>,
    #[serde(default)]
    pub sidebar_views: Vec<SidebarView>,
    #[serde(default)]
    pub menus: Vec<MenuEntry>,
    #[serde(default)]
    pub commands: Vec<CommandContribution>,
    #[serde(default)]
    pub status_items: Vec<StatusContribution>,
    #[serde(default)]
    pub settings_schema: Vec<SettingField>,
    #[serde(default)]
    pub connection_fields: Vec<ConnectionField>,
    #[serde(default)]
    pub themes: Vec<ThemePalette>,
    #[serde(default)]
    pub welcome_markdown: String,
}

fn default_schema_version() -> u32 {
    2
}

fn default_version() -> String {
    "0.2.0".to_string()
}

fn default_author() -> String {
    "Unstring".to_string()
}

fn default_license() -> String {
    "MIT OR Apache-2.0".to_string()
}

impl PackageManifest {
    pub fn engine_kind(&self) -> Option<EngineKind> {
        match self.engine_type.as_deref().unwrap_or("") {
            "sqlite" => Some(EngineKind::Sqlite),
            "postgres" | "postgresql" => Some(EngineKind::Postgres),
            "mysql" | "mariadb" => Some(EngineKind::Mysql),
            "redis" => Some(EngineKind::Redis),
            "valkey" => Some(EngineKind::Valkey),
            "clickhouse" => Some(EngineKind::Clickhouse),
            "http-api" | "rest" | "http" => Some(EngineKind::HttpApi),
            _ => match self.id.as_str() {
                "driver-sqlite" => Some(EngineKind::Sqlite),
                "driver-postgres" => Some(EngineKind::Postgres),
                "driver-mysql" => Some(EngineKind::Mysql),
                "driver-redis" => Some(EngineKind::Redis),
                "driver-valkey" => Some(EngineKind::Valkey),
                "driver-clickhouse" => Some(EngineKind::Clickhouse),
                "driver-http-rest" => Some(EngineKind::HttpApi),
                _ => None,
            },
        }
    }

    pub fn display_icon(&self) -> &str {
        if !self.icon.is_empty() {
            return &self.icon;
        }
        match self.kind {
            PackageKind::Driver => "plug",
            PackageKind::Theme => "palette",
            PackageKind::Keymap => "sliders-horizontal",
            PackageKind::Language => "file-code",
            PackageKind::McpPack => "bot",
            PackageKind::Extension => "package",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPackage {
    pub manifest: PackageManifest,
    pub enabled: bool,
    pub installed_at: String,
    #[serde(default)]
    pub local_path: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub verified_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ContributedActivity {
    pub owner_id: String,
    pub owner_name: String,
    pub item: ActivityItem,
}

#[derive(Debug, Clone)]
pub struct ContributedCommand {
    pub owner_id: String,
    pub owner_name: String,
    pub command: CommandContribution,
}

#[derive(Debug, Clone)]
pub struct ContributedMenu {
    pub owner_id: String,
    pub entry: MenuEntry,
}

#[derive(Debug, Clone)]
pub struct ContributedStatus {
    pub owner_id: String,
    pub item: StatusContribution,
}

#[derive(Debug, Clone)]
pub struct ContributedSettingGroup {
    pub owner_id: String,
    pub owner_name: String,
    pub owner_kind: PackageKind,
    pub fields: Vec<SettingField>,
}

#[derive(Debug, Error)]
pub enum InstallError {
    #[error("driver '{driver_name}' requires extension '{required_extension_name}' ({required_extension_id}) to be installed and enabled first")]
    MissingExtension {
        driver_id: String,
        driver_name: String,
        required_extension_id: String,
        required_extension_name: String,
    },
    #[error("driver '{0}' does not declare a required parent extension")]
    MissingExtensionSlot(String),
    #[error("cannot remove or disable '{0}' while dependent drivers are installed: {1:?}")]
    HasDependents(String, Vec<String>),
    #[error("checksum verification failed: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("storage error: {0}")]
    Storage(#[from] CoreError),
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn package_cache_dir(kind: PackageKind, id: &str, version: &str) -> PathBuf {
    config_dir().join("packages").join(kind.as_str()).join(id).join(version)
}

pub fn driver_id_for_engine(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Sqlite => "driver-sqlite",
        EngineKind::Postgres => "driver-postgres",
        EngineKind::Mysql => "driver-mysql",
        EngineKind::Redis => "driver-redis",
        EngineKind::Valkey => "driver-valkey",
        EngineKind::Clickhouse => "driver-clickhouse",
        EngineKind::HttpApi => "driver-http-rest",
    }
}

pub fn builtin_dbclient_extension() -> PackageManifest {
    PackageManifest {
        schema_version: 2,
        id: DEFAULT_DB_EXTENSION_ID.to_string(),
        kind: PackageKind::Extension,
        name: "Database Client".to_string(),
        version: "0.2.0".to_string(),
        description: "Core database workbench extension providing the Connections explorer, schema browser, table/JSON grid, SQL console, and database driver slot.".to_string(),
        author: "Unstring".to_string(),
        license: "MIT OR Apache-2.0".to_string(),
        repo_url: "https://github.com/andclient/andclient".to_string(),
        homepage: "https://aaclient.cc.cd/marketplace".to_string(),
        icon: "database".to_string(),
        categories: vec!["database".into(), "sql".into(), "core".into()],
        capabilities: vec!["driver-host".into(), "sql-console".into(), "table-grid".into(), "json-view".into()],
        verified: true,
        installed_by_default: true,
        provides_driver_slot: Some("database".to_string()),
        requires_extension: None,
        engine_type: None,
        adapter: None,
        entrypoint: None,
        download_url: None,
        sha256: None,
        activity_items: vec![ActivityItem {
            id: "dbclient-explorer".to_string(),
            icon: "database".to_string(),
            label: "Databases".to_string(),
            tooltip: "Databases — Connections, schemas, and installed drivers".to_string(),
            order: 20,
            view_id: "dbclient.connections".to_string(),
            location: ActivityLocation::Primary,
        }],
        sidebar_views: vec![SidebarView {
            id: "dbclient.connections".to_string(),
            container_id: "dbclient-explorer".to_string(),
            title: "DATABASES".to_string(),
            kind: "connections".to_string(),
            empty_message: "No connections yet. Create one using an installed driver or generate a local SQLite sample workspace.".to_string(),
            actions: vec![
                SidebarAction {
                    id: "db-new-conn".to_string(),
                    label: "Connect".to_string(),
                    icon: "plus".to_string(),
                    command_id: "dbclient.newConnection".to_string(),
                    tooltip: "New connection using an installed driver".to_string(),
                },
                SidebarAction {
                    id: "db-sample".to_string(),
                    label: "Sample".to_string(),
                    icon: "file-plus".to_string(),
                    command_id: "dbclient.createSampleSqlite".to_string(),
                    tooltip: "Create sample local SQLite workspace database".to_string(),
                },
                SidebarAction {
                    id: "db-sql".to_string(),
                    label: "SQL".to_string(),
                    icon: "code-xml".to_string(),
                    command_id: "dbclient.openSqlConsole".to_string(),
                    tooltip: "Open SQL Console tab".to_string(),
                },
                SidebarAction {
                    id: "db-refresh".to_string(),
                    label: "Refresh".to_string(),
                    icon: "refresh-cw".to_string(),
                    command_id: "dbclient.refreshSchemas".to_string(),
                    tooltip: "Refresh schemas and tables".to_string(),
                },
            ],
        }],
        menus: vec![
            MenuEntry {
                id: "db-menu-sql".to_string(),
                location: "view/title".to_string(),
                label: "New SQL Console".to_string(),
                icon: "code-xml".to_string(),
                command_id: "dbclient.openSqlConsole".to_string(),
                group: "navigation".to_string(),
            },
            MenuEntry {
                id: "db-menu-conn".to_string(),
                location: "view/title".to_string(),
                label: "New Connection".to_string(),
                icon: "plus".to_string(),
                command_id: "dbclient.newConnection".to_string(),
                group: "navigation".to_string(),
            },
        ],
        commands: vec![
            CommandContribution {
                id: "dbclient.newConnection".to_string(),
                title: "New Connection".to_string(),
                category: "Database".to_string(),
                icon: "plus".to_string(),
                shortcut: "Cmd/Ctrl+Shift+N".to_string(),
                handler: "new-connection".to_string(),
                target: String::new(),
            },
            CommandContribution {
                id: "dbclient.openSqlConsole".to_string(),
                title: "Open SQL Console".to_string(),
                category: "Database".to_string(),
                icon: "code-xml".to_string(),
                shortcut: String::new(),
                handler: "open-sql".to_string(),
                target: String::new(),
            },
            CommandContribution {
                id: "dbclient.createSampleSqlite".to_string(),
                title: "Create Sample SQLite Database".to_string(),
                category: "Database".to_string(),
                icon: "file-plus".to_string(),
                shortcut: String::new(),
                handler: "create-sample-sqlite".to_string(),
                target: String::new(),
            },
            CommandContribution {
                id: "dbclient.refreshSchemas".to_string(),
                title: "Refresh Schemas".to_string(),
                category: "Database".to_string(),
                icon: "refresh-cw".to_string(),
                shortcut: String::new(),
                handler: "refresh-schemas".to_string(),
                target: String::new(),
            },
        ],
        status_items: vec![StatusContribution {
            id: "db-slot-status".to_string(),
            text: "DB Slot".to_string(),
            tooltip: "Open Database Explorer sidebar".to_string(),
            icon: "database".to_string(),
            alignment: "left".to_string(),
            command_id: "dbclient.openSqlConsole".to_string(),
        }],
        settings_schema: vec![
            SettingField {
                key: "dbclient.defaultLimit".to_string(),
                title: "Default Row Limit".to_string(),
                description: "Maximum rows loaded per page when opening a table.".to_string(),
                field_type: SettingFieldType::Select,
                default: Value::String("200".to_string()),
                options: vec!["50".into(), "100".into(), "200".into(), "500".into(), "1000".into()],
                group: "Query Grid".to_string(),
            },
            SettingField {
                key: "dbclient.safeReadOnlyDefault".to_string(),
                title: "Default Read-Only Mode".to_string(),
                description: "Block write statements on newly created connections by default.".to_string(),
                field_type: SettingFieldType::Boolean,
                default: Value::Bool(false),
                options: Vec::new(),
                group: "Safety".to_string(),
            },
            SettingField {
                key: "dbclient.autoFormatJsonCells".to_string(),
                title: "Pretty-Print JSON in Inspector".to_string(),
                description: "Automatically format JSON cell values in the secondary side bar inspector.".to_string(),
                field_type: SettingFieldType::Boolean,
                default: Value::Bool(true),
                options: Vec::new(),
                group: "Query Grid".to_string(),
            },
        ],
        connection_fields: Vec::new(),
        themes: Vec::new(),
        welcome_markdown: "# Database Client Extension\n\nInstalled by default with the `database` driver slot and the local SQLite driver.\n\n## Quick Start\n- Click **Databases** in the left Activity Bar to open your connections and schemas.\n- Click any table to open it in the main tab area with `WHERE`, `ORDER BY`, pagination, and Table ↔ JSON switching.\n- Install additional drivers (`driver-postgres`, `driver-mysql`, `driver-redis`, `driver-valkey`, `driver-clickhouse`, `driver-mongodb`, `driver-duckdb`, `driver-libsql`) from **Extensions** — they attach directly into this extension's slot.".to_string(),
    }
}

pub fn builtin_mcp_extension() -> PackageManifest {
    PackageManifest {
        schema_version: 2,
        id: DEFAULT_MCP_EXTENSION_ID.to_string(),
        kind: PackageKind::Extension,
        name: "MCP Server".to_string(),
        version: "0.2.0".to_string(),
        description: "Built-in Model Context Protocol JSON-RPC 2.0 stdio server exposing scoped read-only tools for installed drivers.".to_string(),
        author: "Unstring".to_string(),
        license: "MIT OR Apache-2.0".to_string(),
        repo_url: "https://github.com/andclient/ext-mcp-tools".to_string(),
        homepage: "https://aaclient.cc.cd/marketplace".to_string(),
        icon: "bot".to_string(),
        categories: vec!["mcp".into(), "automation".into(), "tools".into()],
        capabilities: vec!["mcp-server".into(), "commands".into(), "stdio-rpc".into()],
        verified: true,
        installed_by_default: true,
        provides_driver_slot: Some("mcp".to_string()),
        requires_extension: None,
        engine_type: None,
        adapter: None,
        entrypoint: None,
        download_url: None,
        sha256: None,
        activity_items: vec![ActivityItem {
            id: "mcp-explorer".to_string(),
            icon: "bot".to_string(),
            label: "MCP".to_string(),
            tooltip: "MCP Server — Registered tools & stdio integration".to_string(),
            order: 40,
            view_id: "mcp.tools".to_string(),
            location: ActivityLocation::Primary,
        }],
        sidebar_views: vec![SidebarView {
            id: "mcp.tools".to_string(),
            container_id: "mcp-explorer".to_string(),
            title: "MCP SERVER".to_string(),
            kind: "mcp-tools".to_string(),
            empty_message: "MCP tools are contributed by the shell and installed drivers.".to_string(),
            actions: vec![SidebarAction {
                id: "mcp-open-panel".to_string(),
                label: "Config".to_string(),
                icon: "braces".to_string(),
                command_id: "mcp.openInspector".to_string(),
                tooltip: "Open MCP Server configuration & tool schema".to_string(),
            }],
        }],
        menus: vec![MenuEntry {
            id: "mcp-menu-open".to_string(),
            location: "view/title".to_string(),
            label: "Open MCP Inspector".to_string(),
            icon: "braces".to_string(),
            command_id: "mcp.openInspector".to_string(),
            group: "navigation".to_string(),
        }],
        commands: vec![CommandContribution {
            id: "mcp.openInspector".to_string(),
            title: "Open MCP Server Inspector".to_string(),
            category: "MCP".to_string(),
            icon: "bot".to_string(),
            shortcut: String::new(),
            handler: "open-mcp".to_string(),
            target: String::new(),
        }],
        status_items: vec![StatusContribution {
            id: "mcp-ready".to_string(),
            text: "MCP Ready".to_string(),
            tooltip: "Built-in stdio MCP server ready (`andclient mcp serve`)".to_string(),
            icon: "bot".to_string(),
            alignment: "right".to_string(),
            command_id: "mcp.openInspector".to_string(),
        }],
        settings_schema: vec![
            SettingField {
                key: "mcp.readOnlyOnly".to_string(),
                title: "Enforce Read-Only Tools".to_string(),
                description: "Restrict MCP SQL execution to SELECT, WITH, EXPLAIN, and PRAGMA statements.".to_string(),
                field_type: SettingFieldType::Boolean,
                default: Value::Bool(true),
                options: Vec::new(),
                group: "Security".to_string(),
            },
            SettingField {
                key: "mcp.transport".to_string(),
                title: "Server Transport".to_string(),
                description: "Protocol transport used by `andclient mcp serve`.".to_string(),
                field_type: SettingFieldType::Select,
                default: Value::String("stdio".to_string()),
                options: vec!["stdio".into()],
                group: "Server".to_string(),
            },
        ],
        connection_fields: Vec::new(),
        themes: Vec::new(),
        welcome_markdown: "# MCP Server Extension\n\nExposes saved connections, schema inspection, and read-only queries via JSON-RPC 2.0 over stdio.\n\n```json\n{\n  \"command\": \"andclient\",\n  \"args\": [\"mcp\", \"serve\"]\n}\n```".to_string(),
    }
}

pub fn builtin_sqlite_driver() -> PackageManifest {
    PackageManifest {
        schema_version: 2,
        id: DEFAULT_SQLITE_DRIVER_ID.to_string(),
        kind: PackageKind::Driver,
        name: "SQLite Driver".to_string(),
        version: "0.2.0".to_string(),
        description: "Embedded local SQLite file driver with schema introspection, foreign keys, WHERE/ORDER BY filters, JSON view, and safe read-only mode.".to_string(),
        author: "Unstring".to_string(),
        license: "MIT OR Apache-2.0".to_string(),
        repo_url: "https://github.com/andclient/driver-sqlite".to_string(),
        homepage: "https://aaclient.cc.cd/marketplace".to_string(),
        icon: "file-code".to_string(),
        categories: vec!["sql".into(), "embedded".into(), "sqlite".into()],
        capabilities: vec!["sql".into(), "table_grid".into(), "json_view".into(), "where_filter".into(), "mcp_tools".into()],
        verified: true,
        installed_by_default: true,
        provides_driver_slot: None,
        requires_extension: Some(DEFAULT_DB_EXTENSION_ID.to_string()),
        engine_type: Some("sqlite".to_string()),
        adapter: Some("builtin:sqlite".to_string()),
        entrypoint: None,
        download_url: None,
        sha256: None,
        activity_items: Vec::new(),
        sidebar_views: Vec::new(),
        menus: vec![MenuEntry {
            id: "sqlite-sample-menu".to_string(),
            location: "view/title".to_string(),
            label: "New Sample SQLite DB".to_string(),
            icon: "file-plus".to_string(),
            command_id: "dbclient.createSampleSqlite".to_string(),
            group: "driver".to_string(),
        }],
        commands: Vec::new(),
        status_items: Vec::new(),
        settings_schema: vec![
            SettingField {
                key: "sqlite.foreignKeys".to_string(),
                title: "Enable Foreign Key Checks".to_string(),
                description: "Apply PRAGMA foreign_keys = ON when initializing workspace SQLite databases.".to_string(),
                field_type: SettingFieldType::Boolean,
                default: Value::Bool(true),
                options: Vec::new(),
                group: "Engine".to_string(),
            },
            SettingField {
                key: "sqlite.journalMode".to_string(),
                title: "Journal Mode".to_string(),
                description: "Preferred SQLite journal mode for local databases.".to_string(),
                field_type: SettingFieldType::Select,
                default: Value::String("WAL".to_string()),
                options: vec!["WAL".into(), "DELETE".into(), "TRUNCATE".into(), "MEMORY".into()],
                group: "Engine".to_string(),
            },
        ],
        connection_fields: vec![
            ConnectionField {
                key: "file_path".to_string(),
                label: "SQLite File Path".to_string(),
                field_type: ConnectionFieldType::Path,
                default: String::new(),
                placeholder: "/path/to/database.db".to_string(),
                required: true,
            },
            ConnectionField {
                key: "read_only".to_string(),
                label: "Read-Only Guardrail".to_string(),
                field_type: ConnectionFieldType::Boolean,
                default: "false".to_string(),
                placeholder: String::new(),
                required: false,
            },
        ],
        themes: Vec::new(),
        welcome_markdown: "# SQLite Driver\n\nBundled default driver attached to **Database Client** (`ext-dbclient`).\n\n- Open any local `.db` or `.sqlite` file from **Databases → Connect**.\n- Or click **Create Sample SQLite DB** to explore `organizations`, `users`, and `orders` with JSON metadata.\n- Configure journal mode and foreign key defaults in **Settings → SQLite Driver**.".to_string(),
    }
}

pub fn default_installed_packages() -> Vec<InstalledPackage> {
    let now = chrono::Utc::now().to_rfc3339();
    vec![
        InstalledPackage {
            manifest: builtin_dbclient_extension(),
            enabled: true,
            installed_at: now.clone(),
            local_path: "builtin://ext-dbclient".to_string(),
            builtin: true,
            verified_sha256: None,
        },
        InstalledPackage {
            manifest: builtin_mcp_extension(),
            enabled: true,
            installed_at: now.clone(),
            local_path: "builtin://ext-mcp-tools".to_string(),
            builtin: true,
            verified_sha256: None,
        },
        InstalledPackage {
            manifest: builtin_sqlite_driver(),
            enabled: true,
            installed_at: now,
            local_path: "builtin://driver-sqlite".to_string(),
            builtin: true,
            verified_sha256: None,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryState {
    pub packages: Vec<InstalledPackage>,
    #[serde(default)]
    pub setting_values: BTreeMap<String, Value>,
    #[serde(skip, default = "default_persist_true")]
    pub persist: bool,
}

fn default_persist_true() -> bool {
    true
}

impl RegistryState {
    pub fn installed_path() -> PathBuf {
        config_dir().join("installed_packages.json")
    }

    pub fn settings_path() -> PathBuf {
        config_dir().join("settings_values.json")
    }

    pub fn load_or_init() -> Self {
        let packages: Vec<InstalledPackage> = match load_json(&Self::installed_path()) {
            Some(list) => list,
            None => {
                let defaults = default_installed_packages();
                let _ = save_json(&Self::installed_path(), &defaults);
                defaults
            }
        };
        let setting_values: BTreeMap<String, Value> = load_json(&Self::settings_path()).unwrap_or_default();
        Self { packages, setting_values, persist: true }
    }

    pub fn save(&self) {
        if !self.persist {
            return;
        }
        let _ = save_json(&Self::installed_path(), &self.packages);
        let _ = save_json(&Self::settings_path(), &self.setting_values);
    }

    pub fn find(&self, id: &str) -> Option<&InstalledPackage> {
        self.packages.iter().find(|p| p.manifest.id == id)
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.find(id).is_some()
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.find(id).map(|p| p.enabled).unwrap_or(false)
    }

    pub fn is_engine_installed(&self, engine: EngineKind) -> bool {
        let did = driver_id_for_engine(engine);
        self.is_enabled(did)
    }

    pub fn dependents_of(&self, extension_id: &str) -> Vec<String> {
        self.packages
            .iter()
            .filter(|p| p.manifest.kind == PackageKind::Driver && p.manifest.requires_extension.as_deref() == Some(extension_id))
            .map(|p| p.manifest.id.clone())
            .collect()
    }

    pub fn enabled_dependents_of(&self, extension_id: &str) -> Vec<String> {
        self.packages
            .iter()
            .filter(|p| {
                p.enabled
                    && p.manifest.kind == PackageKind::Driver
                    && p.manifest.requires_extension.as_deref() == Some(extension_id)
            })
            .map(|p| p.manifest.id.clone())
            .collect()
    }

    /// Installs or updates a package while strictly enforcing that every driver requires an installed & enabled extension.
    pub fn install(
        &mut self,
        manifest: PackageManifest,
        catalog_hint: &[PackageManifest],
        local_path: String,
        verified_sha256: Option<String>,
    ) -> Result<InstalledPackage, InstallError> {
        if manifest.kind == PackageKind::Driver {
            let Some(req_id) = manifest.requires_extension.as_deref().filter(|s| !s.is_empty()) else {
                return Err(InstallError::MissingExtensionSlot(manifest.id));
            };
            if !self.is_enabled(req_id) {
                let req_name = catalog_hint
                    .iter()
                    .find(|m| m.id == req_id)
                    .map(|m| m.name.clone())
                    .or_else(|| self.find(req_id).map(|p| p.manifest.name.clone()))
                    .unwrap_or_else(|| req_id.to_string());
                return Err(InstallError::MissingExtension {
                    driver_id: manifest.id,
                    driver_name: manifest.name,
                    required_extension_id: req_id.to_string(),
                    required_extension_name: req_name,
                });
            }
        }

        // Seed default values for newly introduced settings fields
        for field in &manifest.settings_schema {
            if !self.setting_values.contains_key(&field.key) {
                self.setting_values.insert(field.key.clone(), field.default.clone());
            }
        }

        let record = InstalledPackage {
            manifest: manifest.clone(),
            enabled: true,
            installed_at: chrono::Utc::now().to_rfc3339(),
            local_path,
            builtin: manifest.installed_by_default && self.find(&manifest.id).map(|p| p.builtin).unwrap_or(false),
            verified_sha256,
        };
        if let Some(pos) = self.packages.iter().position(|p| p.manifest.id == manifest.id) {
            self.packages[pos] = record.clone();
        } else {
            self.packages.push(record.clone());
        }
        self.save();
        Ok(record)
    }

    pub fn uninstall(&mut self, id: &str, cascade: bool) -> Result<Vec<String>, InstallError> {
        let deps = self.dependents_of(id);
        if !deps.is_empty() && !cascade {
            return Err(InstallError::HasDependents(id.to_string(), deps));
        }
        let mut removed = vec![id.to_string()];
        if cascade {
            removed.extend(deps.clone());
            self.packages.retain(|p| p.manifest.id != id && !deps.contains(&p.manifest.id));
        } else {
            self.packages.retain(|p| p.manifest.id != id);
        }
        self.save();
        Ok(removed)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), InstallError> {
        if !enabled {
            let deps = self.enabled_dependents_of(id);
            if !deps.is_empty() {
                return Err(InstallError::HasDependents(id.to_string(), deps));
            }
        }
        if let Some(pkg) = self.packages.iter_mut().find(|p| p.manifest.id == id) {
            pkg.enabled = enabled;
            self.save();
        }
        Ok(())
    }

    pub fn setting_bool(&self, key: &str, fallback: bool) -> bool {
        self.setting_values.get(key).and_then(Value::as_bool).unwrap_or(fallback)
    }

    pub fn setting_string(&self, key: &str, fallback: &str) -> String {
        match self.setting_values.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => fallback.to_string(),
        }
    }

    pub fn set_setting(&mut self, key: impl Into<String>, value: Value) {
        self.setting_values.insert(key.into(), value);
        self.save();
    }

    pub fn contributed_activities(&self, location: ActivityLocation) -> Vec<ContributedActivity> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for item in &pkg.manifest.activity_items {
                if item.location == location {
                    out.push(ContributedActivity {
                        owner_id: pkg.manifest.id.clone(),
                        owner_name: pkg.manifest.name.clone(),
                        item: item.clone(),
                    });
                }
            }
        }
        out.sort_by_key(|a| (a.item.order, a.item.label.clone()));
        out
    }

    pub fn sidebar_views_for_container(&self, container_id: &str) -> Vec<(String, SidebarView)> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for v in &pkg.manifest.sidebar_views {
                if v.container_id == container_id {
                    out.push((pkg.manifest.id.clone(), v.clone()));
                }
            }
        }
        out
    }

    pub fn contributed_menus(&self, location: &str) -> Vec<ContributedMenu> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for entry in &pkg.manifest.menus {
                if entry.location == location {
                    out.push(ContributedMenu {
                        owner_id: pkg.manifest.id.clone(),
                        entry: entry.clone(),
                    });
                }
            }
        }
        out
    }

    pub fn contributed_commands(&self) -> Vec<ContributedCommand> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for cmd in &pkg.manifest.commands {
                out.push(ContributedCommand {
                    owner_id: pkg.manifest.id.clone(),
                    owner_name: pkg.manifest.name.clone(),
                    command: cmd.clone(),
                });
            }
        }
        out
    }

    pub fn contributed_status_items(&self, alignment: &str) -> Vec<ContributedStatus> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for item in &pkg.manifest.status_items {
                if item.alignment == alignment {
                    out.push(ContributedStatus {
                        owner_id: pkg.manifest.id.clone(),
                        item: item.clone(),
                    });
                }
            }
        }
        out
    }

    pub fn contributed_settings(&self) -> Vec<ContributedSettingGroup> {
        self.packages
            .iter()
            .filter(|p| p.enabled && !p.manifest.settings_schema.is_empty())
            .map(|p| ContributedSettingGroup {
                owner_id: p.manifest.id.clone(),
                owner_name: p.manifest.name.clone(),
                owner_kind: p.manifest.kind,
                fields: p.manifest.settings_schema.clone(),
            })
            .collect()
    }

    pub fn installed_drivers_for_slot(&self, slot: &str) -> Vec<&InstalledPackage> {
        self.packages
            .iter()
            .filter(|p| {
                p.enabled
                    && p.manifest.kind == PackageKind::Driver
                    && p.manifest.requires_extension.as_deref().is_some_and(|req| {
                        self.find(req)
                            .is_some_and(|ext| ext.enabled && ext.manifest.provides_driver_slot.as_deref() == Some(slot))
                    })
            })
            .collect()
    }

    pub fn installed_drivers_for_extension(&self, ext_id: &str) -> Vec<&InstalledPackage> {
        self.packages
            .iter()
            .filter(|p| {
                p.manifest.kind == PackageKind::Driver
                    && p.manifest.requires_extension.as_deref() == Some(ext_id)
            })
            .collect()
    }

    pub fn installed_themes(&self) -> Vec<(String, ThemePalette)> {
        let mut out = Vec::new();
        for pkg in &self.packages {
            if !pkg.enabled {
                continue;
            }
            for theme in &pkg.manifest.themes {
                out.push((pkg.manifest.id.clone(), theme.clone()));
            }
        }
        out
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let mut exts = 0;
        let mut drvs = 0;
        let mut themes = 0;
        for p in &self.packages {
            if !p.enabled {
                continue;
            }
            match p.manifest.kind {
                PackageKind::Extension => exts += 1,
                PackageKind::Driver => drvs += 1,
                PackageKind::Theme => themes += 1,
                _ => {}
            }
        }
        (exts, drvs, themes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_api_ext() -> PackageManifest {
        PackageManifest {
            schema_version: 2,
            id: "ext-api-client".into(),
            kind: PackageKind::Extension,
            name: "API Client".into(),
            version: "0.2.0".into(),
            description: "HTTP workbench".into(),
            author: "Unstring".into(),
            license: "MIT".into(),
            repo_url: String::new(),
            homepage: String::new(),
            icon: "globe".into(),
            categories: vec![],
            capabilities: vec![],
            verified: true,
            installed_by_default: false,
            provides_driver_slot: Some("api-client".into()),
            requires_extension: None,
            engine_type: None,
            adapter: None,
            entrypoint: None,
            download_url: None,
            sha256: None,
            activity_items: vec![ActivityItem {
                id: "api-explorer".into(),
                icon: "globe".into(),
                label: "API".into(),
                tooltip: "API Client".into(),
                order: 30,
                view_id: "api.collections".into(),
                location: ActivityLocation::Primary,
            }],
            sidebar_views: vec![],
            menus: vec![],
            commands: vec![],
            status_items: vec![],
            settings_schema: vec![SettingField {
                key: "api.timeout".into(),
                title: "Timeout".into(),
                description: "Seconds".into(),
                field_type: SettingFieldType::Number,
                default: Value::Number(15.into()),
                options: vec![],
                group: "Network".into(),
            }],
            connection_fields: vec![],
            themes: vec![],
            welcome_markdown: String::new(),
        }
    }

    fn sample_http_driver() -> PackageManifest {
        PackageManifest {
            id: "driver-http-rest".into(),
            kind: PackageKind::Driver,
            name: "HTTP REST Driver".into(),
            provides_driver_slot: None,
            requires_extension: Some("ext-api-client".into()),
            engine_type: Some("http-api".into()),
            adapter: Some("builtin:http-api".into()),
            activity_items: vec![],
            settings_schema: vec![],
            ..sample_api_ext()
        }
    }

    #[test]
    fn defaults_and_strict_extension_dependency_gate() {
        let mut reg = RegistryState {
            packages: default_installed_packages(),
            setting_values: BTreeMap::new(),
            persist: false,
        };
        assert_eq!(reg.counts(), (2, 1, 0));
        assert!(reg.is_enabled(DEFAULT_DB_EXTENSION_ID));
        assert!(reg.is_enabled(DEFAULT_MCP_EXTENSION_ID));
        assert!(reg.is_enabled(DEFAULT_SQLITE_DRIVER_ID));
        assert!(!reg.is_enabled("driver-postgres"));
        assert!(!reg.is_enabled("ext-api-client"));

        let api_ext = sample_api_ext();
        let http_drv = sample_http_driver();

        // Direct driver install without parent extension must be denied
        let err = reg.install(http_drv.clone(), &[api_ext.clone()], "local".into(), None).unwrap_err();
        assert!(matches!(err, InstallError::MissingExtension { required_extension_id, .. } if required_extension_id == "ext-api-client"));

        // Installing extension registers its Activity Bar icon and Settings group
        reg.install(api_ext, &[], "local".into(), None).unwrap();
        assert!(reg.contributed_activities(ActivityLocation::Primary).iter().any(|a| a.item.id == "api-explorer"));
        assert!(reg.contributed_settings().iter().any(|g| g.owner_id == "ext-api-client"));

        // Now driver install succeeds
        reg.install(http_drv, &[], "local".into(), None).unwrap();
        assert!(reg.is_enabled("driver-http-rest"));

        // Cannot disable or uninstall extension without cascade while driver depends on it
        assert!(matches!(reg.set_enabled("ext-api-client", false), Err(InstallError::HasDependents(..))));
        assert!(matches!(reg.uninstall("ext-api-client", false), Err(InstallError::HasDependents(..))));
    }
}
