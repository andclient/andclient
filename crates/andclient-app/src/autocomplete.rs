//! Reusable, zero-lag context-aware autosuggestion engine for SQL, WHERE/ORDER filters,
//! API URLs, `{{envVar}}` templates, HTTP headers/values, and tags.

use andclient_core::{DatabaseSchemaInfo, QueryResult};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub label: String,
    pub insert: String,
    pub kind: &'static str, // "kw" | "tbl" | "col" | "val" | "var" | "hdr" | "url" | "fn" | "tag"
    pub detail: String,
}

pub const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "JOIN", "LEFT JOIN", "RIGHT JOIN", "INNER JOIN",
    "FULL OUTER JOIN", "ON", "AND", "OR", "NOT", "IN", "LIKE", "ILIKE", "BETWEEN",
    "IS NULL", "IS NOT NULL", "ORDER BY", "GROUP BY", "HAVING", "LIMIT", "OFFSET",
    "DISTINCT", "AS", "ASC", "DESC", "INSERT INTO", "VALUES", "UPDATE", "SET",
    "DELETE FROM", "CREATE TABLE", "ALTER TABLE", "DROP TABLE", "UNION", "UNION ALL",
    "WITH", "CASE", "WHEN", "THEN", "ELSE", "END", "EXISTS", "CAST",
];

pub const SQL_FUNCTIONS: &[&str] = &[
    "COUNT(*)", "SUM(", "AVG(", "MIN(", "MAX(", "COALESCE(", "LOWER(", "UPPER(",
    "LENGTH(", "SUBSTR(", "TRIM(", "ROUND(", "NOW()", "CURRENT_TIMESTAMP",
];

pub const HTTP_HEADERS: &[&str] = &[
    "Accept", "Accept-Encoding", "Accept-Language", "Authorization", "Cache-Control",
    "Content-Type", "Cookie", "Host", "If-None-Match", "Origin", "Pragma", "Referer",
    "User-Agent", "X-API-Key", "X-Correlation-Id", "X-Forwarded-For", "X-Request-Id",
];

/// Returns `(token_start_byte, token_str)` for the trailing identifier/template fragment.
pub fn trailing_token(text: &str) -> (usize, &str) {
    let bytes = text.as_bytes();
    let mut i = bytes.len();
    while i > 0 {
        let ch = bytes[i - 1] as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-' | '{' | '}' | ':' | '/' | '?') {
            i -= 1;
        } else {
            break;
        }
    }
    (i, &text[i..])
}

/// Replaces the trailing token of `text` with `insert`.
pub fn replace_trailing_token(text: &str, insert: &str) -> String {
    let (start, _) = trailing_token(text);
    format!("{}{}", &text[..start], insert)
}

pub fn sql_suggestions(
    full_text: &str,
    schema: Option<&DatabaseSchemaInfo>,
    max_items: usize,
) -> Vec<Suggestion> {
    let (_, tok) = trailing_token(full_text);
    if tok.trim().is_empty() {
        return Vec::new();
    }
    let low = tok.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    // Handle table.column or alias.column completion
    if let Some((prefix, col_part)) = tok.rsplit_once('.') {
        let p_low = prefix.to_ascii_lowercase();
        let c_low = col_part.to_ascii_lowercase();
        if let Some(info) = schema {
            let mut matched_cols = Vec::new();
            for t in info.tables.iter().chain(info.views.iter()) {
                if t.name.to_ascii_lowercase() == p_low
                    || t.name.to_ascii_lowercase().starts_with(&p_low)
                {
                    for c in &t.columns {
                        if c_low.is_empty() || c.name.to_ascii_lowercase().contains(&c_low) {
                            matched_cols.push((t.name.clone(), c.name.clone(), c.data_type.clone()));
                        }
                    }
                }
            }
            for (tname, cname, dtype) in matched_cols {
                let ins = format!("{prefix}.{cname}");
                if seen.insert(ins.clone()) {
                    out.push(Suggestion {
                        label: cname,
                        insert: ins,
                        kind: "col",
                        detail: format!("{tname} · {dtype}"),
                    });
                }
            }
        }
        out.truncate(max_items);
        return out;
    }

    if let Some(info) = schema {
        for t in info.tables.iter().chain(info.views.iter()) {
            if t.name.to_ascii_lowercase().contains(&low) && seen.insert(t.name.clone()) {
                out.push(Suggestion {
                    label: t.name.clone(),
                    insert: t.name.clone(),
                    kind: "tbl",
                    detail: format!("{} cols", t.columns.len()),
                });
            }
        }
        for t in info.tables.iter().chain(info.views.iter()) {
            for c in &t.columns {
                if c.name.to_ascii_lowercase().contains(&low) && seen.insert(format!("col:{}", c.name)) {
                    out.push(Suggestion {
                        label: c.name.clone(),
                        insert: c.name.clone(),
                        kind: "col",
                        detail: format!("{} ({})", t.name, c.data_type),
                    });
                }
            }
        }
    }

    for kw in SQL_KEYWORDS {
        if kw.to_ascii_lowercase().starts_with(&low) && seen.insert((*kw).to_string()) {
            out.push(Suggestion {
                label: (*kw).to_string(),
                insert: (*kw).to_string(),
                kind: "kw",
                detail: "keyword".into(),
            });
        }
    }
    for f in SQL_FUNCTIONS {
        if f.to_ascii_lowercase().starts_with(&low) && seen.insert((*f).to_string()) {
            out.push(Suggestion {
                label: (*f).to_string(),
                insert: (*f).to_string(),
                kind: "fn",
                detail: "function".into(),
            });
        }
    }
    out.truncate(max_items);
    out
}

