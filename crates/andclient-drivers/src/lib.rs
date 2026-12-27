//! Real database, key-value, ClickHouse HTTP, and REST API execution drivers.

use andclient_core::{
    CellValue, ColumnInfo, ConnProfile, CoreError, DatabaseSchemaInfo, DbUserInfo, EngineKind,
    ForeignKeyInfo, IndexInfo, MarketplacePackage, PackageManifest, QueryResult, ReleaseManifest,
    TableInfo, ensure_read_only_sql, package_cache_dir, sha256_hex,
};
use mysql_async::prelude::Queryable as _;
use redis::AsyncCommands as _;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[allow(deprecated)]
pub fn init_tls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[allow(deprecated)]
fn tls_client_config() -> rustls::ClientConfig {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("valid TLS protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

pub struct DriverHub {
    rt: Arc<tokio::runtime::Runtime>,
}

impl DriverHub {
    pub fn new() -> Result<Self, CoreError> {
        init_tls();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| CoreError::Connection(e.to_string()))?;
        Ok(Self { rt: Arc::new(rt) })
    }

    pub fn ping(&self, profile: &ConnProfile) -> Result<u64, CoreError> {
        let start = Instant::now();
        match profile.engine {
            EngineKind::Sqlite => {
                let conn = rusqlite::Connection::open(&profile.file_path)
                    .map_err(|e| CoreError::Connection(e.to_string()))?;
                let _: i64 = conn
                    .query_row("SELECT 1", [], |r| r.get(0))
                    .map_err(|e| CoreError::Connection(e.to_string()))?;
            }
            EngineKind::Postgres => {
                let p = profile.clone();
                self.rt.block_on(pg_query(&p, "SELECT 1"))?;
            }
            EngineKind::Mysql => {
                let p = profile.clone();
                self.rt.block_on(mysql_query(&p, "SELECT 1"))?;
            }
            EngineKind::Redis | EngineKind::Valkey => {
                let p = profile.clone();
                self.rt.block_on(redis_cmd(&p, "PING"))?;
            }
            EngineKind::Clickhouse => {
                let _ = clickhouse_query(profile, "SELECT 1")?;
            }
            EngineKind::HttpApi => {
                let _ = http_request("GET", &profile.url, &BTreeMap::new(), None)?;
            }
        }
        Ok(start.elapsed().as_millis() as u64)
    }

    pub fn list_tables(&self, profile: &ConnProfile) -> Result<Vec<TableInfo>, CoreError> {
        match profile.engine {
            EngineKind::Sqlite => sqlite_list_tables(&profile.file_path),
            EngineKind::Postgres => {
                let p = profile.clone();
                self.rt.block_on(pg_list_tables(&p))
            }
            EngineKind::Mysql => {
                let p = profile.clone();
                self.rt.block_on(mysql_list_tables(&p))
            }
            EngineKind::Clickhouse => {
                let res = clickhouse_query(
                    profile,
                    "SELECT database, name, engine FROM system.tables WHERE database NOT IN ('system','information_schema','INFORMATION_SCHEMA') ORDER BY database, name",
                )?;
                Ok(res
                    .rows
                    .into_iter()
                    .map(|r| TableInfo {
                        schema: r.first().map(CellValue::display).unwrap_or_default(),
                        name: r.get(1).map(CellValue::display).unwrap_or_default(),
                        kind: r.get(2).map(CellValue::display).unwrap_or_else(|| "table".into()),
                        row_estimate: None,
                        columns: Vec::new(),
                        indexes: Vec::new(),
                        foreign_keys: Vec::new(),
                    })
                    .collect())
            }
            EngineKind::Redis | EngineKind::Valkey => {
                let p = profile.clone();
                let keys = self.rt.block_on(redis_scan(&p, "*", 100))?;
                Ok(keys
                    .into_iter()
                    .map(|k| TableInfo {
                        schema: "db0".to_string(),
                        name: k,
                        kind: "key".to_string(),
                        row_estimate: None,
                        columns: Vec::new(),
                        indexes: Vec::new(),
                        foreign_keys: Vec::new(),
                    })
                    .collect())
            }
            EngineKind::HttpApi => Ok(Vec::new()),
        }
    }

    pub fn inspect_schema(&self, profile: &ConnProfile) -> Result<DatabaseSchemaInfo, CoreError> {
        match profile.engine {
            EngineKind::Sqlite => sqlite_inspect_schema(&profile.file_path),
            EngineKind::Postgres => {
                let p = profile.clone();
                self.rt.block_on(pg_inspect_schema(&p))
            }
            EngineKind::Mysql => {
                let p = profile.clone();
                self.rt.block_on(mysql_inspect_schema(&p))
            }
            _ => {
                let objects = self.list_tables(profile)?;
                let mut tables = Vec::new();
                let mut views = Vec::new();
                for o in objects {
                    if o.kind.to_ascii_lowercase().contains("view") {
                        views.push(o);
                    } else {
                        tables.push(o);
                    }
                }
                Ok(DatabaseSchemaInfo {
                    tables,
                    views,
                    triggers: Vec::new(),
                    users: vec![DbUserInfo {
                        name: if profile.username.is_empty() { "default".into() } else { profile.username.clone() },
                        role: profile.engine.label().into(),
                        detail: profile.endpoint_label(),
                    }],
                    props: vec![
                        ("Engine".into(), profile.engine.label().into()),
                        ("Endpoint".into(), profile.endpoint_label()),
                    ],
                })
            }
        }
    }

    pub fn execute_sql(&self, profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
        if profile.read_only {
            ensure_read_only_sql(sql)?;
        }
        match profile.engine {
            EngineKind::Sqlite => sqlite_query(&profile.file_path, sql),
            EngineKind::Postgres => {
                let p = profile.clone();
                self.rt.block_on(pg_query(&p, sql))
            }
            EngineKind::Mysql => {
                let p = profile.clone();
                self.rt.block_on(mysql_query(&p, sql))
            }
            EngineKind::Clickhouse => clickhouse_query(profile, sql),
            EngineKind::Redis | EngineKind::Valkey => {
                let p = profile.clone();
                let start = Instant::now();
                let val = self.rt.block_on(redis_cmd(&p, sql))?;
                Ok(QueryResult {
                    columns: vec![ColumnInfo {
                        name: "reply".into(),
                        data_type: "text".into(),
                        nullable: false,
                        primary_key: false,
                    }],
                    rows: vec![vec![CellValue::Text(val)]],
                    affected_rows: None,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    executed_sql: sql.to_string(),
                })
            }
            EngineKind::HttpApi => Err(CoreError::Invalid("Use the API Client tab for HTTP connections".into())),
        }
    }

    pub fn fetch_redis_key(&self, profile: &ConnProfile, key: &str) -> Result<QueryResult, CoreError> {
        let cmd = format!("GET {key}");
        self.execute_sql(profile, &cmd)
    }

    /// Fast server-side row count estimate for million/billion-row virtualized scrollbars.
    pub fn estimate_row_count(&self, profile: &ConnProfile, schema: &str, table: &str) -> Option<u64> {
        match profile.engine {
            EngineKind::Sqlite => {
                let conn = rusqlite::Connection::open(&profile.file_path).ok()?;
                let tbl = profile.engine.quote_ident(table);
                let sql = format!("SELECT COUNT(*) FROM {tbl}");
                conn.query_row(&sql, [], |r| r.get::<_, i64>(0)).ok().map(|v| v.max(0) as u64)
            }
            EngineKind::Mysql => {
                let sch = if schema.is_empty() { &profile.database } else { schema };
                let sql = format!(
                    "SELECT TABLE_ROWS FROM information_schema.TABLES WHERE TABLE_SCHEMA = '{}' AND TABLE_NAME = '{}'",
                    sch.replace('\'', "''"),
                    table.replace('\'', "''")
                );
                self.execute_sql(profile, &sql)
                    .ok()
                    .and_then(|r| r.rows.first().and_then(|row| row.first()).and_then(|c| match c {
                        CellValue::Int(n) => Some((*n).max(0) as u64),
                        CellValue::Text(s) => s.parse::<u64>().ok(),
                        _ => None,
                    }))
            }
            EngineKind::Postgres => {
                let sch = if schema.is_empty() { "public" } else { schema };
                let sql = format!(
                    "SELECT GREATEST(c.reltuples::bigint, 0) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = '{}' AND c.relname = '{}'",
                    sch.replace('\'', "''"),
                    table.replace('\'', "''")
                );
                self.execute_sql(profile, &sql)
                    .ok()
                    .and_then(|r| r.rows.first().and_then(|row| row.first()).and_then(|c| match c {
                        CellValue::Int(n) => Some((*n).max(0) as u64),
                        CellValue::Text(s) => s.parse::<u64>().ok(),
                        _ => None,
                    }))
            }
            _ => None,
        }
    }

    /// Executes a batch of DML statements atomically (SQLite transaction) or sequentially on remote engines.
    pub fn execute_batch_dml(&self, profile: &ConnProfile, statements: &[String]) -> Result<usize, CoreError> {
        if statements.is_empty() {
            return Ok(0);
        }
        if profile.read_only {
            return Err(CoreError::ReadOnly("Connection is read-only; disable read-only mode to save changes.".into()));
        }
        match profile.engine {
            EngineKind::Sqlite => {
                let mut conn = rusqlite::Connection::open(&profile.file_path)
                    .map_err(|e| CoreError::Connection(e.to_string()))?;
                let tx = conn.transaction().map_err(|e| CoreError::Query(e.to_string()))?;
                let mut affected = 0usize;
                for sql in statements {
                    let n = tx.execute(sql, []).map_err(|e| CoreError::Query(format!("{e} (SQL: {sql})")))?;
                    affected += n;
                }
                tx.commit().map_err(|e| CoreError::Query(e.to_string()))?;
                Ok(affected)
            }
            EngineKind::Postgres => {
                let mut total = 0usize;
                for sql in statements {
                    let r = self.rt.block_on(pg_query(profile, sql))?;
                    total += r.affected_rows.unwrap_or(1) as usize;
                }
                Ok(total)
            }
            EngineKind::Mysql => {
                let mut total = 0usize;
                for sql in statements {
                    let r = self.rt.block_on(mysql_query(profile, sql))?;
                    total += r.affected_rows.unwrap_or(1) as usize;
                }
                Ok(total)
            }
            _ => Err(CoreError::Invalid("Inline CRUD saving is supported for SQLite, PostgreSQL, and MySQL connections.".into())),
        }
    }

    /// Returns primary key column names for a table (empty if none detected).
    pub fn fetch_table_pk_columns(&self, profile: &ConnProfile, schema: &str, table: &str) -> Vec<String> {
        if let Ok(info) = self.inspect_schema(profile) {
            if let Some(t) = info.tables.iter().find(|t| t.name == table && (schema.is_empty() || t.schema == schema || t.schema == "main")) {
                return t.columns.iter().filter(|c| c.primary_key).map(|c| c.name.clone()).collect();
            }
        }
        Vec::new()
    }
}

// ---- SQLite (bundled real engine) ----

pub fn create_sample_sqlite_db(path: &Path) -> Result<ConnProfile, CoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = rusqlite::Connection::open(path).map_err(|e| CoreError::Connection(e.to_string()))?;
    conn.execute_batch(
        "
        PRAGMA foreign_keys = ON;
        CREATE TABLE IF NOT EXISTS organizations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            plan TEXT NOT NULL,
            region TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            org_id INTEGER NOT NULL REFERENCES organizations(id),
            full_name TEXT NOT NULL,
            email TEXT NOT NULL UNIQUE,
            role TEXT NOT NULL,
            active INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE IF NOT EXISTS orders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            org_id INTEGER NOT NULL REFERENCES organizations(id),
            order_number TEXT NOT NULL UNIQUE,
            status TEXT NOT NULL,
            total_cents INTEGER NOT NULL,
            currency TEXT NOT NULL DEFAULT 'USD',
            metadata_json TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        INSERT OR IGNORE INTO organizations (id, name, plan, region, created_at) VALUES
            (1, 'Northstar Labs', 'enterprise', 'us-east', '2026-01-12T08:30:00Z'),
            (2, 'Harbor Systems', 'pro', 'eu-west', '2026-02-04T11:15:00Z'),
            (3, 'Redwood Analytics', 'starter', 'ap-south', '2026-03-19T14:00:00Z'),
            (4, 'Summit Logistics', 'enterprise', 'us-west', '2026-04-28T09:45:00Z');
        INSERT OR IGNORE INTO users (id, org_id, full_name, email, role, active) VALUES
            (1, 1, 'Elena Vance', 'elena@northstar.example', 'admin', 1),
            (2, 1, 'Marcus Hale', 'marcus@northstar.example', 'analyst', 1),
            (3, 2, 'Priya Nair', 'priya@harbor.example', 'admin', 1),
            (4, 3, 'Daniel Park', 'daniel@redwood.example', 'developer', 1),
            (5, 4, 'Sofia Alvarez', 'sofia@summit.example', 'admin', 0);
        INSERT OR IGNORE INTO orders (id, org_id, order_number, status, total_cents, currency, metadata_json, created_at) VALUES
            (1, 1, 'ORD-1001', 'paid', 249000, 'USD', '{\"seats\":50,\"priority\":\"high\",\"source\":\"web\"}', '2026-10-01T10:12:00Z'),
            (2, 2, 'ORD-1002', 'shipped', 89500, 'EUR', '{\"seats\":18,\"carrier\":\"dhl\",\"region\":\"eu\"}', '2026-10-05T15:40:00Z'),
            (3, 3, 'ORD-1003', 'pending', 15200, 'USD', '{\"seats\":4,\"retry_count\":1}', '2026-10-09T07:22:00Z'),
            (4, 1, 'ORD-1004', 'paid', 124000, 'USD', '{\"seats\":25,\"coupon\":\"ANNUAL15\"}', '2026-10-14T19:05:00Z'),
            (5, 4, 'ORD-1005', 'refunded', 4300, 'USD', '{\"reason\":\"duplicate_charge\"}', '2026-10-18T12:18:00Z'),
            (6, 2, 'ORD-1006', 'paid', 67800, 'EUR', '{\"seats\":12,\"priority\":\"normal\"}', '2026-10-21T08:50:00Z'),
            (7, 4, 'ORD-1007', 'paid', 310000, 'USD', '{\"seats\":80,\"contract\":\"annual\"}', '2026-11-02T16:33:00Z'),
            (8, 3, 'ORD-1008', 'cancelled', 9900, 'USD', '{\"reason\":\"trial_expired\"}', '2026-11-11T09:10:00Z');
        ",
    )
    .map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(ConnProfile::sqlite("Local SQLite Workspace", path.display().to_string()))
}

