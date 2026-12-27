//! Built-in MCP JSON-RPC 2.0 stdio server exposing saved connections, schema inspection, and read-only SQL queries.

use andclient_core::{ConnProfile, config_dir, ensure_read_only_sql, load_json};
use andclient_drivers::DriverHub;
use serde_json::{Value, json};
use std::io::{BufRead, Write};

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_connections",
            "description": "List saved database and service connection profiles",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_tables",
            "description": "List schemas, tables, views, or keys for a saved connection",
            "inputSchema": {
                "type": "object",
                "properties": { "connection_id": { "type": "string" } },
                "required": ["connection_id"]
            }
        },
        {
            "name": "query_readonly",
            "description": "Execute a read-only SQL query against a saved connection",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "connection_id": { "type": "string" },
                    "sql": { "type": "string" }
                },
                "required": ["connection_id", "sql"]
            }
        }
    ])
}

pub fn handle_request(req: &Value, hub: &DriverHub, profiles: &[ConnProfile]) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "serverInfo": { "name": "andclient-mcp", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let res = match name {
                "list_connections" => Ok(json!(
                    profiles
                        .iter()
                        .map(|p| json!({
                            "id": p.id,
                            "name": p.name,
                            "engine": p.engine.label(),
                            "read_only": p.read_only
                        }))
                        .collect::<Vec<_>>()
                )),
                "list_tables" => {
                    let cid = args.get("connection_id").and_then(Value::as_str).unwrap_or("");
                    profiles
                        .iter()
                        .find(|p| p.id == cid)
                        .ok_or_else(|| format!("connection not found: {cid}"))
                        .and_then(|p| hub.list_tables(p).map_err(|e| e.to_string()))
                        .and_then(|t| serde_json::to_value(t).map_err(|e| e.to_string()))
                }
                "query_readonly" => {
                    let cid = args.get("connection_id").and_then(Value::as_str).unwrap_or("");
                    let sql = args.get("sql").and_then(Value::as_str).unwrap_or("");
                    ensure_read_only_sql(sql)
                        .map_err(|e| e.to_string())
                        .and_then(|_| {
                            profiles
                                .iter()
                                .find(|p| p.id == cid)
                                .ok_or_else(|| format!("connection not found: {cid}"))
                        })
                        .and_then(|p| hub.execute_sql(p, sql).map_err(|e| e.to_string()))
                        .and_then(|r| serde_json::from_str::<Value>(&r.to_json_pretty()).map_err(|e| e.to_string()))
                }
                other => Err(format!("unknown tool: {other}")),
            };
            match res {
                Ok(v) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "content": [{ "type": "text", "text": v.to_string() }] }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32000, "message": msg }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {other}") }
        }),
    }
}

pub fn serve_stdio() -> std::io::Result<()> {
    let hub = DriverHub::new().expect("init driver runtime");
    let profiles: Vec<ConnProfile> = load_json(&config_dir().join("connections.json")).unwrap_or_default();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(req) = serde_json::from_str::<Value>(&line) {
            let resp = handle_request(&req, &hub, &profiles);
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}