pub fn where_suggestions(full_text: &str, result: &QueryResult, max_items: usize) -> Vec<Suggestion> {
    let trimmed = full_text.trim();
    let (_, tok) = trailing_token(full_text);
    let low = tok.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    if trimmed.is_empty() {
        for c in &result.columns {
            out.push(Suggestion {
                label: c.name.clone(),
                insert: format!("{} = ", c.name),
                kind: "col",
                detail: c.data_type.clone(),
            });
        }
        out.truncate(max_items);
        return out;
    }

    // Suggest column names
    for c in &result.columns {
        if (low.is_empty() || c.name.to_ascii_lowercase().contains(&low)) && seen.insert(c.name.clone()) {
            out.push(Suggestion {
                label: c.name.clone(),
                insert: c.name.clone(),
                kind: "col",
                detail: c.data_type.clone(),
            });
        }
    }

    // Suggest distinct sample values from active column if `col = ` pattern appears
    if let Some((lhs, _)) = full_text.rsplit_once('=') {
        let col_cand = lhs.split_whitespace().last().unwrap_or("").trim_matches('"').trim_matches('`');
        if let Some(ci) = result.columns.iter().position(|c| c.name.eq_ignore_ascii_case(col_cand)) {
            let mut vals = BTreeSet::new();
            for row in result.rows.iter().take(60) {
                if let Some(v) = row.get(ci) {
                    let s = v.display();
                    if !s.is_empty() && s != "NULL" {
                        vals.insert(s);
                    }
                }
            }
            for v in vals {
                let lit = format!("'{}'", v.replace('\'', "''"));
                if (low.is_empty() || v.to_ascii_lowercase().contains(&low)) && seen.insert(lit.clone()) {
                    out.push(Suggestion {
                        label: v,
                        insert: lit,
                        kind: "val",
                        detail: col_cand.to_string(),
                    });
                }
            }
        }
    }

    for op in ["AND ", "OR ", "LIKE '%", "IN (", "IS NULL", "IS NOT NULL", "BETWEEN "] {
        if !low.is_empty() && op.to_ascii_lowercase().starts_with(&low) && seen.insert(op.to_string()) {
            out.push(Suggestion {
                label: op.trim().to_string(),
                insert: op.to_string(),
                kind: "kw",
                detail: "operator".into(),
            });
        }
    }
    out.truncate(max_items);
    out
}