fn sqlite_list_tables(path: &str) -> Result<Vec<TableInfo>, CoreError> {
    let conn = rusqlite::Connection::open(path).map_err(|e| CoreError::Connection(e.to_string()))?;
    let mut stmt = conn
        .prepare("SELECT name, type FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .map_err(|e| CoreError::Query(e.to_string()))?;
    let pairs: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| CoreError::Query(e.to_string()))?
        .filter_map(Result::ok)
        .collect();

    let mut tables = Vec::new();
    for (name, kind) in pairs {
        let pragma_sql = format!("PRAGMA table_info(\"{}\")", name.replace('"', "\"\""));
        let mut cstmt = conn.prepare(&pragma_sql).map_err(|e| CoreError::Query(e.to_string()))?;
        let columns: Vec<ColumnInfo> = cstmt
            .query_map([], |r| {
                Ok(ColumnInfo {
                    name: r.get(1)?,
                    data_type: r.get::<_, String>(2).unwrap_or_else(|_| "ANY".into()),
                    nullable: r.get::<_, i64>(3).unwrap_or(0) == 0,
                    primary_key: r.get::<_, i64>(5).unwrap_or(0) > 0,
                })
            })
            .map_err(|e| CoreError::Query(e.to_string()))?
            .filter_map(Result::ok)
            .collect();
        let row_est: Option<i64> = if kind == "table" {
            conn.query_row(
                &format!("SELECT COUNT(*) FROM \"{}\"", name.replace('"', "\"\"")),
                [],
                |r| r.get(0),
            )
            .ok()
        } else {
            None
        };
        tables.push(TableInfo {
            schema: "main".to_string(),
            name,
            kind,
            row_estimate: row_est,
            columns,
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
        });
    }
    Ok(tables)
}

