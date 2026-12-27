//! Real database, key-value, ClickHouse HTTP, and REST API execution drivers.

use andclient_core::{
    CellValue, ColumnInfo, ConnProfile, CoreError, EngineKind, MarketplacePackage,
    PackageManifest, QueryResult, ReleaseManifest, TableInfo, ensure_read_only_sql,
    package_cache_dir, sha256_hex,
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
                    })
                    .collect())
            }
            EngineKind::HttpApi => Ok(Vec::new()),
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
        });
    }
    Ok(tables)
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
        .column_names()
        .into_iter()
        .map(|name| ColumnInfo {
            name: name.to_string(),
            data_type: "VALUE".to_string(),
            nullable: true,
            primary_key: false,
        })
        .collect();
    let mut rows = Vec::new();
    let mut mapped = stmt.query([]).map_err(|e| CoreError::Query(e.to_string()))?;
    while let Some(row) = mapped.next().map_err(|e| CoreError::Query(e.to_string()))? {
        let mut vals = Vec::with_capacity(col_count);
        for i in 0..col_count {
            let v = match row.get_ref(i).map_err(|e| CoreError::Query(e.to_string()))? {
                rusqlite::types::ValueRef::Null => CellValue::Null,
                rusqlite::types::ValueRef::Integer(n) => CellValue::Int(n),
                rusqlite::types::ValueRef::Real(f) => CellValue::Float(f),
                rusqlite::types::ValueRef::Text(b) => {
                    let s = String::from_utf8_lossy(b).into_owned();
                    if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
                        serde_json::from_str::<Value>(&s)
                            .map(CellValue::Json)
                            .unwrap_or(CellValue::Text(s))
                    } else {
                        CellValue::Text(s)
                    }
                }
                rusqlite::types::ValueRef::Blob(b) => CellValue::Bytes(b.to_vec()),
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

async fn pg_list_tables(profile: &ConnProfile) -> Result<Vec<TableInfo>, CoreError> {
    let client = pg_connect(profile).await?;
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
        })
        .collect())
}

async fn pg_query(profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let client = pg_connect(profile).await?;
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
                        .map(|c| ColumnInfo {
                            name: c.name().to_string(),
                            data_type: "text".to_string(),
                            nullable: true,
                            primary_key: false,
                        })
                        .collect();
                }
                let vals = (0..row.len())
                    .map(|i| row.get(i).map(|s| CellValue::Text(s.to_string())).unwrap_or(CellValue::Null))
                    .collect();
                rows.push(vals);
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

async fn mysql_list_tables(profile: &ConnProfile) -> Result<Vec<TableInfo>, CoreError> {
    let mut conn = mysql_conn(profile).await?;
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
        })
        .collect())
}

async fn mysql_query(profile: &ConnProfile, sql: &str) -> Result<QueryResult, CoreError> {
    let start = Instant::now();
    let mut conn = mysql_conn(profile).await?;
    let result: Vec<mysql_async::Row> = conn.query(sql).await.map_err(|e| CoreError::Query(e.to_string()))?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    for row in result {
        if columns.is_empty() {
            columns = row
                .columns_ref()
                .iter()
                .map(|c| ColumnInfo {
                    name: c.name_str().to_string(),
                    data_type: format!("{:?}", c.column_type()),
                    nullable: true,
                    primary_key: false,
                })
                .collect();
        }
        let mut vals = Vec::with_capacity(row.len());
        for i in 0..row.len() {
            let cell = match row.as_ref(i) {
                Some(mysql_async::Value::NULL) | None => CellValue::Null,
                Some(mysql_async::Value::Int(n)) => CellValue::Int(*n),
                Some(mysql_async::Value::UInt(u)) => CellValue::Int(*u as i64),
                Some(mysql_async::Value::Float(f)) => CellValue::Float(*f as f64),
                Some(mysql_async::Value::Double(f)) => CellValue::Float(*f),
                Some(mysql_async::Value::Bytes(b)) => CellValue::Text(String::from_utf8_lossy(b).into_owned()),
                Some(other) => CellValue::Text(format!("{other:?}")),
            };
            vals.push(cell);
        }
        rows.push(vals);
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
