//! Professional spreadsheet-grade CRUD data grid with:
//! - Drag-to-select multi-cell rectangles, Shift+click range, Cmd/Ctrl+click toggle, row/col header select
//! - Arrow / Shift+Arrow keyboard navigation, Enter / F2 / double-click inline cell editing, Tab commit-next
//! - Staged CRUD: + Insert Row, - Mark Delete, Edit Cell / Set NULL, Revert, Preview SQL, atomic Save (N)
//! - Copy selected range as TSV / CSV / JSON / SQL INSERTs
//! - Automatic scroll-to-load detection emitting `LoadMore`.

use andclient_core::{CellValue, EngineKind, QueryResult};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet};

const ROW_NUM_W: f32 = 46.0;
const HEADER_H: f32 = 30.0;
const ROW_H: f32 = 28.0;

#[derive(Clone, Debug)]
pub enum GridEvent {
    SelectionChanged {
        label: String,
        column: String,
        value: String,
        row_json: String,
    },
    LoadMore,
    DirtyChanged(usize),
    RequestSave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellCoord {
    pub row: usize,
    pub col: usize,
}

pub struct DataGridView {
    focus_handle: FocusHandle,
    pub result: QueryResult,
    pub row_order: Vec<usize>,
    pub sort_col: Option<(usize, bool)>, // (col_ix, ascending)
    pub col_widths: Vec<f32>,
    // Selection state
    anchor: Option<CellCoord>,
    active: Option<CellCoord>,
    extra_cells: BTreeSet<CellCoord>,
    dragging: bool,
    // Editing & staged CRUD state
    pub editable: bool,
    dirty_edits: BTreeMap<(usize, usize), CellValue>, // (real_row_ix, col_ix) -> new value
    deleted_rows: BTreeSet<usize>,                    // real_row_ix
    inserted_rows: Vec<Vec<CellValue>>,
    editing: Option<(usize, usize, bool)>, // (vis_row_ix, col_ix, is_inserted)
    edit_input: Entity<InputState>,
    // Scroll-to-load
    scroll_handle: ScrollHandle,
    pub has_more: bool,
    loading_more: bool,
    _subs: Vec<Subscription>,
}

impl DataGridView {
    pub fn new(
        result: QueryResult,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let edit_input = cx.new(|cx| InputState::new(window, cx).placeholder("value or NULL"));
        let col_widths = Self::compute_widths(&result);
        let row_order = (0..result.rows.len()).collect();
        let sub = cx.subscribe_in(&edit_input, window, |this, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.commit_edit(false, cx);
                }
                _ => {}
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            result,
            row_order,
            sort_col: None,
            col_widths,
            anchor: None,
            active: None,
            extra_cells: BTreeSet::new(),
            dragging: false,
            editable,
            dirty_edits: BTreeMap::new(),
            deleted_rows: BTreeSet::new(),
            inserted_rows: Vec::new(),
            editing: None,
            edit_input,
            scroll_handle: ScrollHandle::new(),
            has_more: false,
            loading_more: false,
            _subs: vec![sub],
        }
    }

    fn compute_widths(res: &QueryResult) -> Vec<f32> {
        res.columns
            .iter()
            .map(|c| {
                let n = c.name.to_ascii_lowercase();
                if n == "id" || n.ends_with("_id") {
                    70.0
                } else if n == "currency" {
                    82.0
                } else if n == "status" {
                    104.0
                } else if n.contains("cents") || n.contains("amount") || n.contains("total") || n.contains("count") {
                    108.0
                } else if n == "order_number" {
                    118.0
                } else if n.contains("json") || n.contains("meta") {
                    240.0
                } else if n.contains("created") || n.contains("updated") || n.contains("email") {
                    172.0
                } else {
                    138.0
                }
            })
            .collect()
    }