fn sqlite_inspect_schema(path: &str) -> Result<DatabaseSchemaInfo, CoreError> {
    let conn = rusqlite::Connection::open(path).map_err(|e| CoreError::Connection(e.to_string()))?;
    let mut stmt = conn
        .prepare("SELECT name, type FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .map_err(|e| CoreError::Query(e.to_string()))?;
    let pairs: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| CoreError::Query(e.to_string()))?
        .filter_map(Result::ok)
        .collect();

    let mut tables = Vec::new();
    let mut views = Vec::new();
    for (name, kind) in pairs {
        let escaped = name.replace('"', "\"\"");
        let columns: Vec<ColumnInfo> = conn
            .prepare(&format!("PRAGMA table_info(\"{escaped}\")"))
            .and_then(|mut s| {
                Ok(s.query_map([], |r| {
                    Ok(ColumnInfo {
                        name: r.get(1)?,
                        data_type: r.get::<_, String>(2).unwrap_or_else(|_| "ANY".into()),
                        nullable: r.get::<_, i64>(3).unwrap_or(0) == 0,
                        primary_key: r.get::<_, i64>(5).unwrap_or(0) > 0,
                    })
                })?
                .filter_map(Result::ok)
                .collect())
            })
            .unwrap_or_default();

        let mut indexes = Vec::new();
        if let Ok(mut istmt) = conn.prepare(&format!("PRAGMA index_list(\"{escaped}\")")) {
            let idx_rows: Vec<(String, bool)> = istmt
                .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, i64>(2).unwrap_or(0) > 0)))
                .map(|it| it.filter_map(Result::ok).collect())
                .unwrap_or_default();
            for (iname, unique) in idx_rows {
                let icols: Vec<String> = conn
                    .prepare(&format!("PRAGMA index_info(\"{}\")", iname.replace('"', "\"\"")))
                    .and_then(|mut cs| {
                        let mut terms: Vec<(i64, String)> = cs
                            .query_map([], |r| {
                                let seq: i64 = r.get(0)?;
                                let col_name: Option<String> = r.get(2)?;
                                Ok((seq, col_name.unwrap_or_else(|| format!("<expr #{}>", seq + 1))))
                            })?
                            .filter_map(Result::ok)
                            .collect();
                        terms.sort_by_key(|(seq, _)| *seq);
                        Ok(terms.into_iter().map(|(_, label)| label).collect())
                    })
                    .unwrap_or_default();
                indexes.push(IndexInfo { name: iname, unique, columns: icols });
            }
        }

        let foreign_keys: Vec<ForeignKeyInfo> = conn
            .prepare(&format!("PRAGMA foreign_key_list(\"{escaped}\")"))
            .and_then(|mut fstmt| {
                Ok(fstmt
                    .query_map([], |r| {
                        let seq: i64 = r.get(1)?;
                        let ref_table: String = r.get(2)?;
                        let column: String = r.get(3)?;
                        let ref_col_opt: Option<String> = r.get(4)?;
                        Ok((seq, ref_table, column, ref_col_opt))
                    })?
                    .filter_map(Result::ok)
                    .map(|(seq, ref_table, column, ref_col_opt)| {
                        let ref_column = ref_col_opt.unwrap_or_else(|| {
                            let ref_esc = ref_table.replace('"', "\"\"");
                            let pk_cols: Vec<(i64, String)> = conn
                                .prepare(&format!("PRAGMA table_info(\"{ref_esc}\")"))
                                .and_then(|mut ps| {
                                    Ok(ps
                                        .query_map([], |pr| {
                                            let cname: String = pr.get(1)?;
                                            let pk_ord: i64 = pr.get(5).unwrap_or(0);
                                            Ok((pk_ord, cname))
                                        })?
                                        .filter_map(Result::ok)
                                        .filter(|(pk_ord, _)| *pk_ord > 0)
                                        .collect())
                                })
                                .unwrap_or_default();
                            let mut sorted = pk_cols;
                            sorted.sort_by_key(|(ord, _)| *ord);
                            sorted
                                .get(seq as usize)
                                .or_else(|| sorted.first())
                                .map(|(_, c)| c.clone())
                                .unwrap_or_else(|| "(pk)".to_string())
                        });
                        ForeignKeyInfo { ref_table, column, ref_column }
                    })
                    .collect())
            })
            .unwrap_or_default();

        let row_estimate = if kind == "table" {
            conn.query_row(&format!("SELECT COUNT(*) FROM \"{escaped}\""), [], |r| r.get(0)).ok()
        } else {
            None
        };
        let info = TableInfo {
            schema: "main".to_string(),
            name,
            kind: kind.clone(),
            row_estimate,
            columns,
            indexes,
            foreign_keys,
        };
        if kind == "view" {
            views.push(info);
        } else {
            tables.push(info);
        }
    }

    let triggers: Vec<(String, String)> = conn
        .prepare("SELECT name, tbl_name FROM sqlite_master WHERE type = 'trigger' ORDER BY name")
        .and_then(|mut s| {
            Ok(s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .filter_map(Result::ok)
                .collect())
        })
        .unwrap_or_default();

    let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap_or_else(|_| "unknown".into());
    let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap_or(0);
    let encoding: String = conn.query_row("PRAGMA encoding", [], |r| r.get(0)).unwrap_or_else(|_| "UTF-8".into());
    let fk_on: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap_or(0);
    let file_size = std::fs::metadata(path).map(|m| format!("{:.1} KB", m.len() as f64 / 1024.0)).unwrap_or_else(|_| "—".into());

    Ok(DatabaseSchemaInfo {
        tables,
        views,
        triggers,
        users: vec![DbUserInfo {
            name: "local-file-owner".into(),
            role: "Read/Write".into(),
            detail: "SQLite uses OS filesystem permissions".into(),
        }],
        props: vec![
            ("File Size".into(), file_size),
            ("Journal Mode".into(), journal),
            ("Page Size".into(), format!("{page_size} B")),
            ("Encoding".into(), encoding),
            ("Foreign Keys".into(), if fk_on > 0 { "ON".into() } else { "OFF".into() }),
        ],
    })
}

