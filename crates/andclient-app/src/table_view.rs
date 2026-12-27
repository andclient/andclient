//! Virtualized, resizable, sortable, multi-selectable result grid delegate built on GPUI Kit DataTable.

use andclient_core::{CellValue, QueryResult};
use gpui_kit::component::{
    ActiveTheme as _,
    table::{Column, ColumnSort, TableDelegate, TableState},
    *,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub struct ResultTableDelegate {
    pub result: QueryResult,
    pub columns: Vec<Column>,
    pub row_order: Vec<usize>,
}

impl ResultTableDelegate {
    pub fn new(result: QueryResult) -> Self {
        let columns = result
            .columns
            .iter()
            .map(|c| {
                let is_num = c.data_type.to_ascii_uppercase().contains("INT")
                    || c.data_type.to_ascii_uppercase().contains("REAL")
                    || c.data_type.to_ascii_uppercase().contains("FLOAT")
                    || c.data_type.to_ascii_uppercase().contains("NUM")
                    || c.data_type.to_ascii_uppercase().contains("DEC");
                let mut col = Column::new(c.name.clone(), c.name.clone())
                    .sortable()
                    .resizable(true)
                    .movable(true)
                    .selectable(true)
                    .min_width(px(72.))
                    .width(px(if c.name == "id" {
                        84.
                    } else if c.name.contains("json") || c.name.contains("meta") {
                        260.
                    } else {
                        156.
                    }));
                if is_num {
                    col = col.text_right();
                }
                col
            })
            .collect();
        let row_order = (0..result.rows.len()).collect();
        Self { result, columns, row_order }
    }

    pub fn set_result(&mut self, result: QueryResult) {
        *self = Self::new(result);
    }

    pub fn real_row_index(&self, visible_row_ix: usize) -> Option<usize> {
        self.row_order.get(visible_row_ix).copied()
    }

    pub fn cell_value(&self, visible_row_ix: usize, col_ix: usize) -> Option<&CellValue> {
        let real = self.real_row_index(visible_row_ix)?;
        self.result.rows.get(real)?.get(col_ix)
    }

    pub fn row_json_pretty(&self, visible_row_ix: usize) -> String {
        self.real_row_index(visible_row_ix)
            .map(|r| serde_json::to_string_pretty(&self.result.row_as_json(r)).unwrap_or_default())
            .unwrap_or_default()
    }
}

impl TableDelegate for ResultTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.row_order.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        self.columns.get(col_ix).cloned().unwrap_or_default()
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        for (i, c) in self.columns.iter_mut().enumerate() {
            c.sort = Some(if i == col_ix { sort } else { ColumnSort::Default });
        }
        match sort {
            ColumnSort::Default => {
                self.row_order = (0..self.result.rows.len()).collect();
            }
            ColumnSort::Ascending | ColumnSort::Descending => {
                let rows = &self.result.rows;
                self.row_order.sort_by(|&a, &b| {
                    let va = rows.get(a).and_then(|r| r.get(col_ix)).map(CellValue::display).unwrap_or_default();
                    let vb = rows.get(b).and_then(|r| r.get(col_ix)).map(CellValue::display).unwrap_or_default();
                    let ord = match (va.parse::<f64>(), vb.parse::<f64>()) {
                        (Ok(na), Ok(nb)) => na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal),
                        _ => va.cmp(&vb),
                    };
                    if matches!(sort, ColumnSort::Descending) { ord.reverse() } else { ord }
                });
            }
        }
        cx.notify();
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(col) = self.result.columns.get(col_ix) else {
            return div().into_any_element();
        };
        let dtype = col.data_type.to_ascii_lowercase();
        let show_type = !dtype.is_empty() && dtype != "value";
        h_flex()
            .w_full()
            .gap_1p5()
            .items_center()
            .justify_between()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .truncate()
                    .child(col.name.clone()),
            )
            .when(show_type, |el| {
                el.child(
                    div()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground)
                        .child(dtype),
                )
            })
            .into_any_element()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(val) = self.cell_value(row_ix, col_ix) else {
            return div().into_any_element();
        };
        let (text, color, is_mono, pill_bg) = match val {
            CellValue::Null => ("NULL".to_string(), cx.theme().muted_foreground, true, None),
            CellValue::Bool(b) => (
                b.to_string(),
                if *b { Hsla::from(rgba(0x4ade80ff)) } else { Hsla::from(rgba(0xf87171ff)) },
                true,
                Some(if *b { Hsla::from(rgba(0x4ade8022)) } else { Hsla::from(rgba(0xf8717122)) }),
            ),
            CellValue::Int(i) => (i.to_string(), Hsla::from(rgba(0xffb596ff)), true, None),
            CellValue::Float(f) => (format!("{f}"), Hsla::from(rgba(0xffb596ff)), true, None),
            CellValue::Json(v) => (v.to_string(), Hsla::from(rgba(0x60a5faff)), true, None),
            CellValue::Bytes(_) => (val.display(), Hsla::from(rgba(0xfbbf24ff)), true, None),
            CellValue::Text(s) => match s.as_str() {
                "paid" | "active" | "ok" | "completed" => (s.clone(), Hsla::from(rgba(0x4ade80ff)), false, Some(Hsla::from(rgba(0x4ade8022)))),
                "shipped" | "enterprise" | "admin" => (s.clone(), Hsla::from(rgba(0x60a5faff)), false, Some(Hsla::from(rgba(0x2563eb33)))),
                "pending" | "pro" | "trial" => (s.clone(), Hsla::from(rgba(0xfbbf24ff)), false, Some(Hsla::from(rgba(0xfbbf2422)))),
                "refunded" | "cancelled" | "failed" | "error" => (s.clone(), Hsla::from(rgba(0xf87171ff)), false, Some(Hsla::from(rgba(0xf8717122)))),
                _ => (s.clone(), cx.theme().foreground, false, None),
            },
        };
        if let Some(bg) = pill_bg {
            return h_flex()
                .w_full()
                .items_center()
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(bg)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(text),
                )
                .into_any_element();
        }
        let mut el = div()
            .w_full()
            .truncate()
            .text_sm()
            .text_color(color);
        if is_mono {
            el = el.font_family(cx.theme().mono_font_family.clone());
        }
        el.child(text).into_any_element()
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        self.cell_value(row_ix, col_ix).map(|v| v.display().into())
    }
}
