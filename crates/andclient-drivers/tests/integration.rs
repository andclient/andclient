use andclient_core::{CellValue, EngineKind, build_table_query, ensure_read_only_sql, process_rss_mb, redact_secrets};
use andclient_drivers::{DriverHub, create_sample_sqlite_db};

#[test]
fn real_sqlite_where_order_join_and_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("test.db");
    let profile = create_sample_sqlite_db(&db_path).unwrap();
    let hub = DriverHub::new().unwrap();

    assert!(hub.ping(&profile).is_ok());
    let tables = hub.list_tables(&profile).unwrap();
    assert!(tables.iter().any(|t| t.name == "orders"));
    assert!(tables.iter().any(|t| t.name == "organizations"));

    let where_sql = build_table_query(
        EngineKind::Sqlite,
        "main",
        "orders",
        "status = 'paid' AND total_cents > 100000",
        "total_cents DESC",
        10,
        0,
    );
    let filtered = hub.execute_sql(&profile, &where_sql).unwrap();
    assert_eq!(filtered.rows.len(), 3);
    assert!(filtered.to_delimited(',').contains("ORD-1007"));
    assert!(filtered.to_json_pretty().contains("annual"));
    assert!(filtered.to_sql_inserts("orders", EngineKind::Sqlite).contains("INSERT INTO \"orders\""));

    let joined = hub
        .execute_sql(
            &profile,
            "SELECT o.order_number, g.name FROM orders o JOIN organizations g ON g.id = o.org_id WHERE g.plan = 'enterprise'",
        )
        .unwrap();
    assert_eq!(joined.rows.len(), 4);
}

#[test]
fn read_only_guard_and_secret_redaction_and_rss() {
    assert!(ensure_read_only_sql("SELECT * FROM orders").is_ok());
    assert!(ensure_read_only_sql("DELETE FROM orders").is_err());
    assert!(ensure_read_only_sql("DROP TABLE orders").is_err());
    let redacted = redact_secrets("fail /Users/alice/db password=topsecret");
    assert!(!redacted.contains("alice"));
    assert!(!redacted.contains("topsecret"));
    assert!(process_rss_mb() < 200.0);
}

#[test]
fn sqlite_full_schema_hierarchy_introspection() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("hierarchy.db");
    let profile = create_sample_sqlite_db(&db_path).unwrap();
    let hub = DriverHub::new().unwrap();

    let info = hub.inspect_schema(&profile).unwrap();
    assert!(!info.tables.is_empty());
    let orders = info.tables.iter().find(|t| t.name == "orders").expect("orders table present");
    assert!(!orders.columns.is_empty(), "orders columns should be introspected");
    assert!(orders.row_estimate.unwrap_or(0) > 0, "orders row estimate should be > 0");
    assert!(!orders.foreign_keys.is_empty(), "orders foreign keys should be introspected");
    assert!(info.props.iter().any(|(k, _)| k == "File Size"));
    assert!(info.props.iter().any(|(k, _)| k == "Journal Mode"));
    assert!(info.props.iter().any(|(k, _)| k == "Foreign Keys"));
}

#[test]
fn sqlite_expression_index_and_implicit_fk_target() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("edge.db");
    let profile = create_sample_sqlite_db(&db_path).unwrap();
    let hub = DriverHub::new().unwrap();

    hub.execute_sql(&profile, "CREATE TABLE parents(id INTEGER PRIMARY KEY, label TEXT)").unwrap();
    hub.execute_sql(&profile, "CREATE TABLE children(id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parents, email TEXT)").unwrap();
    hub.execute_sql(&profile, "CREATE UNIQUE INDEX ix_child_expr ON children(parent_id, lower(email))").unwrap();

    let info = hub.inspect_schema(&profile).unwrap();
    let child = info.tables.iter().find(|t| t.name == "children").expect("children table");
    let idx = child.indexes.iter().find(|i| i.name == "ix_child_expr").expect("expr index");
    assert_eq!(idx.columns.len(), 2, "expression term must be preserved");
    assert_eq!(idx.columns[0], "parent_id");
    assert!(idx.columns[1].starts_with("<expr"), "expected expr placeholder, got {:?}", idx.columns[1]);

    let fk = child.foreign_keys.iter().find(|f| f.ref_table == "parents").expect("implicit fk");
    assert_eq!(fk.ref_column, "id", "implicit parent FK column should resolve to PK 'id'");
}