async fn pg_inspect_schema(profile: &ConnProfile) -> Result<DatabaseSchemaInfo, CoreError> {
    let client = pg_connect(profile).await?;
    let all = pg_list_tables_on(&client).await?;
    let mut tables = Vec::new();
    let mut views = Vec::new();
    for item in all {
        if item.kind.contains("view") {
            views.push(item);
        } else {
            tables.push(item);
        }
    }
    let triggers = client
        .query("SELECT trigger_name, event_object_table FROM information_schema.triggers ORDER BY trigger_name LIMIT 200", &[])
        .await
        .map(|rows| rows.into_iter().map(|r| (r.get(0), r.get(1))).collect())
        .unwrap_or_default();
    let users = client
        .query("SELECT rolname, rolsuper, rolcanlogin FROM pg_roles ORDER BY rolname LIMIT 100", &[])
        .await
        .map(|rows| {
            rows.into_iter()
                .map(|r| {
                    let superuser: bool = r.get(1);
                    let login: bool = r.get(2);
                    DbUserInfo {
                        name: r.get(0),
                        role: if superuser { "superuser".into() } else { "role".into() },
                        detail: if login { "LOGIN".into() } else { "NOLOGIN".into() },
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let version: String = client
        .query_one("SELECT current_setting('server_version')", &[])
        .await
        .map(|r| r.get(0))
        .unwrap_or_else(|_| "unknown".into());
    Ok(DatabaseSchemaInfo {
        tables,
        views,
        triggers,
        users,
        props: vec![
            ("Server Version".into(), version),
            ("Database".into(), profile.database.clone()),
            ("TLS".into(), if profile.use_tls { "ON".into() } else { "OFF".into() }),
        ],
    })
}

async fn mysql_inspect_schema(profile: &ConnProfile) -> Result<DatabaseSchemaInfo, CoreError> {
    let mut conn = mysql_conn(profile).await?;
    let all = mysql_list_tables_on(&mut conn).await?;
    let mut tables = Vec::new();
    let mut views = Vec::new();
    for item in all {
        if item.kind.contains("view") {
            views.push(item);
        } else {
            tables.push(item);
        }
    }
    let triggers: Vec<(String, String)> = conn
        .query("SELECT TRIGGER_NAME, EVENT_OBJECT_TABLE FROM information_schema.TRIGGERS ORDER BY TRIGGER_NAME LIMIT 200")
        .await
        .unwrap_or_default();
    let users: Vec<DbUserInfo> = conn
        .query::<(String, String), _>("SELECT DISTINCT GRANTEE, PRIVILEGE_TYPE FROM information_schema.USER_PRIVILEGES LIMIT 100")
        .await
        .map(|rows| rows.into_iter().map(|(g, p)| DbUserInfo { name: g, role: "privilege".into(), detail: p }).collect())
        .unwrap_or_default();
    let ver: Option<String> = conn.query_first("SELECT VERSION()").await.unwrap_or(None);
    Ok(DatabaseSchemaInfo {
        tables,
        views,
        triggers,
        users,
        props: vec![
            ("Server Version".into(), ver.unwrap_or_else(|| "unknown".into())),
            ("Host".into(), profile.endpoint_label()),
        ],
    })
}

fn sqlite_query(path: &str, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let conn = rusqlite::Connection::open(path).map_err(|e| CoreError::Connection(e.to_string()))?;
    let mut stmt = conn.prepare(sql).map_err(|e| CoreError::Query(e.to_string()))?;
    let col_count = stmt.column_count();
    if col_count == 0 {
        let affected = conn.execute(sql, []).map_err(|e| CoreError::Query(e.to_string()))? as u64;
        return Ok(QueryResult {
            columns: vec![ColumnInfo {
                name: "affected_rows".into(),
                data_type: "INTEGER".into(),
                nullable: false,
                primary_key: false,
            }],
            rows: vec![vec![CellValue::Int(affected as i64)]],
            affected_rows: Some(affected),
            elapsed_ms: start.elapsed().as_millis() as u64,
            executed_sql: sql.to_string(),
        });
    }
    let columns: Vec<ColumnInfo> = stmt
        .columns()
        .iter()
        .map(|col| ColumnInfo {
            name: col.name().to_string(),
            data_type: col.decl_type().unwrap_or("").to_string(),
            nullable: true,
            primary_key: false,
        })
        .collect();
    let mut rows = Vec::new();
    let mut mapped = stmt.query([]).map_err(|e| CoreError::Query(e.to_string()))?;
    while let Some(row) = mapped.next().map_err(|e| CoreError::Query(e.to_string()))? {
        let mut vals = Vec::with_capacity(col_count);
        for i in 0..col_count {
            let dtype = columns[i].data_type.to_ascii_lowercase();
            let v = match row.get_ref(i).map_err(|e| CoreError::Query(e.to_string()))? {
                rusqlite::types::ValueRef::Null => CellValue::Null,
                rusqlite::types::ValueRef::Integer(n) => CellValue::Int(n),
                rusqlite::types::ValueRef::Real(f) => CellValue::Float(f),
                rusqlite::types::ValueRef::Text(b) => {
                    let s = String::from_utf8_lossy(b).into_owned();
                    if (dtype.contains("geom") || dtype.contains("point") || dtype.contains("poly") || dtype.contains("geo"))
                        && andclient_core::is_wkt_geometry(&s)
                    {
                        CellValue::Geometry { wkt: s.clone(), srid: Some(4326), summary: s, geojson: None, bbox: None }
                    } else if andclient_core::is_wkt_geometry(&s) {
                        CellValue::Geometry { wkt: s.clone(), srid: None, summary: s, geojson: None, bbox: None }
                    } else if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
                        serde_json::from_str::<Value>(&s)
                            .map(CellValue::Json)
                            .unwrap_or(CellValue::Text(s))
                    } else if dtype.contains("date") || dtype.contains("time") {
                        CellValue::Temporal(s)
                    } else if dtype == "uuid" {
                        CellValue::Uuid(s)
                    } else {
                        CellValue::Text(s)
                    }
                }
                rusqlite::types::ValueRef::Blob(b) => {
                    if let Some(g) = andclient_core::parse_wkb_geometry(b) {
                        CellValue::Geometry { wkt: g.wkt, srid: g.srid, summary: g.summary, geojson: Some(g.geojson), bbox: g.bbox }
                    } else {
                        CellValue::Bytes(b.to_vec())
                    }
                }
            };
            vals.push(v);
        }
        rows.push(vals);
        if rows.len() >= 10_000 {
            break;
        }
    }
    Ok(QueryResult {
        columns,
        rows,
        affected_rows: None,
        elapsed_ms: start.elapsed().as_millis() as u64,
        executed_sql: sql.to_string(),
    })
}

// ---- PostgreSQL (tokio-postgres + rustls) ----

async fn pg_connect(profile: &ConnProfile) -> Result<tokio_postgres::Client, CoreError> {
    let mut cfg = tokio_postgres::Config::new();
    cfg.host(&profile.host)
        .port(profile.port.unwrap_or(5432))
        .user(&profile.username)
        .password(&profile.password)
        .dbname(&profile.database)
        .connect_timeout(Duration::from_secs(10));
    if profile.use_tls {
        let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls_client_config());
        let (client, conn) = cfg.connect(tls).await.map_err(|e| CoreError::Connection(e.to_string()))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(client)
    } else {
        let (client, conn) = cfg
            .connect(tokio_postgres::NoTls)
            .await
            .map_err(|e| CoreError::Connection(e.to_string()))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok(client)
    }
}

async fn pg_list_tables_on(client: &tokio_postgres::Client) -> Result<Vec<TableInfo>, CoreError> {
    let rows = client
        .query(
            "SELECT table_schema, table_name, table_type FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog','information_schema') ORDER BY table_schema, table_name",
            &[],
        )
        .await
        .map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|r| TableInfo {
            schema: r.get(0),
            name: r.get(1),
            kind: r.get::<_, String>(2).to_ascii_lowercase(),
            row_estimate: None,
            columns: Vec::new(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
        })
        .collect())
}

async fn pg_list_tables(profile: &ConnProfile) -> Result<Vec<TableInfo>, CoreError> {
    let client = pg_connect(profile).await?;
    pg_list_tables_on(&client).await
}

async fn pg_query(profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let client = pg_connect(profile).await?;
    let prep_types: Vec<String> = if !sql.trim().contains(';') || sql.trim_end().trim_end_matches(';').find(';').is_none() {
        client
            .prepare(sql.trim().trim_end_matches(';'))
            .await
            .ok()
            .map(|st| st.columns().iter().map(|c| c.type_().name().to_string()).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let pg_rows = client.simple_query(sql).await.map_err(|e| CoreError::Query(e.to_string()))?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut affected = None;
    for msg in pg_rows {
        match msg {
            tokio_postgres::SimpleQueryMessage::Row(row) => {
                if columns.is_empty() {
                    columns = row
                        .columns()
                        .iter()
                        .enumerate()
                        .map(|(ix, c)| ColumnInfo {
                            name: c.name().to_string(),
                            data_type: prep_types.get(ix).cloned().unwrap_or_default(),
                            nullable: true,
                            primary_key: false,
                        })
                        .collect();
                }
                let vals = (0..row.len())
                    .map(|i| {
                        let Some(raw) = row.get(i) else { return CellValue::Null };
                        let dt = columns.get(i).map(|c| c.data_type.to_ascii_lowercase()).unwrap_or_default();
                        match dt.as_str() {
                            "bool" | "boolean" => CellValue::Bool(raw == "t" || raw == "true" || raw == "1"),
                            "int2" | "int4" | "int8" | "oid" | "serial" | "bigserial" => raw.parse::<i64>().map(CellValue::Int).unwrap_or_else(|_| CellValue::Text(raw.to_string())),
                            "float4" | "float8" => raw.parse::<f64>().map(CellValue::Float).unwrap_or_else(|_| CellValue::Text(raw.to_string())),
                            "numeric" | "decimal" | "money" => CellValue::Decimal(raw.to_string()),
                            "uuid" => CellValue::Uuid(raw.to_string()),
                            "inet" | "cidr" | "macaddr" | "macaddr8" => CellValue::Network(raw.to_string()),
                            "date" | "time" | "timetz" | "timestamp" | "timestamptz" | "interval" => CellValue::Temporal(raw.to_string()),
                            "json" | "jsonb" => serde_json::from_str::<Value>(raw).map(CellValue::Json).unwrap_or_else(|_| CellValue::Text(raw.to_string())),
                            "geometry" | "geography" => {
                                if let Some(g) = andclient_core::parse_ewkb_hex(raw) {
                                    CellValue::Geometry { wkt: g.wkt, srid: g.srid, summary: g.summary, geojson: Some(g.geojson), bbox: g.bbox }
                                } else {
                                    CellValue::Geometry { wkt: raw.to_string(), srid: None, summary: raw.to_string(), geojson: None, bbox: None }
                                }
                            }
                            "point" | "polygon" | "path" | "box" | "circle" | "line" | "lseg" => {
                                CellValue::Geometry { wkt: raw.to_string(), srid: None, summary: raw.to_string(), geojson: None, bbox: None }
                            }
                            _ => {
                                if andclient_core::is_wkt_geometry(raw) {
                                    CellValue::Geometry { wkt: raw.to_string(), srid: None, summary: raw.to_string(), geojson: None, bbox: None }
                                } else if let Some(g) = andclient_core::parse_ewkb_hex(raw) {
                                    CellValue::Geometry { wkt: g.wkt, srid: g.srid, summary: g.summary, geojson: Some(g.geojson), bbox: g.bbox }
                                } else {
                                    CellValue::Text(raw.to_string())
                                }
                            }
                        }
                    })
                    .collect();
                rows.push(vals);
                if rows.len() >= 10_000 {
                    break;
                }
            }
            tokio_postgres::SimpleQueryMessage::CommandComplete(n) => {
                affected = Some(n);
            }
            _ => {}
        }
    }
    Ok(QueryResult {
        columns,
        rows,
        affected_rows: affected,
        elapsed_ms: start.elapsed().as_millis() as u64,
        executed_sql: sql.to_string(),
    })
}

// ---- MySQL / MariaDB (mysql_async + rustls) ----

async fn mysql_conn(profile: &ConnProfile) -> Result<mysql_async::Conn, CoreError> {
    let opts = mysql_async::OptsBuilder::default()
        .ip_or_hostname(&profile.host)
        .tcp_port(profile.port.unwrap_or(3306))
        .user(Some(profile.username.clone()))
        .pass(Some(profile.password.clone()))
        .db_name(if profile.database.is_empty() { None } else { Some(profile.database.clone()) });
    mysql_async::Conn::new(opts)
        .await
        .map_err(|e| CoreError::Connection(e.to_string()))
}

async fn mysql_list_tables_on(conn: &mut mysql_async::Conn) -> Result<Vec<TableInfo>, CoreError> {
    let rows: Vec<(String, String, String)> = conn
        .query("SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA NOT IN ('information_schema','performance_schema','mysql','sys') ORDER BY TABLE_SCHEMA, TABLE_NAME")
        .await
        .map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|(s, n, k)| TableInfo {
            schema: s,
            name: n,
            kind: k.to_ascii_lowercase(),
            row_estimate: None,
            columns: Vec::new(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
        })
        .collect())
}

async fn mysql_list_tables(profile: &ConnProfile) -> Result<Vec<TableInfo>, CoreError> {
    let mut conn = mysql_conn(profile).await?;
    mysql_list_tables_on(&mut conn).await
}

async fn mysql_query(profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let mut conn = mysql_conn(profile).await?;
    let result: Vec<mysql_async::Row> = conn.query(sql).await.map_err(|e| CoreError::Query(e.to_string()))?;
    let mut columns = Vec::new();
    let mut col_types = Vec::new();
    let mut rows = Vec::new();
    for row in result {
        if columns.is_empty() {
            col_types = row.columns_ref().iter().map(|c| c.column_type()).collect();
            columns = row
                .columns_ref()
                .iter()
                .map(|c| ColumnInfo {
                    name: c.name_str().to_string(),
                    data_type: format!("{:?}", c.column_type()).trim_start_matches("MYSQL_TYPE_").to_ascii_lowercase(),
                    nullable: true,
                    primary_key: false,
                })
                .collect();
        }
        let mut vals = Vec::with_capacity(row.len());
        for i in 0..row.len() {
            let ct = col_types.get(i).copied();
            let cell = match row.as_ref(i) {
                Some(mysql_async::Value::NULL) | None => CellValue::Null,
                Some(mysql_async::Value::Int(n)) => CellValue::Int(*n),
                Some(mysql_async::Value::UInt(u)) => CellValue::Int(*u as i64),
                Some(mysql_async::Value::Float(f)) => CellValue::Float(*f as f64),
                Some(mysql_async::Value::Double(f)) => CellValue::Float(*f),
                Some(mysql_async::Value::Date(y, m, d, h, mi, s, us)) => {
                    if *h == 0 && *mi == 0 && *s == 0 && *us == 0 && matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_DATE)) {
                        CellValue::Temporal(format!("{y:04}-{m:02}-{d:02}"))
                    } else if *us > 0 {
                        CellValue::Temporal(format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}"))
                    } else {
                        CellValue::Temporal(format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
                    }
                }
                Some(mysql_async::Value::Time(neg, d, h, mi, s, us)) => {
                    let sign = if *neg { "-" } else { "" };
                    let tot_h = (*d as u64) * 24 + (*h as u64);
                    if *us > 0 {
                        CellValue::Temporal(format!("{sign}{tot_h:02}:{mi:02}:{s:02}.{us:06}"))
                    } else {
                        CellValue::Temporal(format!("{sign}{tot_h:02}:{mi:02}:{s:02}"))
                    }
                }
                Some(mysql_async::Value::Bytes(b)) => {
                    let is_geom = matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_GEOMETRY));
                    let is_json = matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_JSON));
                    let is_dec = matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_NEWDECIMAL | mysql_async::consts::ColumnType::MYSQL_TYPE_DECIMAL));
                    let is_bit = matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_BIT));
                    let is_blob = matches!(ct, Some(mysql_async::consts::ColumnType::MYSQL_TYPE_BLOB | mysql_async::consts::ColumnType::MYSQL_TYPE_TINY_BLOB | mysql_async::consts::ColumnType::MYSQL_TYPE_MEDIUM_BLOB | mysql_async::consts::ColumnType::MYSQL_TYPE_LONG_BLOB));
                    if is_geom {
                        if let Some(g) = andclient_core::parse_wkb_geometry(b) {
                            CellValue::Geometry { wkt: g.wkt, srid: g.srid, summary: g.summary, geojson: Some(g.geojson), bbox: g.bbox }
                        } else {
                            CellValue::Bytes(b.to_vec())
                        }
                    } else if is_json {
                        serde_json::from_slice::<Value>(b)
                            .map(CellValue::Json)
                            .unwrap_or_else(|_| CellValue::Text(String::from_utf8_lossy(b).into_owned()))
                    } else if is_dec {
                        CellValue::Decimal(String::from_utf8_lossy(b).into_owned())
                    } else if is_bit {
                        let bits = b.iter().fold(0u64, |acc, x| (acc << 8) | (*x as u64));
                        if b.len() == 1 && bits <= 1 { CellValue::Bool(bits == 1) } else { CellValue::Text(format!("0b{bits:b}")) }
                    } else if is_blob {
                        if let Some(g) = andclient_core::parse_wkb_geometry(b) {
                            CellValue::Geometry { wkt: g.wkt, srid: g.srid, summary: g.summary, geojson: Some(g.geojson), bbox: g.bbox }
                        } else if let Ok(s) = std::str::from_utf8(b) {
                            if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
                                serde_json::from_str::<Value>(s).map(CellValue::Json).unwrap_or_else(|_| CellValue::Text(s.to_string()))
                            } else {
                                CellValue::Text(s.to_string())
                            }
                        } else {
                            CellValue::Bytes(b.to_vec())
                        }
                    } else {
                        let s = String::from_utf8_lossy(b).into_owned();
                        if andclient_core::is_wkt_geometry(&s) {
                            CellValue::Geometry { wkt: s.clone(), srid: None, summary: s, geojson: None, bbox: None }
                        } else {
                            CellValue::Text(s)
                        }
                    }
                }
            };
            vals.push(cell);
        }
        rows.push(vals);
        if rows.len() >= 10_000 {
            break;
        }
    }
    Ok(QueryResult {
        columns,
        rows,
        affected_rows: None,
        elapsed_ms: start.elapsed().as_millis() as u64,
        executed_sql: sql.to_string(),
    })
}

