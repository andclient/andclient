//! Shared workbench state managing the dynamic package registry, connections,
//! schema cache, settings, themes, problems, logs, inspector payload, and marketplace catalog.

use andclient_core::{
    ConnProfile, InstallError, InstalledPackage, PackageManifest, QueryResult, RegistryState,
    ReleaseManifest, TableInfo, ThemePalette, UiPreferences, config_dir, data_dir, load_json,
    process_rss_mb, save_json,
};
use andclient_drivers::{
    DriverHub, create_sample_sqlite_db, download_and_cache_package, fetch_marketplace_manifests,
    report_package_download,
};
use gpui_kit::{Hsla, rgba};
use std::collections::BTreeMap;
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

pub struct WorkbenchStore {
    pub hub: Arc<DriverHub>,
    pub prefs: UiPreferences,
    pub registry: RegistryState,
    pub connections: Vec<ConnProfile>,
    pub active_connection_id: Option<String>,
    pub tables_cache: BTreeMap<String, Vec<TableInfo>>,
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
        let hub = Arc::new(DriverHub::new().expect("initialize runtime"));
        let prefs: UiPreferences = load_json(&Self::prefs_path()).unwrap_or_default();
        let registry = RegistryState::load_or_init();
        let mut connections: Vec<ConnProfile> = load_json(&Self::connections_path()).unwrap_or_default();
        let mut tables_cache = BTreeMap::new();
        let (ext_count, drv_count, theme_count) = registry.counts();
        let mut logs = vec![format!(
            "[{}] andclient v{} started — {:.1} MB RSS · {} ext, {} drv, {} theme packs active",
            chrono::Local::now().format("%H:%M:%S"),
            env!("CARGO_PKG_VERSION"),
            process_rss_mb(),
            ext_count,
            drv_count,
            theme_count
        )];

        // On first run, seed a real local SQLite database so the default SQLite driver works immediately.
        if connections.is_empty() && registry.is_enabled("driver-sqlite") {
            let db_path = Self::sample_db_path();
            if let Ok(profile) = create_sample_sqlite_db(&db_path) {
                logs.push(format!("Created local SQLite workspace DB at {}", db_path.display()));
                connections.push(profile);
                let _ = save_json(&Self::connections_path(), &connections);
            }
        }

        let active_connection_id = connections.first().map(|c| c.id.clone());
        if let Some(first) = connections.first()
            && let Ok(tables) = hub.list_tables(first)
        {
            tables_cache.insert(first.id.clone(), tables);
        }

        Self {
            hub,
            prefs,
            registry,
            connections,
            active_connection_id,
            tables_cache,
            logs,
            problems: Vec::new(),
            inspector: InspectorPayload::Message {
                title: "Inspector".to_string(),
                body: "Select a cell or row in a Table view, or click a package in Extensions, to inspect structured values and JSON here.".to_string(),
            },
            marketplace_catalog: Vec::new(),
            marketplace_status: "Not synced yet — click Refresh in Extensions to fetch live packages from https://aaclient.cc.cd".to_string(),
            latest_release: None,
            release_status: format!("Current version: v{}", env!("CARGO_PKG_VERSION")),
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

    pub fn logs_text(&self) -> String {
        self.logs.join("\n")
    }

    pub fn problems_text(&self) -> String {
        if self.problems.is_empty() {
            "No warnings or dependency issues detected.".to_string()
        } else {
            self.problems.join("\n")
        }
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
        self.registry
            .installed_themes()
            .into_iter()
            .find(|(_, t)| t.id == id)
            .map(|(_, t)| t)
    }

    pub fn refresh_marketplace(&mut self) -> Result<usize, String> {
        let url = self.prefs.marketplace_url.clone();
        match fetch_marketplace_manifests(&url) {
            Ok(items) => {
                let count = items.len();
                self.marketplace_catalog = items;
                self.marketplace_status = format!("Synced {count} packages from marketplace");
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
        // Check dependency strictly before attempting network download.
        if manifest.kind == andclient_core::PackageKind::Driver {
            match manifest.requires_extension.as_deref().filter(|s| !s.is_empty()) {
                None => {
                    let msg = format!("Denied installing driver '{}': no parent extension declared.", manifest.id);
                    self.push_problem(msg.clone());
                    return InstallOutcome::Failed(msg);
                }
                Some(req_id) if !self.registry.is_enabled(req_id) => {
                    let req_id = req_id.to_string();
                    let req_name = self
                        .find_catalog_manifest(&req_id)
                        .map(|m| m.name)
                        .unwrap_or_else(|| req_id.clone());
                    self.push_problem(format!(
                        "Denied installing driver '{}' ({}): requires extension '{}' ({}) first.",
                        manifest.name, manifest.id, req_name, req_id
                    ));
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
                let msg = format!("Download/verification failed for '{}': {e}", manifest.id);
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
                self.push_log(format!(
                    "Installed {} '{}' v{} — UI contributions reloaded",
                    manifest.kind.as_str(),
                    manifest.name,
                    manifest.version
                ));
                InstallOutcome::Installed(installed)
            }
            Err(InstallError::MissingExtension {
                driver_id,
                required_extension_id,
                required_extension_name,
                ..
            }) => {
                self.push_problem(format!(
                    "Denied installing '{driver_id}': requires '{required_extension_name}' ({required_extension_id})"
                ));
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
        let tables = self.hub.list_tables(&profile).map_err(|e| e.to_string())?;
        let count = tables.len();
        self.tables_cache.insert(conn_id.to_string(), tables);
        self.push_log(format!("Loaded {count} objects from '{}'", profile.name));
        Ok(count)
    }

    pub fn create_and_select_sample_sqlite(&mut self) -> Result<ConnProfile, String> {
        if !self.registry.is_enabled("driver-sqlite") {
            return Err("SQLite Driver (driver-sqlite) is not installed or enabled.".to_string());
        }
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