    pub fn set_result(&mut self, result: QueryResult, has_more: bool, cx: &mut Context<Self>) {
        self.col_widths = Self::compute_widths(&result);
        self.row_order = (0..result.rows.len()).collect();
        self.result = result;
        self.sort_col = None;
        self.dirty_edits.clear();
        self.deleted_rows.clear();
        self.inserted_rows.clear();
        self.editing = None;
        self.anchor = None;
        self.active = None;
        self.extra_cells.clear();
        self.has_more = has_more;
        self.loading_more = false;
        cx.emit(GridEvent::DirtyChanged(0));
        cx.notify();
    }

    pub fn append_rows(&mut self, more: QueryResult, has_more: bool, cx: &mut Context<Self>) {
        let start = self.result.rows.len();
        let added = more.rows.len();
        self.result.rows.extend(more.rows);
        self.row_order.extend(start..(start + added));
        self.has_more = has_more;
        self.loading_more = false;
        cx.notify();
    }

    pub fn pending_change_count(&self) -> usize {
        self.dirty_edits.len() + self.deleted_rows.len() + self.inserted_rows.len()
    }

    pub fn insert_blank_row(&mut self, cx: &mut Context<Self>) {
        if !self.editable || self.result.columns.is_empty() {
            return;
        }
        let blank = vec![CellValue::Null; self.result.columns.len()];
        self.inserted_rows.push(blank);
        let vis_r = self.row_order.len() + self.inserted_rows.len() - 1;
        self.anchor = Some(CellCoord { row: vis_r, col: 0 });
        self.active = Some(CellCoord { row: vis_r, col: 0 });
        self.extra_cells.clear();
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        cx.notify();
    }