// ---- Redis / Valkey ----

fn redis_url(profile: &ConnProfile) -> String {
    let scheme = if profile.use_tls { "rediss" } else { "redis" };
    let port = profile.port.unwrap_or(6379);
    let auth = if profile.password.is_empty() {
        String::new()
    } else if profile.username.is_empty() {
        format!(":{}@", profile.password)
    } else {
        format!("{}:{}@", profile.username, profile.password)
    };
    let db = profile.database.parse::<u32>().unwrap_or(0);
    format!("{scheme}://{auth}{}:{port}/{db}", profile.host)
}

async fn redis_scan(profile: &ConnProfile, pattern: &str, count: usize) -> Result<Vec<String>, CoreError> {
    let client = redis::Client::open(redis_url(profile)).map_err(|e| CoreError::Connection(e.to_string()))?;
    let mut conn = client
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| CoreError::Connection(e.to_string()))?;
    let keys: Vec<String> = conn
        .keys(pattern)
        .await
        .map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(keys.into_iter().take(count).collect())
}

async fn redis_cmd(profile: &ConnProfile, raw: &str) -> Result<String, CoreError> {
    let client = redis::Client::open(redis_url(profile)).map_err(|e| CoreError::Connection(e.to_string()))?;
    let mut conn = client
        .get_multiplexed_async_connection()
        .await
        .map_err(|e| CoreError::Connection(e.to_string()))?;
    let parts: Vec<&str> = raw.split_whitespace().collect();
    let Some((first, rest)) = parts.split_first() else {
        return Err(CoreError::Invalid("Empty Redis command".into()));
    };
    let mut cmd = redis::cmd(first);
    for arg in rest {
        cmd.arg(*arg);
    }
    let val: redis::Value = cmd
        .query_async(&mut conn)
        .await
        .map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(format!("{val:?}"))
}

