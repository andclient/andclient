//! Original shared workbench state managing connections, preferences, query history, logs,
//! inspector selection, marketplace sync, and release checks.

use andclient_core::{
    ConnProfile, QueryResult, ReleaseManifest, TableInfo, UiPreferences, config_dir, data_dir,
    load_json, process_rss_mb, save_json, MarketplacePackage,
};
use andclient_drivers::{DriverHub, create_sample_sqlite_db};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum InspectorPayload {
    Cell { column: String, value: String, row_json: String },
    Message { title: String, body: String },
}

pub struct WorkbenchStore {
    pub hub: Arc<DriverHub>,
    pub prefs: UiPreferences,
    pub connections: Vec<ConnProfile>,
    pub active_connection_id: Option<String>,
    pub tables_cache: BTreeMap<String, Vec<TableInfo>>,
    pub logs: Vec<String>,
    pub inspector: InspectorPayload,
    pub marketplace: Vec<MarketplacePackage>,
    pub marketplace_status: String,
    pub latest_release: Option<ReleaseManifest>,
    pub release_status: String,
    pub last_rss_mb: f64,
    pub last_query_summary: String,
}

impl WorkbenchStore {
    pub fn prefs_path() -> PathBuf {
        config_dir().join("preferences.json")
    }

    pub fn connections_path() -> PathBuf {
        config_dir().join("connections.json")
    }

    pub fn sample_db_path() -> PathBuf {
        data_dir().join("workspace-sample.db")
    }

    pub fn load() -> Self {
        let hub = Arc::new(DriverHub::new().expect("initialize database runtime"));
        let prefs: UiPreferences = load_json(&Self::prefs_path()).unwrap_or_default();
        let mut connections: Vec<ConnProfile> = load_json(&Self::connections_path()).unwrap_or_default();
        let mut tables_cache = BTreeMap::new();
        let mut logs = vec![format!(
            "[{}] andclient v{} started — memory {:.1} MB RSS",
            chrono::Local::now().format("%H:%M:%S"),
            env!("CARGO_PKG_VERSION"),
            process_rss_mb()
        )];

        // Auto-create a real local SQLite workspace DB on first run so users can query immediately.
        if connections.is_empty() {
            let db_path = Self::sample_db_path();
            if let Ok(profile) = create_sample_sqlite_db(&db_path) {
                logs.push(format!("Created local SQLite workspace DB at {}", db_path.display()));
                connections.push(profile);
                let _ = save_json(&Self::connections_path(), &connections);
            }
        }

        let active_connection_id = connections.first().map(|c| c.id.clone());
        if let Some(first) = connections.first() {
            if let Ok(tables) = hub.list_tables(first) {
                tables_cache.insert(first.id.clone(), tables);
            }
        }

        Self {
            hub,
            prefs,
            connections,
            active_connection_id,
            tables_cache,
            logs,
            inspector: InspectorPayload::Message {
                title: "Inspector".to_string(),
                body: "Click any cell or row in a Table view to inspect its full selectable text and formatted JSON here.".to_string(),
            },
            marketplace: Vec::new(),
            marketplace_status: "Not synced yet — click Refresh to fetch from https://aaclient.cc.cd".to_string(),
            latest_release: None,
            release_status: format!("Current version: v{}", env!("CARGO_PKG_VERSION")),
            last_rss_mb: process_rss_mb(),
            last_query_summary: "Ready".to_string(),
        }
    }

    pub fn save_prefs(&self) {
        let _ = save_json(&Self::prefs_path(), &self.prefs);
    }

    pub fn save_connections(&self) {
        let _ = save_json(&Self::connections_path(), &self.connections);
    }

    pub fn active_connection(&self) -> Option<&ConnProfile> {
        let id = self.active_connection_id.as_deref()?;
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn find_connection(&self, id: &str) -> Option<&ConnProfile> {
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        let stamp = chrono::Local::now().format("%H:%M:%S");
        self.logs.push(format!("[{stamp}] {}", msg.into()));
        if self.logs.len() > 500 {
            let overflow = self.logs.len() - 500;
            self.logs.drain(0..overflow);
        }
        self.last_rss_mb = process_rss_mb();
    }

    pub fn logs_text(&self) -> String {
        self.logs.join("\n")
    }

    pub fn refresh_tables(&mut self, conn_id: &str) -> Result<usize, String> {
        let Some(profile) = self.find_connection(conn_id).cloned() else {
            return Err("Connection not found".to_string());
        };
        let tables = self.hub.list_tables(&profile).map_err(|e| e.to_string())?;
        let count = tables.len();
        self.tables_cache.insert(conn_id.to_string(), tables);
        self.push_log(format!("Loaded {count} objects from '{}'", profile.name));
        Ok(count)
    }

    pub fn create_and_select_sample_sqlite(&mut self) -> Result<ConnProfile, String> {
        let db_path = data_dir().join(format!("sample-{}.db", uuid::Uuid::new_v4().simple()));
        let profile = create_sample_sqlite_db(&db_path).map_err(|e| e.to_string())?;
        self.connections.push(profile.clone());
        self.active_connection_id = Some(profile.id.clone());
        self.save_connections();
        let _ = self.refresh_tables(&profile.id);
        self.push_log(format!("Created SQLite sample DB: {}", db_path.display()));
        Ok(profile)
    }

    pub fn record_query_summary(&mut self, result: &QueryResult) {
        self.last_query_summary = format!("{} rows · {} ms", result.rows.len(), result.elapsed_ms);
        self.push_log(format!(
            "SQL ({} ms, {} rows): {}",
            result.elapsed_ms,
            result.rows.len(),
            result.executed_sql.replace('\n', " ").chars().take(120).collect::<String>()
        ));
    }
}