    pub fn toggle_delete_selected_rows(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let rows = self.selected_rows();
        if rows.is_empty() {
            return;
        }
        let existing_len = self.row_order.len();
        let mut new_row_removals = Vec::new();
        for vr in rows {
            if vr < existing_len {
                let real = self.row_order[vr];
                if !self.deleted_rows.remove(&real) {
                    self.deleted_rows.insert(real);
                }
            } else {
                new_row_removals.push(vr - existing_len);
            }
        }
        new_row_removals.sort_unstable_by(|a, b| b.cmp(a));
        for idx in new_row_removals {
            if idx < self.inserted_rows.len() {
                self.inserted_rows.remove(idx);
            }
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        cx.notify();
    }

    pub fn revert_all(&mut self, cx: &mut Context<Self>) {
        self.dirty_edits.clear();
        self.deleted_rows.clear();
        self.inserted_rows.clear();
        self.editing = None;
        cx.emit(GridEvent::DirtyChanged(0));
        cx.notify();
    }

    pub fn set_selected_cells_null(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let existing_len = self.row_order.len();
        let cells = self.all_selected_cells();
        for c in cells {
            if c.row < existing_len {
                let real = self.row_order[c.row];
                self.dirty_edits.insert((real, c.col), CellValue::Null);
            } else if let Some(row) = self.inserted_rows.get_mut(c.row - existing_len) {
                if let Some(slot) = row.get_mut(c.col) {
                    *slot = CellValue::Null;
                }
            }
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        cx.notify();
    }

    pub fn build_dml_statements(
        &self,
        engine: EngineKind,
        schema: &str,
        table: &str,
        pk_cols: &[String],
    ) -> Result<Vec<String>, String> {
        let target = if schema.is_empty() || schema == "main" {
            engine.quote_ident(table)
        } else {
            format!("{}.{}", engine.quote_ident(schema), engine.quote_ident(table))
        };
        let mut stmts = Vec::new();

        // Helper to build WHERE clause targeting one real row
        let where_for_row = |real_row: usize| -> Result<String, String> {
            let orig = self.result.rows.get(real_row).ok_or_else(|| "Row out of range".to_string())?;
            if !pk_cols.is_empty() {
                let mut parts = Vec::new();
                for pk in pk_cols {
                    if let Some(ci) = self.result.columns.iter().position(|c| &c.name == pk) {
                        let v = &orig[ci];
                        if matches!(v, CellValue::Null) {
                            parts.push(format!("{} IS NULL", engine.quote_ident(pk)));
                        } else {
                            parts.push(format!("{} = {}", engine.quote_ident(pk), v.to_sql_literal()));
                        }
                    }
                }
                if !parts.is_empty() {
                    return Ok(parts.join(" AND "));
                }
            }
            // Fallback: match all original column values
            let mut parts = Vec::new();
            for (ci, col) in self.result.columns.iter().enumerate() {
                let v = &orig[ci];
                if matches!(v, CellValue::Null) {
                    parts.push(format!("{} IS NULL", engine.quote_ident(&col.name)));
                } else {
                    parts.push(format!("{} = {}", engine.quote_ident(&col.name), v.to_sql_literal()));
                }
            }
            Ok(parts.join(" AND "))
        };

        // 1. Deletes
        for &real_row in &self.deleted_rows {
            let wh = where_for_row(real_row)?;
            stmts.push(format!("DELETE FROM {target} WHERE {wh}"));
        }

        // 2. Updates (grouped per row, skipping deleted rows)
        let mut by_row: BTreeMap<usize, Vec<(usize, &CellValue)>> = BTreeMap::new();
        for (&(r, c), val) in &self.dirty_edits {
            if !self.deleted_rows.contains(&r) {
                by_row.entry(r).or_default().push((c, val));
            }
        }
        for (real_row, changes) in by_row {
            let sets: Vec<String> = changes
                .into_iter()
                .filter_map(|(c, v)| {
                    self.result.columns.get(c).map(|col| format!("{} = {}", engine.quote_ident(&col.name), v.to_sql_literal()))
                })
                .collect();
            if !sets.is_empty() {
                let wh = where_for_row(real_row)?;
                stmts.push(format!("UPDATE {target} SET {} WHERE {wh}", sets.join(", ")));
            }
        }

        // 3. Inserts (omit NULL autoincrement PK columns cleanly if all explicit non-null provided)
        for row in &self.inserted_rows {
            let mut cols = Vec::new();
            let mut vals = Vec::new();
            for (ci, col) in self.result.columns.iter().enumerate() {
                let v = row.get(ci).unwrap_or(&CellValue::Null);
                if pk_cols.contains(&col.name) && matches!(v, CellValue::Null) {
                    continue;
                }
                cols.push(engine.quote_ident(&col.name));
                vals.push(v.to_sql_literal());
            }
            if cols.is_empty() {
                stmts.push(format!("INSERT INTO {target} DEFAULT VALUES"));
            } else {
                stmts.push(format!("INSERT INTO {target} ({}) VALUES ({})", cols.join(", "), vals.join(", ")));
            }
        }
        Ok(stmts)
    }

    pub fn effective_cell(&self, vis_row: usize, col: usize) -> CellValue {
        let existing_len = self.row_order.len();
        if vis_row < existing_len {
            let real = self.row_order[vis_row];
            if let Some(edited) = self.dirty_edits.get(&(real, col)) {
                return edited.clone();
            }
            return self
                .result
                .rows
                .get(real)
                .and_then(|r| r.get(col))
                .cloned()
                .unwrap_or(CellValue::Null);
        }
        self.inserted_rows
            .get(vis_row - existing_len)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or(CellValue::Null)
    }

    fn total_rows(&self) -> usize {
        self.row_order.len() + self.inserted_rows.len()
    }

    fn selection_rect(&self) -> Option<(usize, usize, usize, usize)> {
        let a = self.anchor?;
        let b = self.active.unwrap_or(a);
        Some((a.row.min(b.row), a.row.max(b.row), a.col.min(b.col), a.col.max(b.col)))
    }

    fn is_cell_selected(&self, r: usize, c: usize) -> bool {
        if self.extra_cells.contains(&CellCoord { row: r, col: c }) {
            return true;
        }
        if let Some((r0, r1, c0, c1)) = self.selection_rect() {
            r >= r0 && r <= r1 && c >= c0 && c <= c1
        } else {
            false
        }
    }

    fn all_selected_cells(&self) -> Vec<CellCoord> {
        let mut set = self.extra_cells.clone();
        if let Some((r0, r1, c0, c1)) = self.selection_rect() {
            for r in r0..=r1 {
                for c in c0..=c1 {
                    set.insert(CellCoord { row: r, col: c });
                }
            }
        }
        set.into_iter().collect()
    }

    pub fn selected_rows(&self) -> Vec<usize> {
        let mut rows = BTreeSet::new();
        for c in self.all_selected_cells() {
            rows.insert(c.row);
        }
        rows.into_iter().collect()
    }

    pub fn copy_selection_tsv(&self) -> String {
        if let Some((r0, r1, c0, c1)) = self.selection_rect() {
            let mut out = Vec::new();
            for r in r0..=r1 {
                let mut cols = Vec::new();
                for c in c0..=c1 {
                    cols.push(self.effective_cell(r, c).display());
                }
                out.push(cols.join("\t"));
            }
            return out.join("\n");
        }
        self.result.to_delimited('\t')
    }

    fn emit_selection(&self, cx: &mut Context<Self>) {
        let Some(act) = self.active else { return };
        let col_name = self.result.columns.get(act.col).map(|c| c.name.clone()).unwrap_or_default();
        let val = self.effective_cell(act.row, act.col).display();
        let mut map = serde_json::Map::new();
        for (ci, col) in self.result.columns.iter().enumerate() {
            map.insert(col.name.clone(), self.effective_cell(act.row, ci).to_json());
        }
        let row_json = serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default();
        let label = if let Some((r0, r1, c0, c1)) = self.selection_rect() {
            let rows = r1 - r0 + 1;
            let cols = c1 - c0 + 1;
            if rows == 1 && cols == 1 && self.extra_cells.is_empty() {
                format!("R{} · C{} ({col_name})", act.row + 1, act.col + 1)
            } else {
                format!("{rows}×{cols} ({} cells)", rows * cols + self.extra_cells.len())
            }
        } else {
            "No cell".into()
        };
        cx.emit(GridEvent::SelectionChanged { label, column: col_name, value: val, row_json });
    }

    fn start_edit(&mut self, vis_r: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || col >= self.result.columns.len() || vis_r >= self.total_rows() {
            return;
        }
        let cur = self.effective_cell(vis_r, col);
        let init = if matches!(cur, CellValue::Null) { String::new() } else { cur.display() };
        let is_ins = vis_r >= self.row_order.len();
        self.editing = Some((vis_r, col, is_ins));
        self.edit_input.update(cx, |inp, cx| {
            inp.set_value(init, window, cx);
            inp.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_edit(&mut self, move_next: bool, cx: &mut Context<Self>) {
        let Some((vr, c, is_ins)) = self.editing.take() else { return };
        let raw = self.edit_input.read(cx).value().to_string();
        let treat_null = raw.trim().eq_ignore_ascii_case("NULL");
        if is_ins {
            let idx = vr - self.row_order.len();
            if let Some(row) = self.inserted_rows.get_mut(idx) {
                let prev = row.get(c).cloned().unwrap_or(CellValue::Null);
                if let Some(slot) = row.get_mut(c) {
                    *slot = CellValue::parse_edited(&raw, treat_null, &prev);
                }
            }
        } else {
            let real = self.row_order[vr];
            let orig = self.result.rows.get(real).and_then(|r| r.get(c)).cloned().unwrap_or(CellValue::Null);
            let parsed = CellValue::parse_edited(&raw, treat_null, &orig);
            if parsed == orig {
                self.dirty_edits.remove(&(real, c));
            } else {
                self.dirty_edits.insert((real, c), parsed);
            }
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        if move_next && c + 1 < self.result.columns.len() {
            self.anchor = Some(CellCoord { row: vr, col: c + 1 });
            self.active = Some(CellCoord { row: vr, col: c + 1 });
        }
        self.emit_selection(cx);
        cx.notify();
    }

    fn toggle_sort(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        let asc = match self.sort_col {
            Some((c, true)) if c == col_ix => false,
            Some((c, false)) if c == col_ix => {
                self.sort_col = None;
                self.row_order = (0..self.result.rows.len()).collect();
                cx.notify();
                return;
            }
            _ => true,
        };
        self.sort_col = Some((col_ix, asc));
        let rows = &self.result.rows;
        self.row_order.sort_by(|&a, &b| {
            let va = rows.get(a).and_then(|r| r.get(col_ix)).map(CellValue::display).unwrap_or_default();
            let vb = rows.get(b).and_then(|r| r.get(col_ix)).map(CellValue::display).unwrap_or_default();
            let ord = match (va.parse::<f64>(), vb.parse::<f64>()) {
                (Ok(na), Ok(nb)) => na.partial_cmp(&nb).unwrap_or(std::cmp::Ordering::Equal),
                _ => va.cmp(&vb),
            };
            if asc { ord } else { ord.reverse() }
        });
        cx.notify();
    }

    fn check_scroll_to_load(&mut self, cx: &mut Context<Self>) {
        if !self.has_more || self.loading_more {
            return;
        }
        let max_off = self.scroll_handle.max_offset().y;
        let cur_off = -self.scroll_handle.offset().y;
        if max_off > px(0.) && cur_off >= max_off - px(90.) {
            self.loading_more = true;
            cx.emit(GridEvent::LoadMore);
        }
    }
}

impl EventEmitter<GridEvent> for DataGridView {}
impl Focusable for DataGridView {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}

impl Render for DataGridView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.check_scroll_to_load(cx);

        let body_bg = cx.theme().tab_active;
        let head_bg = cx.theme().tab_bar;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let row_line = border.opacity(0.18);
        let sel_bg = cx.theme().selection;
        let ring = cx.theme().ring;
        let mono = cx.theme().mono_font_family.clone();
        let existing_len = self.row_order.len();
        let total = self.total_rows();
        let col_count = self.result.columns.len();

        let col_is_num: Vec<bool> = self
            .result
            .columns
            .iter()
            .enumerate()
            .map(|(ci, col)| {
                let dt = col.data_type.to_ascii_lowercase();
                if dt.contains("int") || dt.contains("real") || dt.contains("float") || dt.contains("double") || dt.contains("num") || dt.contains("dec") {
                    return true;
                }
                self.result
                    .rows
                    .iter()
                    .find_map(|r| r.get(ci))
                    .is_some_and(|v| matches!(v, CellValue::Int(_) | CellValue::Float(_)))
            })
            .collect();

        let header = h_flex()
            .h(px(HEADER_H))
            .flex_none()
            .bg(head_bg)
            .border_b_1()
            .border_color(border.opacity(0.45))
            .child(
                div()
                    .id("dg-corner-sel")
                    .w(px(ROW_NUM_W))
                    .h_full()
                    .flex_none()
                    .border_r_1()
                    .border_color(row_line)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(muted)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if total > 0 && col_count > 0 {
                            this.anchor = Some(CellCoord { row: 0, col: 0 });
                            this.active = Some(CellCoord { row: total - 1, col: col_count - 1 });
                            this.extra_cells.clear();
                            this.emit_selection(cx);
                            cx.notify();
                        }
                    }))
                    .child("#"),
            )
            .children(self.result.columns.iter().enumerate().map(|(ci, col)| {
                let w = self.col_widths.get(ci).copied().unwrap_or(138.0);
                let is_num = col_is_num.get(ci).copied().unwrap_or(false);
                let sort_icon = match self.sort_col {
                    Some((sc, true)) if sc == ci => Some(LucideIcon::ChevronUp),
                    Some((sc, false)) if sc == ci => Some(LucideIcon::ChevronDown),
                    _ => None,
                };
                let dtype = col.data_type.to_ascii_lowercase();
                let show_type = !dtype.is_empty() && dtype != "value";
                h_flex()
                    .id(SharedString::from(format!("dg-th-{ci}")))
                    .w(px(w))
                    .h_full()
                    .flex_none()
                    .px_2p5()
                    .gap_1p5()
                    .border_r_1()
                    .border_color(row_line)
                    .items_center()
                    .when(is_num, |e| e.justify_end())
                    .when(!is_num, |e| e.justify_between())
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().muted.opacity(0.45)))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.modifiers().shift {
                            if total > 0 {
                                this.anchor = Some(CellCoord { row: 0, col: ci });
                                this.active = Some(CellCoord { row: total - 1, col: ci });
                                this.emit_selection(cx);
                                cx.notify();
                            }
                        } else {
                            this.toggle_sort(ci, cx);
                        }
                    }))
                    .child(
                        h_flex().gap_1().items_center().min_w_0()
                            .when(col.primary_key, |el| el.child(Icon::new(LucideIcon::KeyRound).small().text_color(Hsla::from(rgba(0xfbbf24ff)))))
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(col.name.clone())),
                    )
                    .when(show_type || sort_icon.is_some(), |hdr| {
                        hdr.child(
                            h_flex().gap_1().items_center().flex_none()
                                .when(show_type, |el| el.child(div().text_xs().font_family(mono.clone()).text_color(muted.opacity(0.75)).child(dtype)))
                                .when_some(sort_icon, |el, ic| el.child(Icon::new(ic).small().text_color(fg))),
                        )
                    })
            }));

        let rows_el = (0..total).map(|vr| {
            let is_ins = vr >= existing_len;
            let is_del = !is_ins && self.deleted_rows.contains(&self.row_order[vr]);
            let row_bg = if is_del {
                cx.theme().danger.opacity(0.14)
            } else if is_ins {
                cx.theme().success.opacity(0.12)
            } else if vr % 2 == 1 {
                cx.theme().elevated_row()
            } else {
                body_bg
            };

            h_flex()
                .h(px(ROW_H))
                .flex_none()
                .bg(row_bg)
                .border_b_1()
                .border_color(row_line)
                .child(
                    div()
                        .id(SharedString::from(format!("dg-rn-{vr}")))
                        .w(px(ROW_NUM_W))
                        .h_full()
                        .flex_none()
                        .px_1p5()
                        .border_r_1()
                        .border_color(row_line)
                        .flex()
                        .items_center()
                        .justify_end()
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(if is_del { cx.theme().danger } else if is_ins { cx.theme().success } else { muted })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            if col_count == 0 { return; }
                            if ev.modifiers().shift {
                                let ar = this.anchor.map(|a| a.row).unwrap_or(vr);
                                this.anchor = Some(CellCoord { row: ar, col: 0 });
                                this.active = Some(CellCoord { row: vr, col: col_count - 1 });
                            } else {
                                this.anchor = Some(CellCoord { row: vr, col: 0 });
                                this.active = Some(CellCoord { row: vr, col: col_count - 1 });
                                this.extra_cells.clear();
                            }
                            this.emit_selection(cx);
                            cx.notify();
                        }))
                        .child(if is_ins { "+".to_string() } else if is_del { "×".to_string() } else { (vr + 1).to_string() }),
                )
                .children((0..col_count).map(|ci| {
                    let w = self.col_widths.get(ci).copied().unwrap_or(150.0);
                    let selected = self.is_cell_selected(vr, ci);
                    let is_active = self.active == Some(CellCoord { row: vr, col: ci });
                    let is_editing = self.editing.is_some_and(|(er, ec, _)| er == vr && ec == ci);
                    let is_dirty = !is_ins && self.dirty_edits.contains_key(&(self.row_order[vr], ci));
                    let val = self.effective_cell(vr, ci);

                    let cell_content: AnyElement = if is_editing {
                        div()
                            .size_full()
                            .px_1()
                            .flex()
                            .items_center()
                            .bg(cx.theme().background)
                            .child(Input::new(&self.edit_input).appearance(false).focus_bordered(false).xsmall())
                            .into_any_element()
                    } else {
                        let (txt, tcol, pill) = match &val {
                            CellValue::Null => ("NULL".to_string(), muted.opacity(0.65), None),
                            CellValue::Bool(b) => (b.to_string(), if *b { cx.theme().success } else { cx.theme().danger }, None),
                            CellValue::Int(i) => (i.to_string(), Hsla::from(rgba(0xffb596ff)), None),
                            CellValue::Float(f) => (format!("{f}"), Hsla::from(rgba(0xffb596ff)), None),
                            CellValue::Json(v) => (v.to_string(), Hsla::from(rgba(0x60a5faff)), None),
                            CellValue::Bytes(_) => (val.display(), Hsla::from(rgba(0xfbbf24ff)), None),
                            CellValue::Text(s) => match s.as_str() {
                                "paid" | "active" | "ok" | "completed" => (s.clone(), cx.theme().success, Some(cx.theme().success.opacity(0.14))),
                                "shipped" | "enterprise" | "admin" => (s.clone(), Hsla::from(rgba(0x60a5faff)), Some(Hsla::from(rgba(0x2563eb2a)))),
                                "pending" | "pro" | "trial" => (s.clone(), cx.theme().warning, Some(cx.theme().warning.opacity(0.14))),
                                "refunded" | "cancelled" | "failed" | "error" => (s.clone(), cx.theme().danger, Some(cx.theme().danger.opacity(0.14))),
                                _ => (s.clone(), fg, None),
                            },
                        };
                        let numeric = matches!(val, CellValue::Int(_) | CellValue::Float(_));
                        h_flex()
                            .size_full()
                            .px_2p5()
                            .items_center()
                            .when(numeric, |e| e.justify_end())
                            .when_some(pill, |e, pbg| {
                                e.child(div().px_1p5().py_0p5().rounded_sm().bg(pbg).text_xs().font_weight(FontWeight::MEDIUM).text_color(tcol).child(txt.clone()))
                            })
                            .when(pill.is_none(), |e| {
                                e.child(div().text_xs().when(numeric || matches!(val, CellValue::Json(_) | CellValue::Null), |d| d.font_family(mono.clone())).text_color(tcol).truncate().child(txt))
                            })
                            .into_any_element()
                    };

                    div()
                        .id(SharedString::from(format!("dg-c-{vr}-{ci}")))
                        .relative()
                        .w(px(w))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(row_line)
                        .overflow_hidden()
                        .when(selected, |e| e.bg(sel_bg))
                        .when(is_dirty && !selected, |e| e.bg(cx.theme().warning.opacity(0.16)))
                        .when(is_active, |e| e.border_1().border_color(ring))
                        .when(is_dirty, |e| e.child(div().absolute().top(px(2.)).right(px(2.)).size(px(5.)).rounded_full().bg(cx.theme().warning)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            if ev.click_count >= 2 && this.editable {
                                this.start_edit(vr, ci, window, cx);
                                return;
                            }
                            if this.editing.is_some() {
                                this.commit_edit(false, cx);
                            }
                            let coord = CellCoord { row: vr, col: ci };
                            if ev.modifiers.platform || ev.modifiers.control {
                                if !this.extra_cells.remove(&coord) {
                                    this.extra_cells.insert(coord);
                                }
                                this.active = Some(coord);
                            } else if ev.modifiers.shift {
                                if this.anchor.is_none() {
                                    this.anchor = Some(coord);
                                }
                                this.active = Some(coord);
                            } else {
                                this.anchor = Some(coord);
                                this.active = Some(coord);
                                this.extra_cells.clear();
                                this.dragging = true;
                            }
                            this.emit_selection(cx);
                            cx.notify();
                        }))
                        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                            if this.dragging && ev.pressed_button == Some(MouseButton::Left) {
                                let coord = CellCoord { row: vr, col: ci };
                                if this.active != Some(coord) {
                                    this.active = Some(coord);
                                    this.emit_selection(cx);
                                    cx.notify();
                                }
                            } else if this.dragging {
                                this.dragging = false;
                            }
                        }))
                        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| {
                            this.dragging = false;
                        }))
                        .child(cell_content)
                }))
        });

        div()
            .id("dg-root")
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = ev.keystroke.key.as_str();
                if this.editing.is_some() {
                    match k {
                        "escape" => { this.editing = None; cx.notify(); cx.stop_propagation(); }
                        "tab" => { this.commit_edit(true, cx); cx.stop_propagation(); }
                        _ => {}
                    }
                    return;
                }
                if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control) && k == "c" {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.copy_selection_tsv()));
                    cx.stop_propagation();
                    return;
                }
                if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control) && k == "a" {
                    let tot = this.total_rows();
                    let cc = this.result.columns.len();
                    if tot > 0 && cc > 0 {
                        this.anchor = Some(CellCoord { row: 0, col: 0 });
                        this.active = Some(CellCoord { row: tot - 1, col: cc - 1 });
                        this.extra_cells.clear();
                        this.emit_selection(cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                if (ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control) && k == "s" {
                    cx.emit(GridEvent::RequestSave);
                    cx.stop_propagation();
                    return;
                }
                let tot = this.total_rows();
                let cc = this.result.columns.len();
                if tot == 0 || cc == 0 { return; }
                let cur = this.active.unwrap_or(CellCoord { row: 0, col: 0 });
                let shift = ev.keystroke.modifiers.shift;
                match k {
                    "up" => {
                        let next = CellCoord { row: cur.row.saturating_sub(1), col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "down" => {
                        let next = CellCoord { row: (cur.row + 1).min(tot - 1), col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        if next.row + 2 >= tot && this.has_more && !this.loading_more {
                            this.loading_more = true;
                            cx.emit(GridEvent::LoadMore);
                        }
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "left" => {
                        let next = CellCoord { row: cur.row, col: cur.col.saturating_sub(1) };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "right" | "tab" => {
                        let next = CellCoord { row: cur.row, col: (cur.col + 1).min(cc - 1) };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "enter" | "f2" if this.editable => {
                        this.start_edit(cur.row, cur.col, window, cx);
                        cx.stop_propagation();
                    }
                    "backspace" | "delete" if this.editable => {
                        this.set_selected_cells_null(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("dg-scroll")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&self.scroll_handle)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        this.check_scroll_to_load(cx);
                    }))
                    .child(
                        v_flex()
                            .min_w_full()
                            .child(header)
                            .children(rows_el)
                            .when(self.has_more, |el| {
                                el.child(
                                    h_flex()
                                        .id("dg-load-more")
                                        .h(px(34.))
                                        .px_4()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(muted)
                                        .hover(|s| s.text_color(fg).bg(cx.theme().muted.opacity(0.3)))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this.loading_more {
                                                this.loading_more = true;
                                                cx.emit(GridEvent::LoadMore);
                                            }
                                        }))
                                        .child(if self.loading_more { "Loading next rows..." } else { "Scroll or click to load more rows..." }),
                                )
                            }),
                    ),
            )
    }
}

trait GridRowTintExt {
    fn elevated_row(&self) -> Hsla;
}

impl GridRowTintExt for gpui_kit::component::Theme {
    fn elevated_row(&self) -> Hsla {
        self.muted.opacity(0.18)
    }
}