#[test]
fn sqlite_transactional_crud_and_rollback_and_cell_parsing() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("crud.db");
    let mut profile = create_sample_sqlite_db(&db_path).unwrap();
    let hub = DriverHub::new().unwrap();

    // CellValue SQL literal & type-aware parsing
    assert_eq!(CellValue::parse_edited("42", false, &CellValue::Int(0)).to_sql_literal(), "42");
    assert_eq!(CellValue::parse_edited("NULL", false, &CellValue::Text("a".into())).to_sql_literal(), "NULL");
    assert_eq!(CellValue::Text("O'Brien".into()).to_sql_literal(), "'O''Brien'");
    assert_eq!(CellValue::parse_edited("true", false, &CellValue::Bool(false)), CellValue::Bool(true));

    // PK introspection
    let pks = hub.fetch_table_pk_columns(&profile, "main", "orders");
    assert_eq!(pks, vec!["id".to_string()]);

    // Transactional batch INSERT + UPDATE + DELETE
    let stmts = vec![
        "INSERT INTO \"orders\" (\"org_id\", \"order_number\", \"status\", \"total_cents\", \"currency\", \"metadata_json\", \"created_at\") VALUES (1, 'ORD-9999', 'pending', 1234, 'USD', '{}', '2026-12-27T00:00:00Z')".to_string(),
        "UPDATE \"orders\" SET \"status\" = 'paid' WHERE \"order_number\" = 'ORD-9999'".to_string(),
    ];
    let affected = hub.execute_batch_dml(&profile, &stmts).unwrap();
    assert_eq!(affected, 2);
    let check = hub.execute_sql(&profile, "SELECT status, total_cents FROM orders WHERE order_number = 'ORD-9999'").unwrap();
    assert_eq!(check.rows.len(), 1);
    assert_eq!(check.rows[0][0], CellValue::Text("paid".into()));

    // Rollback atomicity: second statement fails, so first DELETE must NOT persist
    let bad = vec![
        "DELETE FROM \"orders\" WHERE \"order_number\" = 'ORD-9999'".to_string(),
        "UPDATE \"nonexistent_table_xyz\" SET \"a\" = 1".to_string(),
    ];
    assert!(hub.execute_batch_dml(&profile, &bad).is_err());
    let still_there = hub.execute_sql(&profile, "SELECT COUNT(*) FROM orders WHERE order_number = 'ORD-9999'").unwrap();
    assert_eq!(still_there.rows[0][0], CellValue::Int(1));

    // Read-only guardrail blocks DML
    profile.read_only = true;
    assert!(hub.execute_batch_dml(&profile, &stmts).is_err());
}

#[test]
fn sqlite_spatial_wkb_geofence_and_row_estimate() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("geo.db");
    let profile = create_sample_sqlite_db(&db_path).unwrap();
    let hub = DriverHub::new().unwrap();

    hub.execute_sql(&profile, "CREATE TABLE geofences(id INTEGER PRIMARY KEY, name TEXT, zone GEOMETRY, created_at DATETIME)").unwrap();
    // Insert WKB MySQL-style SRID=4326 Point via hex blob
    let mut mysql_pt = Vec::new();
    mysql_pt.extend_from_slice(&4326u32.to_le_bytes());
    mysql_pt.push(1);
    mysql_pt.extend_from_slice(&1u32.to_le_bytes());
    mysql_pt.extend_from_slice(&77.2090f64.to_le_bytes());
    mysql_pt.extend_from_slice(&28.6139f64.to_le_bytes());
    let hex_lit: String = mysql_pt.iter().map(|b| format!("{b:02x}")).collect();
    hub.execute_sql(&profile, &format!("INSERT INTO geofences (name, zone, created_at) VALUES ('HQ', X'{hex_lit}', '2026-12-27 12:00:00')")).unwrap();

    let res = hub.execute_sql(&profile, "SELECT name, zone, created_at FROM geofences").unwrap();
    assert_eq!(res.columns[1].data_type.to_ascii_uppercase(), "GEOMETRY");
    match &res.rows[0][1] {
        CellValue::Geometry { srid, wkt, .. } => {
            assert_eq!(*srid, Some(4326));
            assert!(wkt.starts_with("POINT (77.209 28.6139)"));
        }
        other => panic!("Expected Geometry cell, got {other:?}"),
    }
    assert!(res.rows[0][1].to_sql_literal().starts_with("ST_GeomFromText('POINT"));
    assert_eq!(hub.estimate_row_count(&profile, "main", "geofences"), Some(1));
    assert!(process_rss_mb() < 200.0);
}
