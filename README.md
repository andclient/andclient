# andclient

Original cross-platform database, API, and infrastructure workbench built from scratch in Rust on top of `gpui-kit`.

Website & Marketplace: **https://aaclient.cc.cd**

## Features

- **Activity Bar + Draggable & Resizable Nested DockArea** (Left Explorer, Center tabbed/split Editors & Grids, Bottom Output & MCP Server, Right Inspector)
- **1,830+ Crisp Lucide SVG Icons** bundled via `gpui-kit`
- **Data Grid with Top `WHERE` & `ORDER BY` Filter Bar**, `LIMIT` control, pagination, column resize & sort, cell/row/column selection, CSV/TSV/JSON/SQL `INSERT` export, and **Table ↔ JSON** toggle
- **100% Selectable Dynamic Text** in the Cell/Row JSON Inspector, SQL results JSON view, API responses, and Output logs
- **Syntax-Highlighted SQL Console** (`tree-sitter-sql`) with live execution & resizable result grid
- **Real Database & Service Drivers**: bundled **SQLite** (auto-creates a local sample `.db` on first launch), **PostgreSQL** (`tokio-postgres` + `rustls`), **MySQL / MariaDB** (`mysql_async` + `rustls`), **Redis / Valkey** (`redis`), **ClickHouse HTTP**, and **HTTP/REST API Client**
- **Built-in MCP Server** (`andclient mcp serve`)
- **Live Marketplace Sync** (`https://aaclient.cc.cd/api/v1/marketplace`) & **Release Auto-Check** (`https://aaclient.cc.cd/release-manifest.json`)
- **Welcome Screen & Appearance Studio**: keymap presets, dark/light mode, density, corner rounding, developer mode, crash reporting & telemetry opt-in toggles

## Build & Test

```sh
cargo test --workspace
cargo run --release -p andclient-app
```

## License

Dual-licensed under MIT OR Apache-2.0 — Copyright (c) 2026 Unstring.
