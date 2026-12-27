use andclient_core::{EngineKind, build_table_query, ensure_read_only_sql, process_rss_mb, redact_secrets};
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