// ---- ClickHouse HTTP ----

fn clickhouse_query(profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let base = profile.url.trim_end_matches('/');
    let url = format!("{base}/?default_format=JSONCompact");
    let mut headers = BTreeMap::new();
    if !profile.username.is_empty() {
        headers.insert("X-ClickHouse-User".to_string(), profile.username.clone());
    }
    if !profile.password.is_empty() {
        headers.insert("X-ClickHouse-Key".to_string(), profile.password.clone());
    }
    let resp = http_request("POST", &url, &headers, Some(sql))?;
    if resp.status >= 400 {
        return Err(CoreError::Query(format!("HTTP {}: {}", resp.status, resp.body)));
    }
    let parsed: Value = serde_json::from_str(&resp.body)?;
    let columns: Vec<ColumnInfo> = parsed["meta"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|m| ColumnInfo {
                    name: m["name"].as_str().unwrap_or("col").to_string(),
                    data_type: m["type"].as_str().unwrap_or("String").to_string(),
                    nullable: true,
                    primary_key: false,
                })
                .collect()
        })
        .unwrap_or_default();
    let rows: Vec<Vec<CellValue>> = parsed["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|r| {
                    r.as_array()
                        .map(|cells| cells.iter().map(json_to_cell).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(QueryResult {
        columns,
        rows,
        affected_rows: None,
        elapsed_ms: start.elapsed().as_millis() as u64,
        executed_sql: sql.to_string(),
    })
}

fn json_to_cell(v: &Value) -> CellValue {
    match v {
        Value::Null => CellValue::Null,
        Value::Bool(b) => CellValue::Bool(*b),
        Value::Number(n) => n.as_i64().map(CellValue::Int).unwrap_or_else(|| CellValue::Float(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => CellValue::Text(s.clone()),
        other => CellValue::Json(other.clone()),
    }
}

// ---- HTTP / REST / Marketplace / Releases ----

#[derive(Debug, Clone)]
pub struct HttpOutcome {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub elapsed_ms: u64,
}

pub fn http_request(
    method: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&str>,
) -> Result<HttpOutcome, CoreError> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = config.into();
    let start = Instant::now();
    let m = method.to_ascii_uppercase();
    let mut resp = match m.as_str() {
        "GET" => {
            let mut req = agent.get(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            req.call()
        }
        "DELETE" => {
            let mut req = agent.delete(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            req.call()
        }
        "POST" => {
            let mut req = agent.post(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            if let Some(b) = body { req.send(b) } else { req.send_empty() }
        }
        "PUT" => {
            let mut req = agent.put(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            if let Some(b) = body { req.send(b) } else { req.send_empty() }
        }
        "PATCH" => {
            let mut req = agent.patch(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            if let Some(b) = body { req.send(b) } else { req.send_empty() }
        }
        "HEAD" => {
            let mut req = agent.head(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            req.call()
        }
        "OPTIONS" => {
            let mut req = agent.options(url).header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")));
            for (k, v) in headers {
                req = req.header(k, v);
            }
            req.call()
        }
        other => return Err(CoreError::Invalid(format!("Unsupported HTTP method: {other}"))),
    }
    .map_err(|e| CoreError::Connection(e.to_string()))?;

    let status = resp.status().as_u16();
    let mut out_headers = BTreeMap::new();
    for (k, v) in resp.headers() {
        if let Ok(s) = v.to_str() {
            out_headers.insert(k.as_str().to_string(), s.to_string());
        }
    }
    let body_text = resp.body_mut().read_to_string().map_err(|e| CoreError::Query(e.to_string()))?;
    Ok(HttpOutcome {
        status,
        headers: out_headers,
        body: body_text,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

pub fn fetch_marketplace(endpoint: &str) -> Result<Vec<MarketplacePackage>, CoreError> {
    #[derive(serde::Deserialize)]
    struct ListWrap {
        items: Vec<MarketplacePackage>,
    }
    let resp = http_request("GET", endpoint, &BTreeMap::new(), None)?;
    if resp.status >= 400 {
        return Err(CoreError::Connection(format!("Marketplace HTTP {}", resp.status)));
    }
    let parsed: ListWrap = serde_json::from_str(&resp.body)?;
    Ok(parsed.items)
}

pub fn fetch_release_manifest(url: &str) -> Result<ReleaseManifest, CoreError> {
    let resp = http_request("GET", url, &BTreeMap::new(), None)?;
    if resp.status >= 400 {
        return Err(CoreError::Connection(format!("Release manifest HTTP {}", resp.status)));
    }
    Ok(serde_json::from_str(&resp.body)?)
}

/// Fetches full Manifest v2 package definitions from `/api/v1/marketplace/registry.json`
/// (with graceful fallback to `/api/v1/marketplace` summary items).
pub fn fetch_marketplace_manifests(endpoint: &str) -> Result<Vec<PackageManifest>, CoreError> {
    let resp = http_request("GET", endpoint, &BTreeMap::new(), None)?;
    if resp.status >= 400 {
        return Err(CoreError::Connection(format!("Marketplace HTTP {}", resp.status)));
    }
    let root: Value = serde_json::from_str(&resp.body)?;
    if let Some(arr) = root.get("packages").and_then(Value::as_array) {
        let mut out = Vec::new();
        for pkg in arr {
            // Prefer latest release's full embedded manifest if present
            if let Some(m) = pkg
                .get("releases")
                .and_then(Value::as_array)
                .and_then(|r| r.first())
                .and_then(|rel| rel.get("manifest"))
                .and_then(|v| serde_json::from_value::<PackageManifest>(v.clone()).ok())
            {
                let mut merged = m;
                if let Some(ver) = pkg.get("latest_version").and_then(Value::as_str) {
                    merged.version = ver.to_string();
                }
                if pkg.get("verified").and_then(Value::as_bool) == Some(true) {
                    merged.verified = true;
                }
                out.push(merged);
            } else if let Ok(m) = serde_json::from_value::<PackageManifest>(pkg.clone()) {
                out.push(m);
            }
        }
        return Ok(out);
    }
    if let Some(arr) = root.get("items").and_then(Value::as_array) {
        let mut out = Vec::new();
        for item in arr {
            if let Some(m) = item
                .get("manifest")
                .and_then(|v| serde_json::from_value::<PackageManifest>(v.clone()).ok())
            {
                out.push(m);
            } else if let Ok(m) = serde_json::from_value::<PackageManifest>(item.clone()) {
                out.push(m);
            }
        }
        return Ok(out);
    }
    Ok(Vec::new())
}

/// Caches a package manifest (and optional remote archive when `download_url` is set) locally with SHA-256 verification.
pub fn download_and_cache_package(manifest: &PackageManifest) -> Result<(String, Option<String>), CoreError> {
    let dir = package_cache_dir(manifest.kind, &manifest.id, &manifest.version);
    std::fs::create_dir_all(&dir)?;
    let manifest_path = dir.join("manifest.json");
    let manifest_bytes = serde_json::to_vec_pretty(manifest)?;
    std::fs::write(&manifest_path, &manifest_bytes)?;
    let mut verified_hash: Option<String> = None;

    if let Some(url) = manifest.download_url.as_deref().filter(|u| u.starts_with("https://")) {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build();
        let agent: ureq::Agent = config.into();
        if let Ok(mut resp) = agent
            .get(url)
            .header("User-Agent", concat!("andclient/", env!("CARGO_PKG_VERSION")))
            .call()
            && resp.status().as_u16() < 400
            && let Ok(bytes) = resp.body_mut().read_to_vec()
        {
            let actual = sha256_hex(&bytes);
            if let Some(expected) = manifest.sha256.as_deref().filter(|s| !s.is_empty())
                && !expected.eq_ignore_ascii_case(&actual)
            {
                return Err(CoreError::Invalid(format!(
                    "Package checksum mismatch for {}: expected {expected}, got {actual}",
                    manifest.id
                )));
            }
            let file_name = url.rsplit('/').next().unwrap_or("package.tar.gz");
            std::fs::write(dir.join(file_name), &bytes)?;
            verified_hash = Some(actual);
        }
    }
    Ok((dir.display().to_string(), verified_hash))
}

pub fn report_package_download(marketplace_url: &str, pkg_id: &str) {
    let origin = marketplace_url
        .split("/api/")
        .next()
        .unwrap_or("https://aaclient.cc.cd")
        .trim_end_matches('/');
    let url = format!("{origin}/api/v1/marketplace/{pkg_id}/download");
    let _ = http_request("POST", &url, &BTreeMap::new(), None);
}
