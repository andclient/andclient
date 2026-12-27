//! Core models, SQL safety guards, filter query builders, exporters, manifest registry, and memory diagnostics.

pub mod registry;
pub mod spatial;
pub use registry::*;
pub use spatial::*;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessesToUpdate, System};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("connection error: {0}")]
    Connection(String),
    #[error("query error: {0}")]
    Query(String),
    #[error("blocked by read-only mode: {0}")]
    ReadOnly(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EngineKind {
    Sqlite,
    Postgres,
    Mysql,
    Redis,
    Valkey,
    Clickhouse,
    HttpApi,
}

impl EngineKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sqlite => "SQLite",
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL / MariaDB",
            Self::Redis => "Redis",
            Self::Valkey => "Valkey",
            Self::Clickhouse => "ClickHouse",
            Self::HttpApi => "HTTP API",
        }
    }

    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::Postgres => Some(5432),
            Self::Mysql => Some(3306),
            Self::Redis | Self::Valkey => Some(6379),
            Self::Clickhouse => Some(8123),
            Self::Sqlite | Self::HttpApi => None,
        }
    }

    pub fn is_sql(self) -> bool {
        matches!(self, Self::Sqlite | Self::Postgres | Self::Mysql | Self::Clickhouse)
    }

    pub fn quote_ident(self, name: &str) -> String {
        match self {
            Self::Mysql => format!("`{}`", name.replace('`', "``")),
            _ => format!("\"{}\"", name.replace('"', "\"\"")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnProfile {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub host: String,
    pub port: Option<u16>,
    pub database: String,
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub use_tls: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub extra_fields: BTreeMap<String, String>,
}

impl ConnProfile {
    pub fn sqlite(name: impl Into<String>, file_path: impl Into<String>) -> Self {
        Self {
            id: format!("c_{}", Uuid::new_v4().simple()),
            name: name.into(),
            engine: EngineKind::Sqlite,
            host: String::new(),
            port: None,
            database: "main".to_string(),
            username: String::new(),
            password: String::new(),
            file_path: file_path.into(),
            url: String::new(),
            use_tls: false,
            read_only: false,
            extra_fields: BTreeMap::new(),
        }
    }

    pub fn endpoint_label(&self) -> String {
        match self.engine {
            EngineKind::Sqlite => self.file_path.clone(),
            EngineKind::HttpApi | EngineKind::Clickhouse => self.url.clone(),
            _ => format!("{}:{}", self.host, self.port.unwrap_or_else(|| self.engine.default_port().unwrap_or(0))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CellValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(String),
    Text(String),
    Temporal(String),
    Uuid(String),
    Network(String),
    Bytes(Vec<u8>),
    Json(Value),
    Geometry {
        wkt: String,
        #[serde(default)]
        srid: Option<u32>,
        #[serde(default)]
        summary: String,
        #[serde(default)]
        geojson: Option<Value>,
        #[serde(default)]
        bbox: Option<[f64; 4]>,
    },
}

impl CellValue {
    pub fn display(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => format!("{f}"),
            Self::Decimal(s) | Self::Text(s) | Self::Temporal(s) | Self::Uuid(s) | Self::Network(s) => s.clone(),
            Self::Bytes(b) => {
                let take = b.len().min(32);
                let hex = b[..take].iter().map(|x| format!("{x:02x}")).collect::<String>();
                if b.len() > 32 { format!("0x{hex}… ({} B)", b.len()) } else { format!("0x{hex}") }
            }
            Self::Json(v) => v.to_string(),
            Self::Geometry { summary, wkt, srid, .. } => {
                if !summary.is_empty() {
                    summary.clone()
                } else if let Some(sr) = srid {
                    format!("{wkt} · SRID {sr}")
                } else {
                    wkt.clone()
                }
            }
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => Value::Number((*i).into()),
            Self::Float(f) => serde_json::Number::from_f64(*f).map(Value::Number).unwrap_or(Value::Null),
            Self::Decimal(s) | Self::Text(s) | Self::Temporal(s) | Self::Uuid(s) | Self::Network(s) => Value::String(s.clone()),
            Self::Bytes(_b) => Value::String(self.display()),
            Self::Json(v) => v.clone(),
            Self::Geometry { geojson, wkt, srid, .. } => geojson.clone().unwrap_or_else(|| {
                serde_json::json!({ "wkt": wkt, "srid": srid })
            }),
        }
    }

    pub fn to_sql_literal(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Bool(b) => if *b { "1".to_string() } else { "0".to_string() },
            Self::Int(i) => i.to_string(),
            Self::Float(f) => format!("{f}"),
            Self::Decimal(s) => s.clone(),
            Self::Text(s) | Self::Temporal(s) | Self::Uuid(s) | Self::Network(s) => format!("'{}'", s.replace('\'', "''")),
            Self::Bytes(b) => format!("X'{}'", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
            Self::Json(v) => format!("'{}'", v.to_string().replace('\'', "''")),
            Self::Geometry { wkt, srid, .. } => {
                let esc = wkt.replace('\'', "''");
                match srid {
                    Some(sr) => format!("ST_GeomFromText('{esc}', {sr})"),
                    None => format!("ST_GeomFromText('{esc}')"),
                }
            }
        }
    }

    pub fn parse_edited(raw: &str, treat_as_null: bool, prev: &CellValue) -> Self {
        if treat_as_null || raw.eq_ignore_ascii_case("NULL") {
            return Self::Null;
        }
        match prev {
            Self::Int(_) => raw.trim().parse::<i64>().map(Self::Int).unwrap_or_else(|_| Self::Text(raw.to_string())),
            Self::Float(_) => raw.trim().parse::<f64>().map(Self::Float).unwrap_or_else(|_| Self::Text(raw.to_string())),
            Self::Decimal(_) => Self::Decimal(raw.trim().to_string()),
            Self::Bool(_) => match raw.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Self::Bool(true),
                "false" | "0" | "no" => Self::Bool(false),
                _ => Self::Text(raw.to_string()),
            },
            Self::Json(_) => serde_json::from_str::<Value>(raw).map(Self::Json).unwrap_or_else(|_| Self::Text(raw.to_string())),
            Self::Geometry { srid, .. } => Self::Geometry {
                wkt: raw.trim().to_string(),
                srid: *srid,
                summary: raw.trim().to_string(),
                geojson: None,
                bbox: None,
            },
            Self::Uuid(_) => Self::Uuid(raw.trim().to_string()),
            Self::Temporal(_) => Self::Temporal(raw.trim().to_string()),
            Self::Network(_) => Self::Network(raw.trim().to_string()),
            _ => {
                if spatial::is_wkt_geometry(raw) {
                    Self::Geometry {
                        wkt: raw.trim().to_string(),
                        srid: Some(4326),
                        summary: raw.trim().to_string(),
                        geojson: None,
                        bbox: None,
                    }
                } else {
                    Self::Text(raw.to_string())
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnInfo {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub primary_key: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IndexInfo {
    pub name: String,
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ForeignKeyInfo {
    pub column: String,
    pub ref_table: String,
    pub ref_column: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DbUserInfo {
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableInfo {
    pub schema: String,
    pub name: String,
    pub kind: String,
    pub row_estimate: Option<i64>,
    pub columns: Vec<ColumnInfo>,
    #[serde(default)]
    pub indexes: Vec<IndexInfo>,
    #[serde(default)]
    pub foreign_keys: Vec<ForeignKeyInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DatabaseSchemaInfo {
    #[serde(default)]
    pub tables: Vec<TableInfo>,
    #[serde(default)]
    pub views: Vec<TableInfo>,
    #[serde(default)]
    pub triggers: Vec<(String, String)>,
    #[serde(default)]
    pub users: Vec<DbUserInfo>,
    #[serde(default)]
    pub props: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionState {
    Active,
    Paused,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbSession {
    pub id: String,
    pub conn_id: String,
    pub label: String,
    pub state: SessionState,
    pub opened_at: String,
    pub queries_run: u64,
    pub last_latency_ms: Option<u64>,
    pub last_sql: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<ColumnInfo>,
    pub rows: Vec<Vec<CellValue>>,
    pub affected_rows: Option<u64>,
    pub elapsed_ms: u64,
    pub executed_sql: String,
}

impl QueryResult {
    pub fn empty(sql: impl Into<String>) -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            affected_rows: None,
            elapsed_ms: 0,
            executed_sql: sql.into(),
        }
    }

    pub fn row_as_json(&self, row_ix: usize) -> Value {
        let mut map = serde_json::Map::new();
        if let Some(row) = self.rows.get(row_ix) {
            for (ci, col) in self.columns.iter().enumerate() {
                map.insert(col.name.clone(), row.get(ci).map(CellValue::to_json).unwrap_or(Value::Null));
            }
        }
        Value::Object(map)
    }

    pub fn to_json_pretty(&self) -> String {
        let docs: Vec<Value> = (0..self.rows.len()).map(|i| self.row_as_json(i)).collect();
        serde_json::to_string_pretty(&docs).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn to_delimited(&self, delim: char) -> String {
        let esc = |s: &str| {
            if s.contains(delim) || s.contains('"') || s.contains('\n') {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        };
        let mut out = String::new();
        out.push_str(&self.columns.iter().map(|c| esc(&c.name)).collect::<Vec<_>>().join(&delim.to_string()));
        out.push('\n');
        for row in &self.rows {
            let line = row
                .iter()
                .map(|c| match c {
                    CellValue::Null => String::new(),
                    other => esc(&other.display()),
                })
                .collect::<Vec<_>>()
                .join(&delim.to_string());
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    pub fn to_sql_inserts(&self, table: &str, engine: EngineKind) -> String {
        let cols = self.columns.iter().map(|c| engine.quote_ident(&c.name)).collect::<Vec<_>>().join(", ");
        let tbl = engine.quote_ident(table);
        let mut out = String::new();
        for row in &self.rows {
            let vals = row
                .iter()
                .map(|c| match c {
                    CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
                    other => other.to_sql_literal(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("INSERT INTO {tbl} ({cols}) VALUES ({vals});\n"));
        }
        out
    }
}

/// Builds a safe paginated SELECT query with optional `WHERE` and `ORDER BY` clauses.
pub fn build_table_query(
    engine: EngineKind,
    schema: &str,
    table: &str,
    where_clause: &str,
    order_by: &str,
    limit: usize,
    offset: usize,
) -> String {
    let target = if schema.is_empty() || schema == "main" {
        engine.quote_ident(table)
    } else {
        format!("{}.{}", engine.quote_ident(schema), engine.quote_ident(table))
    };
    let mut sql = format!("SELECT * FROM {target}");
    let w = where_clause.trim().trim_start_matches("WHERE").trim_start_matches("where").trim();
    if !w.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(w);
    }
    let o = order_by.trim().trim_start_matches("ORDER BY").trim_start_matches("order by").trim();
    if !o.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(o);
    }
    sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
    sql
}

pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;

    while let Some(c) = chars.next() {
        if in_line_comment {
            cur.push(c);
            if c == '\n' {
                in_line_comment = false;
            }
            continue;
        }
        if in_single {
            cur.push(c);
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    cur.push(chars.next().unwrap());
                } else {
                    in_single = false;
                }
            }
            continue;
        }
        if in_double {
            cur.push(c);
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push(chars.next().unwrap());
                } else {
                    in_double = false;
                }
            }
            continue;
        }
        if c == '-' && chars.peek() == Some(&'-') {
            cur.push(c);
            cur.push(chars.next().unwrap());
            in_line_comment = true;
        } else if c == '\'' {
            cur.push(c);
            in_single = true;
        } else if c == '"' {
            cur.push(c);
            in_double = true;
        } else if c == ';' {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

pub fn ensure_read_only_sql(sql: &str) -> Result<(), CoreError> {
    for stmt in split_sql_statements(sql) {
        let mut s = stmt.trim();
        while let Some(rest) = s.strip_prefix("--") {
            s = rest.split_once('\n').map(|(_, r)| r.trim()).unwrap_or("");
        }
        let first = s
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        if !matches!(first.as_str(), "" | "SELECT" | "WITH" | "EXPLAIN" | "SHOW" | "DESCRIBE" | "DESC" | "PRAGMA") {
            return Err(CoreError::ReadOnly(format!("statement starting with {first} is blocked")));
        }
    }
    Ok(())
}

pub fn redact_secrets(text: &str) -> String {
    let re_home = regex::Regex::new(r"/(?:Users|home)/[^/\s]+").unwrap();
    let re_pw = regex::Regex::new(r"(?i)(password|secret|token|api[_-]?key)\s*[:=]\s*[^\s,;]+").unwrap();
    let step1 = re_home.replace_all(text, "<home>");
    re_pw.replace_all(&step1, "$1=<redacted>").into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DensityPreset {
    Compact,
    #[default]
    Normal,
    Relaxed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum KeymapPreset {
    #[default]
    Standard,
    Classic,
    Compact,
    Grid,
    Chord,
}

impl KeymapPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Classic => "Classic",
            Self::Compact => "Compact",
            Self::Grid => "Grid",
            Self::Chord => "Chord",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiPreferences {
    pub onboarding_done: bool,
    pub dark_mode: bool,
    #[serde(default)]
    pub high_contrast: bool,
    #[serde(default = "default_theme_preset")]
    pub theme_preset: String,
    pub theme_name: String,
    #[serde(default)]
    pub active_theme_id: Option<String>,
    pub density: DensityPreset,
    pub radius_px: f32,
    #[serde(default = "default_true")]
    pub gapped_mode: bool,
    #[serde(default = "default_true")]
    pub nested_gapped_mode: bool,
    #[serde(default = "default_dock_gap")]
    pub dock_gap_px: f32,
    #[serde(default = "default_nested_gap")]
    pub dock_nested_gap_px: f32,
    #[serde(default = "default_focus_ring")]
    pub focus_ring_px: f32,
    #[serde(default = "default_true")]
    pub volcano_tabs: bool,
    #[serde(default = "default_true")]
    pub show_activity_bar: bool,
    #[serde(default = "default_true")]
    pub show_status_bar: bool,
    #[serde(default = "default_mode")]
    pub workspace_mode: String,
    pub font_size_px: f32,
    pub ui_font: String,
    pub mono_font: String,
    #[serde(default)]
    pub terminal_font: String,
    pub keymap: KeymapPreset,
    pub developer_mode: bool,
    pub crash_reports_enabled: bool,
    pub telemetry_enabled: bool,
    pub marketplace_url: String,
    pub release_manifest_url: String,
}

fn default_true() -> bool { true }
fn default_theme_preset() -> String { "Volcano Cobalt".to_string() }
fn default_dock_gap() -> f32 { 4.0 }
fn default_nested_gap() -> f32 { 0.0 }
fn default_focus_ring() -> f32 { 1.5 }
fn default_mode() -> String { "db".to_string() }

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            onboarding_done: false,
            dark_mode: true,
            high_contrast: false,
            theme_preset: "Volcano Cobalt".to_string(),
            theme_name: "Volcano Cobalt".to_string(),
            active_theme_id: None,
            density: DensityPreset::Normal,
            radius_px: 8.0,
            gapped_mode: true,
            nested_gapped_mode: false,
            dock_gap_px: 4.0,
            dock_nested_gap_px: 0.0,
            focus_ring_px: 1.5,
            volcano_tabs: true,
            show_activity_bar: true,
            show_status_bar: true,
            workspace_mode: "db".to_string(),
            font_size_px: 13.0,
            ui_font: ".SystemUIFont".to_string(),
            mono_font: "Menlo".to_string(),
            terminal_font: String::new(),
            keymap: KeymapPreset::Standard,
            developer_mode: false,
            crash_reports_enabled: true,
            telemetry_enabled: false,
            marketplace_url: "https://aaclient.cc.cd/api/v1/marketplace/registry.json".to_string(),
            release_manifest_url: "https://aaclient.cc.cd/release-manifest.json".to_string(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("cd", "cc.aaclient", "andclient")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".andclient"))
}

pub fn data_dir() -> PathBuf {
    directories::ProjectDirs::from("cd", "cc.aaclient", "andclient")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".andclient/data"))
}

pub fn load_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Returns total resident memory (MB) for `andclient` PLUS all descendant child processes
/// (drivers, embedded runtimes, PTY shells). Cached for 2 seconds so calling from UI render
/// never allocates `sysinfo::System` at 60 FPS!
pub fn process_rss_mb() -> f64 {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static CACHE: OnceLock<Mutex<(Instant, f64, System)>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| {
        let mut sys = System::new();
        let val = sample_tree_mb(&mut sys);
        Mutex::new((Instant::now(), val, sys))
    });
    if let Ok(mut guard) = cell.lock() {
        if guard.0.elapsed() >= Duration::from_secs(2) {
            let val = sample_tree_mb(&mut guard.2);
            guard.0 = Instant::now();
            guard.1 = val;
        }
        return guard.1;
    }
    0.0
}

fn sample_tree_mb(sys: &mut System) -> f64 {
    let my_pid = Pid::from_u32(std::process::id());
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut tree = std::collections::BTreeSet::new();
    tree.insert(my_pid);
    // Collect direct & transitive child processes (e.g., shell PTYs, spawned drivers)
    loop {
        let mut added = false;
        for (pid, proc_info) in sys.processes() {
            if let Some(parent) = proc_info.parent() {
                if tree.contains(&parent) && tree.insert(*pid) {
                    added = true;
                }
            }
        }
        if !added {
            break;
        }
    }
    let mut total_bytes = 0u64;
    for pid in tree {
        if let Some(p) = sys.process(pid) {
            total_bytes = total_bytes.saturating_add(p.memory());
        }
    }
    total_bytes as f64 / (1024.0 * 1024.0)
}

#[derive(Debug, Clone, Deserialize)]
pub struct MarketplacePackage {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub repo_url: String,
    pub latest_version: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub verified: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub tag_name: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub assets: serde_json::Map<String, Value>,
}
