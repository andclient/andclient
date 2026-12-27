//! High-performance virtualized spreadsheet CRUD data grid:
//! - True O(visible rows) viewport windowing — renders ~30 rows even over millions of rows
//! - Bounded row window (`MAX_CACHED_ROWS = 2_000`) to keep RAM flat under 200 MB
//! - True bidirectional scrolling (explicit `total_w`, `Shift+Wheel` horizontal pan, visible scrollbar cues)
//! - Scripted server-side sorting (emits `SortChanged` so the DB executes `ORDER BY`, never local sort!)
//! - Real multi-cell editing (type/Enter/F2 edits ALL selected cells, Cmd+D fill down, Cmd+V TSV paste,
//!   Cmd+Z undo, Backspace/Delete -> NULL, Shift+Space full row, Ctrl+Space full column)
//! - Rich datatype badges including Spatial/Geometry/Geofence (WKT/GeoJSON/SRID/bbox), UUID, Decimal,
//!   Temporal, Network, JSON, and Bytes.

use andclient_core::{CellValue, EngineKind, QueryResult};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const ROW_NUM_W: f32 = 54.0;
const HEADER_H: f32 = 30.0;
const ROW_H: f32 = 27.0;
pub const MAX_CACHED_ROWS: usize = 2_000;

#[derive(Clone, Debug)]
pub enum GridEvent {
    SelectionChanged {
        label: String,
        column: String,
        value: String,
        row_json: String,
    },
    SortChanged {
        column: String,
        asc: Option<bool>, // Some(true)=ASC, Some(false)=DESC, None=clear
    },
    LoadMore,
    DirtyChanged(usize),
    RequestSave,
    StatusMessage(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellCoord {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
enum UndoAction {
    Cells(Vec<((usize, usize), Option<CellValue>)>), // (real_row, col) -> prev dirty value (None = clean)
}

pub struct DataGridView {
    focus_handle: FocusHandle,
    pub result: QueryResult,
    pub col_widths: Vec<f32>,
    pub sort_col: Option<(String, bool)>,
    pub total_estimate: Option<u64>,
    pub page_offset: usize,
    // Selection state
    anchor: Option<CellCoord>,
    active: Option<CellCoord>,
    extra_cells: BTreeSet<CellCoord>,
    dragging: bool,
    // Editing & staged CRUD state
    pub editable: bool,
    dirty_edits: BTreeMap<(usize, usize), CellValue>,
    deleted_rows: BTreeSet<usize>,
    inserted_rows: Vec<Vec<CellValue>>,
    undo_stack: Vec<UndoAction>,
    editing_cells: Vec<CellCoord>, // non-empty when editing 1 or many cells!
    edit_input: Entity<InputState>,
    // Virtual scrolling state
    scroll_handle: ScrollHandle,
    vp_size: Rc<Cell<(f32, f32)>>,
    pub has_more: bool,
    pub loading_more: bool,
    _subs: Vec<Subscription>,
}

impl DataGridView {
    pub fn new(
        result: QueryResult,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let edit_input = cx.new(|cx| InputState::new(window, cx).placeholder("value, WKT, or NULL"));
        let col_widths = Self::compute_widths(&result);
        let sub = cx.subscribe_in(&edit_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.commit_edit(false, cx);
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            result,
            col_widths,
            sort_col: None,
            total_estimate: None,
            page_offset: 0,
            anchor: None,
            active: None,
            extra_cells: BTreeSet::new(),
            dragging: false,
            editable,
            dirty_edits: BTreeMap::new(),
            deleted_rows: BTreeSet::new(),
            inserted_rows: Vec::new(),
            undo_stack: Vec::new(),
            editing_cells: Vec::new(),
            edit_input,
            scroll_handle: ScrollHandle::new(),
            vp_size: Rc::new(Cell::new((900.0, 520.0))),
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
                let dt = c.data_type.to_ascii_lowercase();
                if dt.contains("geom") || dt.contains("point") || dt.contains("poly") || n.contains("geom") || n.contains("fence") || n.contains("loc") {
                    215.0
                } else if n == "id" || n.ends_with("_id") {
                    76.0
                } else if n == "currency" || dt == "bool" || dt == "boolean" {
                    82.0
                } else if n == "status" {
                    108.0
                } else if n.contains("cents") || n.contains("amount") || n.contains("total") || n.contains("count") {
                    112.0
                } else if n == "order_number" {
                    124.0
                } else if dt.contains("uuid") || n.contains("uuid") {
                    235.0
                } else if dt.contains("json") || n.contains("json") || n.contains("meta") {
                    230.0
                } else if dt.contains("date") || dt.contains("time") || n.contains("created") || n.contains("updated") || n.contains("email") {
                    182.0
                } else {
                    148.0
                }
            })
            .collect()
    }

    pub fn set_result(&mut self, result: QueryResult, has_more: bool, page_offset: usize, cx: &mut Context<Self>) {
        self.col_widths = Self::compute_widths(&result);
        self.result = result;
        self.page_offset = page_offset;
        self.dirty_edits.clear();
        self.deleted_rows.clear();
        self.inserted_rows.clear();
        self.undo_stack.clear();
        self.editing_cells.clear();
        self.anchor = None;
        self.active = None;
        self.extra_cells.clear();
        self.has_more = has_more;
        self.loading_more = false;
        self.scroll_handle.set_offset(point(px(0.), px(0.)));
        cx.emit(GridEvent::DirtyChanged(0));
        cx.notify();
    }

    /// Appends rows while enforcing `MAX_CACHED_ROWS` so scrolling huge tables keeps RAM flat.
    pub fn append_rows(&mut self, more: QueryResult, has_more: bool, cx: &mut Context<Self>) {
        let added = more.rows.len();
        self.result.rows.extend(more.rows);
        if self.result.rows.len() > MAX_CACHED_ROWS && self.dirty_edits.is_empty() && self.deleted_rows.is_empty() {
            let overflow = self.result.rows.len() - MAX_CACHED_ROWS;
            self.result.rows.drain(0..overflow);
            self.page_offset += overflow;
            // Keep scroll position roughly consistent after sliding window eviction
            let off = self.scroll_handle.offset();
            let shift = (overflow as f32) * ROW_H;
            self.scroll_handle.set_offset(point(off.x, (off.y + px(shift)).min(px(0.))));
        }
        self.has_more = has_more && added > 0;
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
        let vis_r = self.result.rows.len() + self.inserted_rows.len() - 1;
        self.anchor = Some(CellCoord { row: vis_r, col: 0 });
        self.active = Some(CellCoord { row: vis_r, col: 0 });
        self.extra_cells.clear();
        self.ensure_row_visible(vis_r);
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        self.emit_selection(cx);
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
        let existing_len = self.result.rows.len();
        let mut new_row_removals = Vec::new();
        for vr in rows {
            if vr < existing_len {
                if !self.deleted_rows.remove(&vr) {
                    self.deleted_rows.insert(vr);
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
        self.undo_stack.clear();
        self.editing_cells.clear();
        cx.emit(GridEvent::DirtyChanged(0));
        cx.notify();
    }

    fn apply_batch_value(&mut self, cells: &[CellCoord], raw: &str, force_null: bool, cx: &mut Context<Self>) {
        if !self.editable || cells.is_empty() {
            return;
        }
        let existing_len = self.result.rows.len();
        let mut undo_items = Vec::new();
        for &c in cells {
            if c.row < existing_len {
                let prev_dirty = self.dirty_edits.get(&(c.row, c.col)).cloned();
                let orig = self.result.rows.get(c.row).and_then(|r| r.get(c.col)).cloned().unwrap_or(CellValue::Null);
                let parsed = CellValue::parse_edited(raw, force_null, &orig);
                undo_items.push(((c.row, c.col), prev_dirty));
                if parsed == orig {
                    self.dirty_edits.remove(&(c.row, c.col));
                } else {
                    self.dirty_edits.insert((c.row, c.col), parsed);
                }
            } else if let Some(row) = self.inserted_rows.get_mut(c.row - existing_len) {
                let prev = row.get(c.col).cloned().unwrap_or(CellValue::Null);
                if let Some(slot) = row.get_mut(c.col) {
                    *slot = CellValue::parse_edited(raw, force_null, &prev);
                }
            }
        }
        if !undo_items.is_empty() {
            self.undo_stack.push(UndoAction::Cells(undo_items));
            if self.undo_stack.len() > 80 {
                self.undo_stack.remove(0);
            }
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        self.emit_selection(cx);
        cx.notify();
    }

    pub fn set_selected_cells_null(&mut self, cx: &mut Context<Self>) {
        let cells = self.all_selected_cells();
        self.apply_batch_value(&cells, "", true, cx);
    }

    pub fn fill_down(&mut self, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        let Some((r0, r1, c0, c1)) = self.selection_rect() else { return };
        if r1 <= r0 {
            return;
        }
        let existing_len = self.result.rows.len();
        let mut undo_items = Vec::new();
        for c in c0..=c1 {
            let src = self.effective_cell(r0, c);
            for r in (r0 + 1)..=r1 {
                if r < existing_len {
                    undo_items.push(((r, c), self.dirty_edits.get(&(r, c)).cloned()));
                    let orig = self.result.rows.get(r).and_then(|row| row.get(c)).cloned().unwrap_or(CellValue::Null);
                    if src == orig {
                        self.dirty_edits.remove(&(r, c));
                    } else {
                        self.dirty_edits.insert((r, c), src.clone());
                    }
                } else if let Some(row) = self.inserted_rows.get_mut(r - existing_len) {
                    if let Some(slot) = row.get_mut(c) {
                        *slot = src.clone();
                    }
                }
            }
        }
        if !undo_items.is_empty() {
            self.undo_stack.push(UndoAction::Cells(undo_items));
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        cx.emit(GridEvent::StatusMessage(format!("Filled down across {} row(s)", r1 - r0 + 1)));
        cx.notify();
    }

    pub fn paste_tsv(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.editable || text.is_empty() {
            return;
        }
        let start = self.active.unwrap_or(CellCoord { row: 0, col: 0 });
        let lines: Vec<&str> = text.lines().collect();
        let existing_len = self.result.rows.len();
        let col_count = self.result.columns.len();
        let mut undo_items = Vec::new();
        let mut count = 0usize;
        for (dr, line) in lines.iter().enumerate() {
            let vr = start.row + dr;
            if vr >= self.total_rows() {
                break;
            }
            for (dc, raw) in line.split('\t').enumerate() {
                let vc = start.col + dc;
                if vc >= col_count {
                    break;
                }
                let force_null = raw.eq_ignore_ascii_case("NULL");
                if vr < existing_len {
                    undo_items.push(((vr, vc), self.dirty_edits.get(&(vr, vc)).cloned()));
                    let orig = self.result.rows.get(vr).and_then(|r| r.get(vc)).cloned().unwrap_or(CellValue::Null);
                    let parsed = CellValue::parse_edited(raw, force_null, &orig);
                    if parsed == orig {
                        self.dirty_edits.remove(&(vr, vc));
                    } else {
                        self.dirty_edits.insert((vr, vc), parsed);
                    }
                    count += 1;
                } else if let Some(row) = self.inserted_rows.get_mut(vr - existing_len) {
                    let prev = row.get(vc).cloned().unwrap_or(CellValue::Null);
                    if let Some(slot) = row.get_mut(vc) {
                        *slot = CellValue::parse_edited(raw, force_null, &prev);
                        count += 1;
                    }
                }
            }
        }
        if !undo_items.is_empty() {
            self.undo_stack.push(UndoAction::Cells(undo_items));
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        cx.emit(GridEvent::StatusMessage(format!("Pasted {count} cell(s)")));
        cx.notify();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.undo_stack.pop() else { return };
        match action {
            UndoAction::Cells(items) => {
                for ((r, c), prev) in items.into_iter().rev() {
                    if let Some(val) = prev {
                        self.dirty_edits.insert((r, c), val);
                    } else {
                        self.dirty_edits.remove(&(r, c));
                    }
                }
            }
        }
        cx.emit(GridEvent::DirtyChanged(self.pending_change_count()));
        self.emit_selection(cx);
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

        for &real_row in &self.deleted_rows {
            stmts.push(format!("DELETE FROM {target} WHERE {}", where_for_row(real_row)?));
        }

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
                stmts.push(format!("UPDATE {target} SET {} WHERE {}", sets.join(", "), where_for_row(real_row)?));
            }
        }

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
        let existing_len = self.result.rows.len();
        if vis_row < existing_len {
            if let Some(edited) = self.dirty_edits.get(&(vis_row, col)) {
                return edited.clone();
            }
            return self.result.rows.get(vis_row).and_then(|r| r.get(col)).cloned().unwrap_or(CellValue::Null);
        }
        self.inserted_rows.get(vis_row - existing_len).and_then(|r| r.get(col)).cloned().unwrap_or(CellValue::Null)
    }

    fn total_rows(&self) -> usize {
        self.result.rows.len() + self.inserted_rows.len()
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
        if set.is_empty() {
            if let Some(act) = self.active {
                set.insert(act);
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
        let cell = self.effective_cell(act.row, act.col);
        let val = match &cell {
            CellValue::Geometry { wkt, srid, geojson, bbox, .. } => {
                let gj = geojson.as_ref().and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or_default();
                let bb = bbox.map(|b| format!("\n// BBox: [{:.5}, {:.5}, {:.5}, {:.5}]", b[0], b[1], b[2], b[3])).unwrap_or_default();
                format!("// Spatial Geometry (SRID {:?})\n{wkt}{bb}\n\n// GeoJSON\n{gj}", srid)
            }
            _ => cell.display(),
        };
        let mut map = serde_json::Map::new();
        for (ci, col) in self.result.columns.iter().enumerate() {
            map.insert(col.name.clone(), self.effective_cell(act.row, ci).to_json());
        }
        let row_json = serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default();
        let sel_count = self.all_selected_cells().len();
        let label = if sel_count > 1 {
            if let Some((r0, r1, c0, c1)) = self.selection_rect() {
                format!("{}×{} ({sel_count} cells)", r1 - r0 + 1, c1 - c0 + 1)
            } else {
                format!("{sel_count} cells")
            }
        } else {
            format!("R{} · C{} ({col_name})", self.page_offset + act.row + 1, act.col + 1)
        };
        cx.emit(GridEvent::SelectionChanged { label, column: col_name, value: val, row_json });
    }

    fn ensure_row_visible(&self, vr: usize) {
        let (_, vh) = self.vp_size.get();
        let view_h = (vh - HEADER_H).max(ROW_H);
        let top_y = vr as f32 * ROW_H;
        let bot_y = top_y + ROW_H;
        let cur_off = self.scroll_handle.offset();
        let cur_scroll = (-f32::from(cur_off.y)).max(0.0);
        if top_y < cur_scroll {
            self.scroll_handle.set_offset(point(cur_off.x, px(-top_y)));
        } else if bot_y > cur_scroll + view_h {
            self.scroll_handle.set_offset(point(cur_off.x, px(-(bot_y - view_h))));
        }
    }

    fn ensure_col_visible(&self, vc: usize) {
        let (vw, _) = self.vp_size.get();
        let mut x = ROW_NUM_W;
        for i in 0..vc {
            x += self.col_widths.get(i).copied().unwrap_or(148.0);
        }
        let w = self.col_widths.get(vc).copied().unwrap_or(148.0);
        let cur_off = self.scroll_handle.offset();
        let cur_sx = (-f32::from(cur_off.x)).max(0.0);
        if x < cur_sx + ROW_NUM_W {
            self.scroll_handle.set_offset(point(px(-(x - ROW_NUM_W).max(0.0)), cur_off.y));
        } else if x + w > cur_sx + vw {
            self.scroll_handle.set_offset(point(px(-(x + w - vw)), cur_off.y));
        }
    }

    fn start_edit_selected(&mut self, seed_char: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || self.result.columns.is_empty() || self.total_rows() == 0 {
            return;
        }
        let cells = self.all_selected_cells();
        if cells.is_empty() {
            return;
        }
        let primary = self.active.unwrap_or(cells[0]);
        let init = if let Some(ch) = seed_char {
            ch.to_string()
        } else {
            let cur = self.effective_cell(primary.row, primary.col);
            if matches!(cur, CellValue::Null) { String::new() } else { cur.display() }
        };
        self.editing_cells = cells;
        self.edit_input.update(cx, |inp, cx| {
            inp.set_value(init, window, cx);
            inp.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_edit(&mut self, move_next: bool, cx: &mut Context<Self>) {
        if self.editing_cells.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.editing_cells);
        let raw = self.edit_input.read(cx).value().to_string();
        let treat_null = raw.trim().eq_ignore_ascii_case("NULL");
        self.apply_batch_value(&targets, &raw, treat_null, cx);
        if move_next {
            if let Some(act) = self.active {
                if act.col + 1 < self.result.columns.len() {
                    let next = CellCoord { row: act.row, col: act.col + 1 };
                    self.anchor = Some(next);
                    self.active = Some(next);
                    self.extra_cells.clear();
                    self.ensure_col_visible(next.col);
                }
            }
        }
        self.emit_selection(cx);
        cx.notify();
    }

    fn request_server_sort(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        let Some(col) = self.result.columns.get(col_ix) else { return };
        let col_name = col.name.clone();
        let next_asc = match self.sort_col.as_ref() {
            Some((c, true)) if c == &col_name => Some(false),
            Some((c, false)) if c == &col_name => None,
            _ => Some(true),
        };
        self.sort_col = next_asc.map(|a| (col_name.clone(), a));
        cx.emit(GridEvent::SortChanged { column: col_name, asc: next_asc });
        cx.notify();
    }

    fn maybe_trigger_load_more(&mut self, cx: &mut Context<Self>) {
        if !self.has_more || self.loading_more {
            return;
        }
        let (_, vh) = self.vp_size.get();
        let total_h = HEADER_H + (self.total_rows() as f32) * ROW_H;
        let cur_y = (-f32::from(self.scroll_handle.offset().y)).max(0.0);
        if cur_y + vh >= total_h - 140.0 {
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
        let body_bg = cx.theme().tab_active;
        let head_bg = cx.theme().tab_bar;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let row_line = border.opacity(0.18);
        let sel_bg = cx.theme().selection;
        let ring = cx.theme().ring;
        let mono = cx.theme().mono_font_family.clone();

        let existing_len = self.result.rows.len();
        let total = self.total_rows();
        let col_count = self.result.columns.len();
        let total_w: f32 = ROW_NUM_W + self.col_widths.iter().sum::<f32>();

        // True viewport virtualization: ONLY build ~25-40 visible rows regardless of dataset size!
        let (vw, vh) = self.vp_size.get();
        let cur_off = self.scroll_handle.offset();
        let scroll_y = (-f32::from(cur_off.y)).max(0.0);
        let scroll_x = (-f32::from(cur_off.x)).max(0.0);
        let first_vis = ((scroll_y - HEADER_H).max(0.0) / ROW_H).floor() as usize;
        let vis_count = ((vh / ROW_H).ceil() as usize).max(16) + 8;
        let start_row = first_vis.min(total);
        let end_row = (start_row + vis_count).min(total);
        let top_spacer_h = start_row as f32 * ROW_H;
        let bot_spacer_h = (total.saturating_sub(end_row)) as f32 * ROW_H;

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
                self.result.rows.iter().take(12).find_map(|r| r.get(ci)).is_some_and(|v| matches!(v, CellValue::Int(_) | CellValue::Float(_) | CellValue::Decimal(_)))
            })
            .collect();

        let editing_multi = self.editing_cells.len() > 1;
        let editing_primary = self.active.or_else(|| self.editing_cells.first().copied());

        let header = h_flex()
            .h(px(HEADER_H))
            .w(px(total_w))
            .min_w_full()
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
                let w = self.col_widths.get(ci).copied().unwrap_or(148.0);
                let is_num = col_is_num.get(ci).copied().unwrap_or(false);
                let sort_icon = match self.sort_col.as_ref() {
                    Some((sc, true)) if sc == &col.name => Some(LucideIcon::ChevronUp),
                    Some((sc, false)) if sc == &col.name => Some(LucideIcon::ChevronDown),
                    _ => None,
                };
                let dtype = col.data_type.to_ascii_lowercase();
                let short_type = match dtype.as_str() {
                    "integer" | "int" | "int4" | "int8" | "int2" | "bigint" | "longlong" | "tiny" | "short" => "int",
                    "real" | "float" | "float4" | "float8" | "double" => "num",
                    "decimal" | "newdecimal" | "numeric" => "dec",
                    "text" | "varchar" | "var_string" | "string" | "char" => "txt",
                    "geometry" | "geography" | "point" | "polygon" | "multipolygon" | "linestring" => "geo",
                    "datetime" | "timestamp" | "timestamptz" | "date" | "time" => "ts",
                    "json" | "jsonb" => "json",
                    "uuid" => "uuid",
                    "bool" | "boolean" => "bool",
                    other => other,
                }
                .to_string();
                let show_type = w >= 155.0 && !short_type.is_empty() && short_type != "value";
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
                            this.request_server_sort(ci, cx);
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
                                .when(show_type, |el| el.child(div().text_xs().font_family(mono.clone()).text_color(muted.opacity(0.75)).child(short_type)))
                                .when_some(sort_icon, |el, ic| el.child(Icon::new(ic).small().text_color(ring))),
                        )
                    })
            }));

        let rows_el = (start_row..end_row).map(|vr| {
            let is_ins = vr >= existing_len;
            let is_del = !is_ins && self.deleted_rows.contains(&vr);
            let row_bg = if is_del {
                cx.theme().danger.opacity(0.14)
            } else if is_ins {
                cx.theme().success.opacity(0.12)
            } else if vr % 2 == 1 {
                cx.theme().muted.opacity(0.16)
            } else {
                body_bg
            };
            let display_row_num = self.page_offset + vr + 1;

            h_flex()
                .h(px(ROW_H))
                .w(px(total_w))
                .min_w_full()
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
                        .child(if is_ins { "+".to_string() } else if is_del { "×".to_string() } else { display_row_num.to_string() }),
                )
                .children((0..col_count).map(|ci| {
                    let w = self.col_widths.get(ci).copied().unwrap_or(148.0);
                    let selected = self.is_cell_selected(vr, ci);
                    let is_active = self.active == Some(CellCoord { row: vr, col: ci });
                    let is_editing = !self.editing_cells.is_empty() && editing_primary == Some(CellCoord { row: vr, col: ci });
                    let is_dirty = !is_ins && self.dirty_edits.contains_key(&(vr, ci));
                    let val = self.effective_cell(vr, ci);

                    let cell_content: AnyElement = if is_editing {
                        h_flex()
                            .size_full()
                            .px_1()
                            .gap_1()
                            .items_center()
                            .bg(cx.theme().background)
                            .child(div().flex_1().min_w_0().child(Input::new(&self.edit_input).appearance(false).focus_bordered(false).xsmall()))
                            .when(editing_multi, |e| {
                                e.child(div().px_1().rounded_sm().bg(ring.opacity(0.25)).text_xs().text_color(ring).child(format!("×{}", self.editing_cells.len())))
                            })
                            .into_any_element()
                    } else {
                        let (txt, tcol, pill, geo_tag) = match &val {
                            CellValue::Null => ("NULL".to_string(), muted.opacity(0.65), None, false),
                            CellValue::Bool(b) => (b.to_string(), if *b { cx.theme().success } else { cx.theme().danger }, None, false),
                            CellValue::Int(i) => (i.to_string(), Hsla::from(rgba(0xffb596ff)), None, false),
                            CellValue::Float(f) => (format!("{f}"), Hsla::from(rgba(0xffb596ff)), None, false),
                            CellValue::Decimal(s) => (s.clone(), Hsla::from(rgba(0xfbbf24ff)), None, false),
                            CellValue::Temporal(s) => (s.clone(), Hsla::from(rgba(0x93c5fdff)), None, false),
                            CellValue::Uuid(s) => (s.clone(), Hsla::from(rgba(0xc4b5fdff)), None, false),
                            CellValue::Network(s) => (s.clone(), Hsla::from(rgba(0x67e8f9ff)), None, false),
                            CellValue::Json(v) => (v.to_string(), Hsla::from(rgba(0x60a5faff)), None, false),
                            CellValue::Bytes(_) => (val.display(), Hsla::from(rgba(0xfbbf24ff)), None, false),
                            CellValue::Geometry { .. } => (val.display(), Hsla::from(rgba(0x2dd4bfff)), Some(Hsla::from(rgba(0x0d94882a))), true),
                            CellValue::Text(s) => match s.as_str() {
                                "paid" | "active" | "ok" | "completed" => (s.clone(), cx.theme().success, Some(cx.theme().success.opacity(0.14)), false),
                                "shipped" | "enterprise" | "admin" => (s.clone(), Hsla::from(rgba(0x60a5faff)), Some(Hsla::from(rgba(0x2563eb2a))), false),
                                "pending" | "pro" | "trial" => (s.clone(), cx.theme().warning, Some(cx.theme().warning.opacity(0.14)), false),
                                "refunded" | "cancelled" | "failed" | "error" => (s.clone(), cx.theme().danger, Some(cx.theme().danger.opacity(0.14)), false),
                                _ => (s.clone(), fg, None, false),
                            },
                        };
                        let numeric = matches!(val, CellValue::Int(_) | CellValue::Float(_) | CellValue::Decimal(_));
                        let use_mono = numeric || matches!(val, CellValue::Json(_) | CellValue::Null | CellValue::Temporal(_) | CellValue::Uuid(_) | CellValue::Network(_) | CellValue::Geometry { .. });
                        h_flex()
                            .size_full()
                            .px_2p5()
                            .gap_1()
                            .items_center()
                            .when(numeric, |e| e.justify_end())
                            .when(geo_tag, |e| e.child(div().px_1().rounded_sm().bg(Hsla::from(rgba(0x0d948844))).text_xs().font_weight(FontWeight::BOLD).text_color(Hsla::from(rgba(0x2dd4bfff))).child("GEO")))
                            .when_some(pill, |e, pbg| {
                                e.child(div().px_1p5().py_0p5().rounded_sm().bg(pbg).text_xs().font_weight(FontWeight::MEDIUM).text_color(tcol).truncate().child(txt.clone()))
                            })
                            .when(pill.is_none(), |e| {
                                e.child(div().text_xs().when(use_mono, |d| d.font_family(mono.clone())).text_color(tcol).truncate().child(txt))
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
                                if !this.is_cell_selected(vr, ci) {
                                    this.anchor = Some(CellCoord { row: vr, col: ci });
                                    this.active = Some(CellCoord { row: vr, col: ci });
                                    this.extra_cells.clear();
                                }
                                this.start_edit_selected(None, window, cx);
                                return;
                            }
                            if !this.editing_cells.is_empty() {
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

        // Visual horizontal scrollbar indicator when content overflows horizontally
        let h_overflow = total_w > vw + 1.0;
        let max_sx = (total_w - vw).max(1.0);
        let h_thumb_frac = (vw / total_w.max(1.0)).clamp(0.08, 1.0);
        let h_thumb_w = (vw * h_thumb_frac).max(48.0);
        let h_thumb_x = (scroll_x / max_sx).clamp(0.0, 1.0) * (vw - h_thumb_w).max(0.0);

        let vp_ref = self.vp_size.clone();
        div()
            .id("dg-root")
            .relative()
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = ev.keystroke.key.as_str();
                let mods = ev.keystroke.modifiers;
                let cmd = mods.platform || mods.control;

                if !this.editing_cells.is_empty() {
                    match k {
                        "escape" => { this.editing_cells.clear(); cx.notify(); cx.stop_propagation(); }
                        "tab" => { this.commit_edit(true, cx); cx.stop_propagation(); }
                        _ => {}
                    }
                    return;
                }
                if cmd && k == "c" {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.copy_selection_tsv()));
                    cx.emit(GridEvent::StatusMessage("Copied selection as TSV".into()));
                    cx.stop_propagation();
                    return;
                }
                if cmd && k == "v" && this.editable {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        this.paste_tsv(&clip, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if cmd && k == "z" && this.editable {
                    this.undo(cx);
                    cx.stop_propagation();
                    return;
                }
                if cmd && k == "d" && this.editable {
                    this.fill_down(cx);
                    cx.stop_propagation();
                    return;
                }
                if cmd && k == "a" {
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
                if cmd && k == "s" {
                    cx.emit(GridEvent::RequestSave);
                    cx.stop_propagation();
                    return;
                }
                let tot = this.total_rows();
                let cc = this.result.columns.len();
                if tot == 0 || cc == 0 { return; }
                let cur = this.active.unwrap_or(CellCoord { row: 0, col: 0 });
                let shift = mods.shift;
                let page_jump = ((this.vp_size.get().1 / ROW_H) as usize).saturating_sub(2).max(5);

                match k {
                    "space" if shift => {
                        this.anchor = Some(CellCoord { row: cur.row, col: 0 });
                        this.active = Some(CellCoord { row: cur.row, col: cc - 1 });
                        this.extra_cells.clear();
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "space" if cmd => {
                        this.anchor = Some(CellCoord { row: 0, col: cur.col });
                        this.active = Some(CellCoord { row: tot - 1, col: cur.col });
                        this.extra_cells.clear();
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" => {
                        let r = if cmd { 0 } else { cur.row.saturating_sub(1) };
                        let next = CellCoord { row: r, col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_row_visible(next.row);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "down" => {
                        let r = if cmd { tot - 1 } else { (cur.row + 1).min(tot - 1) };
                        let next = CellCoord { row: r, col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_row_visible(next.row);
                        if next.row + 3 >= tot { this.maybe_trigger_load_more(cx); }
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "pageup" => {
                        let next = CellCoord { row: cur.row.saturating_sub(page_jump), col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_row_visible(next.row);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "pagedown" => {
                        let next = CellCoord { row: (cur.row + page_jump).min(tot - 1), col: cur.col };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_row_visible(next.row);
                        if next.row + 3 >= tot { this.maybe_trigger_load_more(cx); }
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "left" => {
                        let c = if cmd { 0 } else { cur.col.saturating_sub(1) };
                        let next = CellCoord { row: cur.row, col: c };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_col_visible(next.col);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "right" | "tab" => {
                        let c = if cmd && k == "right" { cc - 1 } else { (cur.col + 1).min(cc - 1) };
                        let next = CellCoord { row: cur.row, col: c };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_col_visible(next.col);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "home" => {
                        let next = CellCoord { row: cur.row, col: 0 };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_col_visible(0);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "end" => {
                        let next = CellCoord { row: cur.row, col: cc - 1 };
                        if !shift { this.anchor = Some(next); this.extra_cells.clear(); }
                        this.active = Some(next);
                        this.ensure_col_visible(cc - 1);
                        this.emit_selection(cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "enter" | "f2" if this.editable => {
                        this.start_edit_selected(None, window, cx);
                        cx.stop_propagation();
                    }
                    "backspace" | "delete" if this.editable => {
                        this.set_selected_cells_null(cx);
                        cx.stop_propagation();
                    }
                    _ => {
                        // Start editing ALL selected cells immediately when typing any printable character!
                        if this.editable && !cmd && !mods.alt {
                            if let Some(ch) = ev.keystroke.key_char.as_deref() {
                                if !ch.is_empty() && ch.chars().all(|c| !c.is_control()) {
                                    this.start_edit_selected(Some(ch), window, cx);
                                    cx.stop_propagation();
                                }
                            }
                        }
                    }
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        vp_ref.set((f32::from(bounds.size.width).max(200.0), f32::from(bounds.size.height).max(120.0)));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .id("dg-scroll")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&self.scroll_handle)
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                        // Shift+Wheel maps vertical scroll cleanly to horizontal pan!
                        if ev.modifiers.shift {
                            let delta = ev.delta.pixel_delta(px(ROW_H));
                            let cur = this.scroll_handle.offset();
                            let (vw, _) = this.vp_size.get();
                            let tw: f32 = ROW_NUM_W + this.col_widths.iter().sum::<f32>();
                            let min_x = -(tw - vw).max(0.0);
                            let next_x = (f32::from(cur.x) + f32::from(delta.y)).clamp(min_x, 0.0);
                            this.scroll_handle.set_offset(point(px(next_x), cur.y));
                        }
                        this.maybe_trigger_load_more(cx);
                        cx.notify();
                    }))
                    .child(
                        v_flex()
                            .w(px(total_w))
                            .min_w_full()
                            .child(header)
                            .when(top_spacer_h > 0.0, |el| el.child(div().h(px(top_spacer_h)).w(px(total_w))))
                            .children(rows_el)
                            .when(bot_spacer_h > 0.0, |el| el.child(div().h(px(bot_spacer_h)).w(px(total_w))))
                            .when(self.has_more, |el| {
                                el.child(
                                    h_flex()
                                        .id("dg-load-more")
                                        .h(px(34.))
                                        .w(px(total_w))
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
            // Crisp thin horizontal scrollbar cue at bottom edge when columns overflow
            .when(h_overflow, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(2.))
                        .h(px(6.))
                        .px(px(1.))
                        .child(
                            div()
                                .ml(px(h_thumb_x))
                                .w(px(h_thumb_w))
                                .h(px(4.))
                                .rounded_full()
                                .bg(muted.opacity(0.45)),
                        ),
                )
            })
    }
}