pub fn order_suggestions(full_text: &str, result: &QueryResult, max_items: usize) -> Vec<Suggestion> {
    let (_, tok) = trailing_token(full_text);
    let low = tok.to_ascii_lowercase();
    let mut out = Vec::new();
    for c in &result.columns {
        if low.is_empty() || c.name.to_ascii_lowercase().contains(&low) {
            out.push(Suggestion {
                label: format!("{} DESC", c.name),
                insert: format!("{} DESC", c.name),
                kind: "col",
                detail: "descending".into(),
            });
            out.push(Suggestion {
                label: format!("{} ASC", c.name),
                insert: format!("{} ASC", c.name),
                kind: "col",
                detail: "ascending".into(),
            });
        }
    }
    out.truncate(max_items);
    out
}

pub fn api_url_suggestions(
    raw: &str,
    env_vars: &BTreeMap<String, String>,
    urls: &[String],
    max_items: usize,
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    if let Some(pos) = raw.rfind("{{") {
        let frag = raw[pos + 2..].to_ascii_lowercase();
        if !frag.contains("}}") {
            for (k, v) in env_vars {
                if frag.is_empty() || k.to_ascii_lowercase().contains(&frag) {
                    out.push(Suggestion {
                        label: format!("{{{{{k}}}}}"),
                        insert: format!("{}{{{{{k}}}}}", &raw[..pos]),
                        kind: "var",
                        detail: v.clone(),
                    });
                }
            }
            out.truncate(max_items);
            return out;
        }
    }

    let low = raw.trim().to_ascii_lowercase();
    for u in urls {
        if (low.is_empty() || u.to_ascii_lowercase().contains(&low)) && u != raw && seen.insert(u.clone()) {
            out.push(Suggestion {
                label: u.clone(),
                insert: u.clone(),
                kind: "url",
                detail: "saved / history".into(),
            });
        }
    }
    for (k, v) in env_vars {
        let pat = format!("{{{{{k}}}}}");
        if (low.is_empty() || k.to_ascii_lowercase().contains(&low)) && seen.insert(pat.clone()) {
            out.push(Suggestion {
                label: pat.clone(),
                insert: format!("{raw}{pat}"),
                kind: "var",
                detail: v.clone(),
            });
        }
    }
    out.truncate(max_items);
    out
}

pub fn http_header_name_suggestions(raw: &str, max_items: usize) -> Vec<Suggestion> {
    let low = raw.trim().to_ascii_lowercase();
    HTTP_HEADERS
        .iter()
        .filter(|h| low.is_empty() || h.to_ascii_lowercase().contains(&low))
        .take(max_items)
        .map(|h| Suggestion {
            label: (*h).to_string(),
            insert: (*h).to_string(),
            kind: "hdr",
            detail: "HTTP header".into(),
        })
        .collect()
}

pub fn http_header_value_suggestions(
    header_name: &str,
    raw: &str,
    env_vars: &BTreeMap<String, String>,
    max_items: usize,
) -> Vec<Suggestion> {
    let h = header_name.trim().to_ascii_lowercase();
    let low = raw.trim().to_ascii_lowercase();
    let mut cands: Vec<(&str, &str)> = match h.as_str() {
        "content-type" => vec![
            ("application/json", "JSON"),
            ("application/x-www-form-urlencoded", "Form"),
            ("multipart/form-data", "Multipart"),
            ("text/plain", "Text"),
        ],
        "accept" => vec![("application/json", "JSON"), ("*/*", "Any"), ("text/event-stream", "SSE")],
        "authorization" => vec![("Bearer {{token}}", "Bearer"), ("Basic ", "Basic")],
        "cache-control" => vec![("no-cache", "No cache"), ("max-age=0", "Revalidate")],
        _ => Vec::new(),
    };
    let mut out: Vec<Suggestion> = cands
        .drain(..)
        .filter(|(v, _)| low.is_empty() || v.to_ascii_lowercase().contains(&low))
        .map(|(v, d)| Suggestion { label: v.to_string(), insert: v.to_string(), kind: "val", detail: d.to_string() })
        .collect();
    for (k, v) in env_vars {
        let pat = format!("{{{{{k}}}}}");
        if low.is_empty() || k.to_ascii_lowercase().contains(&low) || raw.contains("{{") {
            out.push(Suggestion { label: pat.clone(), insert: pat, kind: "var", detail: v.clone() });
        }
    }
    out.truncate(max_items);
    out
}

