//! Shared persisted workspace stores across extensions:
//! - Unified Tag Management (colors, create/rename/delete, filter)
//! - Saved SQL Scripts & Connection Tags (Database Client extension)
//! - Collections, Folders, Requests, Environments, Global Variables, History (API Client extension)
//! - Terminal Snippets & Open Session Metadata (Terminal extension)

use andclient_core::{config_dir, load_json, save_json};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const TAG_COLOR_PRESETS: &[(&str, &str)] = &[
    ("Blue", "#3b82f6"),
    ("Emerald", "#10b981"),
    ("Amber", "#f59e0b"),
    ("Violet", "#8b5cf6"),
    ("Rose", "#f43f5e"),
    ("Cyan", "#06b6d4"),
    ("Slate", "#64748b"),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagDef {
    pub id: String,
    pub name: String,
    pub color: String, // #rrggbb
}

impl Default for TagDef {
    fn default() -> Self {
        Self {
            id: "tag-default".into(),
            name: "general".into(),
            color: "#3b82f6".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TagsStore {
    pub tags: Vec<TagDef>,
    #[serde(default)]
    pub conn_tags: BTreeMap<String, Vec<String>>, // conn_id -> tag_ids
}

impl Default for TagsStore {
    fn default() -> Self {
        Self {
            tags: vec![
                TagDef { id: "tag-prod".into(), name: "prod".into(), color: "#f43f5e".into() },
                TagDef { id: "tag-local".into(), name: "local".into(), color: "#10b981".into() },
                TagDef { id: "tag-analytics".into(), name: "analytics".into(), color: "#3b82f6".into() },
                TagDef { id: "tag-smoke".into(), name: "smoke-test".into(), color: "#f59e0b".into() },
                TagDef { id: "tag-admin".into(), name: "admin".into(), color: "#8b5cf6".into() },
            ],
            conn_tags: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SqlScript {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub conn_id: Option<String>,
    pub sql: String,
    #[serde(default)]
    pub tags: Vec<String>, // tag_ids
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SqlWorkspace {
    pub scripts: Vec<SqlScript>,
}

impl Default for SqlWorkspace {
    fn default() -> Self {
        Self {
            scripts: vec![
                SqlScript {
                    id: "sql-orders-org".into(),
                    name: "Orders by Organization".into(),
                    folder: "Reports".into(),
                    conn_id: None,
                    sql: "-- Execute SQL with Cmd/Ctrl+Enter, Save with Cmd/Ctrl+S\nSELECT o.order_number, g.name AS organization, o.status, o.total_cents, o.currency, o.metadata_json\nFROM orders o\nJOIN organizations g ON g.id = o.org_id\nORDER BY o.total_cents DESC;".into(),
                    tags: vec!["tag-analytics".into()],
                    updated_at: "2026-12-27".into(),
                },
                SqlScript {
                    id: "sql-revenue-summary".into(),
                    name: "Revenue Summary".into(),
                    folder: "Reports".into(),
                    conn_id: None,
                    sql: "SELECT status, currency, COUNT(*) AS order_count, SUM(total_cents) AS total_cents\nFROM orders\nGROUP BY status, currency\nORDER BY total_cents DESC;".into(),
                    tags: vec!["tag-analytics".into(), "tag-prod".into()],
                    updated_at: "2026-12-27".into(),
                },
            ],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalSnippet {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalWorkspace {
    pub snippets: Vec<TerminalSnippet>,
    #[serde(default = "default_shell_pref")]
    pub default_shell: String,
}

fn default_shell_pref() -> String { "auto".into() }

impl Default for TerminalWorkspace {
    fn default() -> Self {
        Self {
            snippets: vec![
                TerminalSnippet { id: "snip-git".into(), name: "Git Status".into(), command: "git status -s".into(), tags: vec!["tag-local".into()] },
                TerminalSnippet { id: "snip-ls".into(), name: "List Files".into(), command: "ls -la".into(), tags: vec!["tag-local".into()] },
                TerminalSnippet { id: "snip-ps".into(), name: "Top Memory".into(), command: "ps -eo pid,rss,comm -m | head -n 10".into(), tags: vec!["tag-admin".into()] },
            ],
            default_shell: "auto".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TerminalSessionInfo {
    pub id: String,
    pub title: String,
    pub shell: String,
    pub cwd: String,
    pub alive: bool,
}

// ----------------------------------------------------------------------------
// API Client Studio Shared Store
// ----------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KvRow {
    pub key: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub secret: bool,
}

fn default_true() -> bool { true }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApiAuth {
    pub mode: String, // "none" | "bearer" | "basic" | "apikey"
    pub token: String,
    pub username: String,
    pub password: String,
    pub header_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedRequest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folder: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<KvRow>,
    #[serde(default)]
    pub headers: Vec<KvRow>,
    #[serde(default)]
    pub auth: ApiAuth,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub pre_script: String,
    #[serde(default)]
    pub test_script: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiCollection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_true")]
    pub expanded: bool,
    pub requests: Vec<SavedRequest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiEnv {
    pub id: String,
    pub name: String,
    pub vars: Vec<KvRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiWorkspace {
    pub collections: Vec<ApiCollection>,
    pub environments: Vec<ApiEnv>,
    #[serde(default)]
    pub global_vars: Vec<KvRow>,
    pub active_env_id: Option<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

impl Default for ApiWorkspace {
    fn default() -> Self {
        Self {
            collections: vec![ApiCollection {
                id: "col-platform".into(),
                name: "andclient Platform".into(),
                tags: vec!["tag-smoke".into()],
                expanded: true,
                requests: vec![
                    SavedRequest {
                        id: "req-health".into(),
                        name: "Health Check".into(),
                        folder: "Core".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/health".into(),
                        params: Vec::new(),
                        headers: vec![KvRow { key: "Accept".into(), value: "application/json".into(), enabled: true, secret: false }],
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: "log(\"Checking platform health...\")".into(),
                        test_script: "expect status == 200\nexpect time < 5000".into(),
                        tags: vec!["tag-smoke".into()],
                    },
                    SavedRequest {
                        id: "req-stats".into(),
                        name: "Platform Stats".into(),
                        folder: "Core".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/stats".into(),
                        params: Vec::new(),
                        headers: vec![KvRow { key: "Accept".into(), value: "application/json".into(), enabled: true, secret: false }],
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: String::new(),
                        test_script: "expect status == 200\nexpect body contains \"packages\"".into(),
                        tags: vec!["tag-analytics".into()],
                    },
                    SavedRequest {
                        id: "req-registry".into(),
                        name: "Marketplace Registry".into(),
                        folder: "Marketplace".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/marketplace/registry.json".into(),
                        params: Vec::new(),
                        headers: Vec::new(),
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: String::new(),
                        test_script: "expect status == 200\nexpect body contains \"driver-sqlite\"".into(),
                        tags: vec!["tag-prod".into()],
                    },
                ],
            }],
            environments: vec![
                ApiEnv {
                    id: "env-prod".into(),
                    name: "Production".into(),
                    vars: vec![KvRow { key: "baseUrl".into(), value: "https://aaclient.cc.cd".into(), enabled: true, secret: false }],
                },
                ApiEnv {
                    id: "env-local".into(),
                    name: "Local".into(),
                    vars: vec![KvRow { key: "baseUrl".into(), value: "http://127.0.0.1:8787".into(), enabled: true, secret: false }],
                },
            ],
            global_vars: vec![
                KvRow { key: "apiVersion".into(), value: "v1".into(), enabled: true, secret: false },
            ],
            active_env_id: Some("env-prod".into()),
            history: Vec::new(),
        }
    }
}

impl ApiWorkspace {
    pub fn effective_vars(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for kv in &self.global_vars {
            if kv.enabled && !kv.key.trim().is_empty() {
                map.insert(kv.key.trim().to_string(), kv.value.clone());
            }
        }
        if let Some(eid) = &self.active_env_id {
            if let Some(env) = self.environments.iter().find(|e| &e.id == eid) {
                for kv in &env.vars {
                    if kv.enabled && !kv.key.trim().is_empty() {
                        map.insert(kv.key.trim().to_string(), kv.value.clone());
                    }
                }
            }
        }
        map
    }

    pub fn all_request_urls(&self) -> Vec<String> {
        let mut urls = Vec::new();
        for c in &self.collections {
            for r in &c.requests {
                if !urls.contains(&r.url) {
                    urls.push(r.url.clone());
                }
            }
        }
        for h in &self.history {
            if !urls.contains(&h.url) {
                urls.push(h.url.clone());
            }
        }
        urls
    }
}

pub struct WorkspaceStores {
    pub tags: TagsStore,
    pub sql: SqlWorkspace,
    pub terminal: TerminalWorkspace,
    pub api: ApiWorkspace,
    pub terminal_sessions: Vec<TerminalSessionInfo>,
    pub active_terminal_id: Option<String>,
    pub active_api_request_id: Option<String>,
    pub active_sql_script_id: Option<String>,
}

impl WorkspaceStores {
    pub fn tags_path() -> PathBuf { config_dir().join("workspace_tags.json") }
    pub fn sql_path() -> PathBuf { config_dir().join("sql_workspace.json") }
    pub fn terminal_path() -> PathBuf { config_dir().join("terminal_workspace.json") }
    pub fn api_path() -> PathBuf { config_dir().join("api_workspace.json") }

    pub fn load() -> Self {
        let tags = load_json(&Self::tags_path()).unwrap_or_default();
        let sql = load_json(&Self::sql_path()).unwrap_or_default();
        let terminal = load_json(&Self::terminal_path()).unwrap_or_default();
        let api: ApiWorkspace = load_json(&Self::api_path()).unwrap_or_default();
        let active_api_request_id = api.collections.first().and_then(|c| c.requests.first().map(|r| r.id.clone()));
        Self {
            tags,
            sql,
            terminal,
            api,
            terminal_sessions: Vec::new(),
            active_terminal_id: None,
            active_api_request_id,
            active_sql_script_id: None,
        }
    }

    pub fn save_tags(&self) { let _ = save_json(&Self::tags_path(), &self.tags); }
    pub fn save_sql(&self) { let _ = save_json(&Self::sql_path(), &self.sql); }
    pub fn save_terminal(&self) { let _ = save_json(&Self::terminal_path(), &self.terminal); }
    pub fn save_api(&self) { let _ = save_json(&Self::api_path(), &self.api); }

    pub fn find_tag(&self, id: &str) -> Option<&TagDef> {
        self.tags.tags.iter().find(|t| t.id == id)
    }

    pub fn add_tag(&mut self, name: String, color: String) -> TagDef {
        let clean = name.trim().to_string();
        if let Some(existing) = self.tags.tags.iter().find(|t| t.name.eq_ignore_ascii_case(&clean)) {
            return existing.clone();
        }
        let def = TagDef {
            id: format!("tag-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
            name: clean,
            color,
        };
        self.tags.tags.push(def.clone());
        self.save_tags();
        def
    }

    pub fn delete_tag(&mut self, tag_id: &str) {
        self.tags.tags.retain(|t| t.id != tag_id);
        for v in self.tags.conn_tags.values_mut() {
            v.retain(|id| id != tag_id);
        }
        for s in &mut self.sql.scripts {
            s.tags.retain(|id| id != tag_id);
        }
        for sn in &mut self.terminal.snippets {
            sn.tags.retain(|id| id != tag_id);
        }
        for c in &mut self.api.collections {
            c.tags.retain(|id| id != tag_id);
            for r in &mut c.requests {
                r.tags.retain(|id| id != tag_id);
            }
        }
        self.save_tags();
        self.save_sql();
        self.save_terminal();
        self.save_api();
    }

    pub fn toggle_conn_tag(&mut self, conn_id: &str, tag_id: &str) {
        let entry = self.tags.conn_tags.entry(conn_id.to_string()).or_default();
        if let Some(pos) = entry.iter().position(|t| t == tag_id) {
            entry.remove(pos);
        } else {
            entry.push(tag_id.to_string());
        }
        self.save_tags();
    }

    pub fn toggle_script_tag(&mut self, script_id: &str, tag_id: &str) {
        if let Some(s) = self.sql.scripts.iter_mut().find(|s| s.id == script_id) {
            if let Some(pos) = s.tags.iter().position(|t| t == tag_id) {
                s.tags.remove(pos);
            } else {
                s.tags.push(tag_id.to_string());
            }
            self.save_sql();
        }
    }

    pub fn toggle_request_tag(&mut self, req_id: &str, tag_id: &str) {
        for c in &mut self.api.collections {
            if let Some(r) = c.requests.iter_mut().find(|r| r.id == req_id) {
                if let Some(pos) = r.tags.iter().position(|t| t == tag_id) {
                    r.tags.remove(pos);
                } else {
                    r.tags.push(tag_id.to_string());
                }
                self.save_api();
                return;
            }
        }
    }

    pub fn tag_usage_count(&self, tag_id: &str) -> usize {
        let conn_n = self.tags.conn_tags.values().filter(|v| v.iter().any(|x| x == tag_id)).count();
        let sql_n = self.sql.scripts.iter().filter(|s| s.tags.iter().any(|x| x == tag_id)).count();
        let snip_n = self.terminal.snippets.iter().filter(|s| s.tags.iter().any(|x| x == tag_id)).count();
        let api_n: usize = self.api.collections.iter().map(|c| {
            usize::from(c.tags.iter().any(|x| x == tag_id))
                + c.requests.iter().filter(|r| r.tags.iter().any(|x| x == tag_id)).count()
        }).sum();
        conn_n + sql_n + snip_n + api_n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_cascade_and_api_effective_vars_override() {
        let mut ws = WorkspaceStores {
            tags: TagsStore::default(),
            sql: SqlWorkspace::default(),
            terminal: TerminalWorkspace::default(),
            api: ApiWorkspace::default(),
            terminal_sessions: Vec::new(),
            active_terminal_id: None,
            active_api_request_id: None,
            active_sql_script_id: None,
        };
        let t = ws.tags.tags[0].id.clone();
        ws.sql.scripts[0].tags.push(t.clone());
        ws.api.collections[0].requests[0].tags.push(t.clone());
        assert!(ws.tag_usage_count(&t) >= 2);
        ws.tags.tags.retain(|x| x.id != t);
        for s in &mut ws.sql.scripts { s.tags.retain(|x| x != &t); }
        for c in &mut ws.api.collections {
            c.tags.retain(|x| x != &t);
            for r in &mut c.requests { r.tags.retain(|x| x != &t); }
        }
        assert_eq!(ws.sql.scripts[0].tags.iter().filter(|x| *x == &t).count(), 0);

        let vars = ws.api.effective_vars();
        assert_eq!(vars.get("apiVersion").map(String::as_str), Some("v1"));
        assert_eq!(vars.get("baseUrl").map(String::as_str), Some("https://aaclient.cc.cd"));
    }
}