pub fn suggestion_badge_color(kind: &str) -> Hsla {
    match kind {
        "tbl" => Hsla::from(rgba(0x38bdf8ff)),
        "col" => Hsla::from(rgba(0x34d399ff)),
        "kw" => Hsla::from(rgba(0xc084fcff)),
        "fn" => Hsla::from(rgba(0xfbbf24ff)),
        "var" => Hsla::from(rgba(0xf472b6ff)),
        "hdr" => Hsla::from(rgba(0x60a5faff)),
        "url" => Hsla::from(rgba(0x2dd4bfff)),
        "tag" => Hsla::from(rgba(0xfb923cff)),
        _ => Hsla::from(rgba(0x94a3b8ff)),
    }
}

/// Renders a crisp, floating dropdown list of suggestions.
pub fn render_suggestion_list<F>(
    id_prefix: &'static str,
    suggestions: &[Suggestion],
    selected_ix: usize,
    ctrl_r: Pixels,
    cx: &App,
    on_pick: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    if suggestions.is_empty() {
        return Empty.into_any_element();
    }
    let pop_bg = cx.theme().popover;
    let border = cx.theme().border;
    let fg = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let sel_bg = cx.theme().list_active;
    let mono = cx.theme().mono_font_family.clone();

    v_flex()
        .id(SharedString::from(format!("{id_prefix}-popup")))
        .w_full()
        .max_h(px(210.))
        .overflow_y_scroll()
        .rounded(ctrl_r)
        .bg(pop_bg)
        .border_1()
        .border_color(border)
        .shadow_lg()
        .p_1()
        .gap_0p5()
        .children(suggestions.iter().enumerate().map(|(ix, s)| {
            let is_sel = ix == selected_ix;
            let insert_val = s.insert.clone();
            let cb = on_pick.clone();
            let badge_c = suggestion_badge_color(s.kind);
            h_flex()
                .id(SharedString::from(format!("{id_prefix}-s-{ix}")))
                .px_2()
                .py_1()
                .gap_2()
                .rounded(ctrl_r)
                .items_center()
                .justify_between()
                .cursor_pointer()
                .when(is_sel, |e| e.bg(sel_bg))
                .hover(|st| st.bg(sel_bg))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    cb(insert_val.clone(), window, cx);
                })
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(28.))
                                .text_xs()
                                .font_family(mono.clone())
                                .font_weight(FontWeight::BOLD)
                                .text_color(badge_c)
                                .child(s.kind),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(fg)
                                .truncate()
                                .child(s.label.clone()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(s.detail.clone()),
                )
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{api_url_suggestions, http_header_name_suggestions, replace_trailing_token, sql_suggestions};
    use andclient_core::{ColumnInfo, DatabaseSchemaInfo, TableInfo};
    use std::collections::BTreeMap;

    #[test]
    fn sql_and_api_autosuggestions_work() {
        let schema = DatabaseSchemaInfo {
            tables: vec![TableInfo {
                schema: "main".into(),
                name: "orders".into(),
                kind: "table".into(),
                row_estimate: Some(8),
                columns: vec![
                    ColumnInfo { name: "id".into(), data_type: "INTEGER".into(), nullable: false, primary_key: true },
                    ColumnInfo { name: "total_cents".into(), data_type: "INTEGER".into(), nullable: false, primary_key: false },
                ],
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
            }],
            views: Vec::new(),
            triggers: Vec::new(),
            users: Vec::new(),
            props: Vec::new(),
        };
        let kw = sql_suggestions("sel", Some(&schema), 5);
        assert!(kw.iter().any(|s| s.label == "SELECT"));
        let member = sql_suggestions("SELECT o.", Some(&schema), 5);
        assert!(member.iter().any(|s| s.label == "total_cents" && s.insert == "o.total_cents"));
        assert_eq!(replace_trailing_token("SELECT o.", "o.total_cents"), "SELECT o.total_cents");

        let mut vars = BTreeMap::new();
        vars.insert("baseUrl".into(), "https://aaclient.cc.cd".into());
        let urls = api_url_suggestions("{{ba", &vars, &[], 5);
        assert_eq!(urls.first().map(|s| s.insert.as_str()), Some("{{baseUrl}}"));
        let hdrs = http_header_name_suggestions("auth", 5);
        assert!(hdrs.iter().any(|s| s.label == "Authorization"));
    }
}
