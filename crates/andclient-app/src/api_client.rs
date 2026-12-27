//! API Client extension:
//! - Extension-owned left sidepanel (`ApiSidebarView`) managing Collections, Folders, Requests,
//!   Environments, Global Variables (with secret masking), Request History, and Tags.
//! - Full-width main tab (`ApiClientPanel`) with `{{var}}` & history URL autosuggestions,
//!   HTTP header name/value autosuggestions, request tag assignment, Params, Headers, Auth,
//!   Body, Pre-request & Test script runners, cURL export, and Pretty/Raw/Headers/Tests/Console.

use crate::autocomplete::{
    Suggestion, api_url_suggestions, http_header_name_suggestions, http_header_value_suggestions,
    render_suggestion_list,
};
use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{WorkbenchStore, control_radius, control_size, parse_hex_color};
use crate::workspace_store::{
    ApiAuth, ApiCollection, ApiEnv, HistoryEntry, KvRow, SavedRequest, TAG_COLOR_PRESETS,
};
use andclient_drivers::http_request;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use std::collections::BTreeMap;

fn interpolate(raw: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = raw.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

fn json_path_lookup<'a>(val: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = val;
    for part in path.split('.') {
        cur = match cur {
            Value::Object(m) => m.get(part)?,
            Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn parse_quoted_arg(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').to_string()
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 63) as usize] as char } else { '=' });
    }
    out
}

fn method_color(m: &str, cx: &App) -> Hsla {
    match m {
        "GET" => cx.theme().success,
        "POST" => cx.theme().warning,
        "PUT" | "PATCH" => Hsla::from(rgba(0x60a5faff)),
        "DELETE" => cx.theme().danger,
        _ => cx.theme().muted_foreground,
    }
}

#[derive(Clone, Debug)]
struct TestResult {
    assertion: String,
    passed: bool,
    detail: String,
}

// ============================================================================
// 1. Extension-Owned Left Sidepanel (Collections, Envs/Vars, History, Tags)
// ============================================================================

pub struct ApiSidebarView {
    store: Entity<WorkbenchStore>,
    tab: &'static str, // "collections" | "envs" | "history" | "tags"
    search_in: Entity<InputState>,
    new_col_in: Entity<InputState>,
    new_env_in: Entity<InputState>,
    var_key_in: Entity<InputState>,
    var_val_in: Entity<InputState>,
    tag_name_in: Entity<InputState>,
    search_query: String,
    tag_filter: Option<String>,
    adding_col: bool,
    adding_env: bool,
    editing_globals: bool,
    new_var_secret: bool,
    tag_color_ix: usize,
    _subs: Vec<Subscription>,
}

impl ApiSidebarView {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_in = cx.new(|cx| InputState::new(window, cx).placeholder("Filter requests, folders, URLs..."));
        let new_col_in = cx.new(|cx| InputState::new(window, cx).placeholder("Collection name"));
        let new_env_in = cx.new(|cx| InputState::new(window, cx).placeholder("Environment name (e.g. Staging)"));
        let var_key_in = cx.new(|cx| InputState::new(window, cx).placeholder("varName"));
        let var_val_in = cx.new(|cx| InputState::new(window, cx).placeholder("value"));
        let tag_name_in = cx.new(|cx| InputState::new(window, cx).placeholder("New tag name"));
        let sub = cx.subscribe_in(&search_in, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = s.read(cx).value().to_string();
                cx.notify();
            }
        });
        Self {
            store,
            tab: "collections",
            search_in,
            new_col_in,
            new_env_in,
            var_key_in,
            var_val_in,
            tag_name_in,
            search_query: String::new(),
            tag_filter: None,
            adding_col: false,
            adding_env: false,
            editing_globals: false,
            new_var_secret: false,
            tag_color_ix: 0,
            _subs: vec![sub],
        }
    }

    fn render_collections(&mut self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let q = self.search_query.trim().to_ascii_lowercase();
        let (cols, active_req_id, tags) = {
            let st = self.store.read(cx);
            (
                st.workspaces.api.collections.clone(),
                st.workspaces.active_api_request_id.clone(),
                st.workspaces.tags.tags.clone(),
            )
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let _border = cx.theme().border;
        let sel_bg = cx.theme().list_active;
        let ring = cx.theme().ring;
        let mono = cx.theme().mono_font_family.clone();
        let tag_filter = self.tag_filter.clone();

        v_flex().flex_1().min_h_0().gap_1p5()
            .child(
                h_flex().px_2().gap_1().items_center()
                    .child(div().flex_1().min_w_0().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.search_in).appearance(false).focus_bordered(false).xsmall()))
                    .child(Button::new("asb-add-col").icon(LucideIcon::FolderPlus).tooltip("New Collection").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                        this.adding_col = !this.adding_col;
                        cx.notify();
                    })))
                    .child(Button::new("asb-add-req").icon(LucideIcon::Plus).tooltip("New Request").primary().xsmall().on_click(cx.listener(|this, _, _, cx| {
                        let new_id = format!("req-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                        let req = SavedRequest {
                            id: new_id.clone(),
                            name: "New Request".into(),
                            folder: "General".into(),
                            method: "GET".into(),
                            url: "{{baseUrl}}/api/v1/health".into(),
                            params: Vec::new(),
                            headers: vec![KvRow { key: "Accept".into(), value: "application/json".into(), enabled: true, secret: false }],
                            auth: ApiAuth { mode: "none".into(), ..Default::default() },
                            body: String::new(),
                            pre_script: String::new(),
                            test_script: String::new(),
                            tags: this.tag_filter.clone().into_iter().collect(),
                        };
                        this.store.update(cx, |st, _| {
                            if st.workspaces.api.collections.is_empty() {
                                st.workspaces.api.collections.push(ApiCollection {
                                    id: format!("col-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
                                    name: "My Collection".into(),
                                    tags: Vec::new(),
                                    expanded: true,
                                    requests: Vec::new(),
                                });
                            }
                            st.workspaces.api.collections[0].expanded = true;
                            st.workspaces.api.collections[0].requests.push(req);
                            st.workspaces.active_api_request_id = Some(new_id.clone());
                            st.workspaces.save_api();
                        });
                        cx.emit(WorkbenchActionEvent::OpenApiRequest(new_id));
                        cx.notify();
                    }))),
            )
            // Tag filter pills
            .child(
                h_flex().px_2().gap_1().flex_wrap()
                    .child(Button::new("asb-tf-all").label("All").xsmall().when(tag_filter.is_none(), |b| b.primary()).when(tag_filter.is_some(), |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.tag_filter = None; cx.notify(); })))
                    .children(tags.iter().take(6).map(|t| {
                        let tid = t.id.clone();
                        let active = tag_filter.as_deref() == Some(tid.as_str());
                        let tcol = parse_hex_color(&t.color).unwrap_or(muted);
                        div().id(SharedString::from(format!("asb-tf-{tid}"))).px_1p5().py_0p5().rounded(ctrl_r).cursor_pointer()
                            .bg(tcol.opacity(if active { 0.34 } else { 0.14 })).border_1().border_color(tcol.opacity(if active { 0.9 } else { 0.35 }))
                            .text_xs().text_color(tcol)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tag_filter = if active { None } else { Some(tid.clone()) };
                                cx.notify();
                            }))
                            .child(t.name.clone())
                    })),
            )
            .when(self.adding_col, |el| {
                el.child(
                    h_flex().px_2().gap_1()
                        .child(div().flex_1().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.new_col_in).appearance(false).focus_bordered(false).xsmall()))
                        .child(Button::new("asb-col-save").label("Add").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                            let name = this.new_col_in.read(cx).value().trim().to_string();
                            if !name.is_empty() {
                                this.store.update(cx, |st, _| {
                                    st.workspaces.api.collections.push(ApiCollection {
                                        id: format!("col-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
                                        name,
                                        tags: Vec::new(),
                                        expanded: true,
                                        requests: Vec::new(),
                                    });
                                    st.workspaces.save_api();
                                });
                                this.new_col_in.update(cx, |i, cx| i.set_value("", window, cx));
                                this.adding_col = false;
                                cx.notify();
                            }
                        }))),
                )
            })
            .child(
                v_flex().id("asb-col-scroll").flex_1().overflow_y_scroll().px_2().pb_2().gap_1p5()
                    .children(cols.into_iter().map(|col| {
                        let cid = col.id.clone();
                        let cid_tog = cid.clone();
                        let cid_dup = cid.clone();
                        let cid_del = cid.clone();
                        let cid_add = cid.clone();
                        let reqs: Vec<SavedRequest> = col.requests.into_iter().filter(|r| {
                            let q_ok = q.is_empty()
                                || r.name.to_ascii_lowercase().contains(&q)
                                || r.url.to_ascii_lowercase().contains(&q)
                                || r.folder.to_ascii_lowercase().contains(&q)
                                || r.method.to_ascii_lowercase().contains(&q);
                            let t_ok = tag_filter.as_ref().is_none_or(|tid| r.tags.contains(tid) || col.tags.contains(tid));
                            q_ok && t_ok
                        }).collect();
                        let expanded = col.expanded || !q.is_empty();

                        // Group requests by folder
                        let mut by_folder: BTreeMap<String, Vec<SavedRequest>> = BTreeMap::new();
                        for r in reqs {
                            by_folder.entry(r.folder.clone()).or_default().push(r);
                        }

                        v_flex().gap_0p5()
                            .child(
                                h_flex().id(SharedString::from(format!("asb-ch-{cid}"))).px_1p5().py_1().gap_1().rounded(ctrl_r).items_center().justify_between().cursor_pointer()
                                    .hover(|s| s.bg(sel_bg.opacity(0.55)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |st, _| {
                                            if let Some(c) = st.workspaces.api.collections.iter_mut().find(|c| c.id == cid_tog) {
                                                c.expanded = !c.expanded;
                                                st.workspaces.save_api();
                                            }
                                        });
                                        cx.notify();
                                    }))
                                    .child(h_flex().gap_1().items_center().min_w_0()
                                        .child(Icon::new(if expanded { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted))
                                        .child(Icon::new(LucideIcon::Folder).xsmall().text_color(Hsla::from(rgba(0xfbbf24ff))))
                                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(col.name.clone())))
                                    .child(
                                        h_flex().gap_0p5().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .child(Button::new(SharedString::from(format!("asb-cadd-{cid_add}"))).icon(LucideIcon::Plus).tooltip("Add request").ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                                let rid = format!("req-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                                                this.store.update(cx, |st, _| {
                                                    if let Some(c) = st.workspaces.api.collections.iter_mut().find(|c| c.id == cid_add) {
                                                        c.expanded = true;
                                                        c.requests.push(SavedRequest {
                                                            id: rid.clone(), name: "New Request".into(), folder: "General".into(),
                                                            method: "GET".into(), url: "{{baseUrl}}/api/v1/health".into(),
                                                            params: Vec::new(), headers: Vec::new(), auth: ApiAuth { mode: "none".into(), ..Default::default() },
                                                            body: String::new(), pre_script: String::new(), test_script: String::new(), tags: Vec::new(),
                                                        });
                                                        st.workspaces.save_api();
                                                    }
                                                });
                                                cx.emit(WorkbenchActionEvent::OpenApiRequest(rid));
                                                cx.notify();
                                            })))
                                            .child(Button::new(SharedString::from(format!("asb-cdup-{cid_dup}"))).icon(LucideIcon::Copy).tooltip("Duplicate collection").ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, _| {
                                                    if let Some(c) = st.workspaces.api.collections.iter().find(|c| c.id == cid_dup).cloned() {
                                                        let mut dup = c;
                                                        dup.id = format!("col-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
                                                        dup.name = format!("{} (Copy)", dup.name);
                                                        for r in &mut dup.requests { r.id = format!("req-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]); }
                                                        st.workspaces.api.collections.push(dup);
                                                        st.workspaces.save_api();
                                                    }
                                                });
                                                cx.notify();
                                            })))
                                            .child(Button::new(SharedString::from(format!("asb-cdel-{cid_del}"))).icon(LucideIcon::Trash).tooltip("Delete collection").ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, _| {
                                                    st.workspaces.api.collections.retain(|c| c.id != cid_del);
                                                    st.workspaces.save_api();
                                                });
                                                cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                                                cx.notify();
                                            }))),
                                    ),
                            )
                            .when(expanded, |el| {
                                el.children(by_folder.into_iter().map(|(folder, list)| {
                                    v_flex().pl_3().gap_0p5()
                                        .when(!folder.is_empty(), |fel| {
                                            fel.child(h_flex().px_1p5().py_0p5().gap_1().items_center()
                                                .child(Icon::new(LucideIcon::FolderOpen).xsmall().text_color(muted))
                                                .child(div().text_xs().text_color(muted).child(folder)))
                                        })
                                        .children(list.into_iter().map(|r| {
                                            let is_act = active_req_id.as_deref() == Some(r.id.as_str());
                                            let rid = r.id.clone();
                                            let rid_del = r.id.clone();
                                            let mc = method_color(&r.method, cx);
                                            let r_tag_dots: Vec<Hsla> = r.tags.iter().filter_map(|tid| tags.iter().find(|t| &t.id == tid).and_then(|t| parse_hex_color(&t.color))).collect();
                                            h_flex().id(SharedString::from(format!("asb-r-{}", r.id))).px_2().py_1().gap_1p5().rounded(ctrl_r).cursor_pointer().items_center()
                                                .border_1().border_color(if is_act { ring } else { Hsla::from(rgba(0x00000000)) })
                                                .when(is_act, |e| e.bg(sel_bg))
                                                .hover(|s| s.bg(sel_bg.opacity(0.6)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.store.update(cx, |st, _| st.workspaces.active_api_request_id = Some(rid.clone()));
                                                    cx.emit(WorkbenchActionEvent::OpenApiRequest(rid.clone()));
                                                    cx.notify();
                                                }))
                                                .child(div().w(px(34.)).text_xs().font_weight(FontWeight::BOLD).font_family(mono.clone()).text_color(mc).child(r.method))
                                                .child(div().flex_1().min_w_0().text_xs().text_color(fg).truncate().child(r.name))
                                                .children(r_tag_dots.into_iter().take(2).map(|c| div().size(px(6.)).rounded_full().bg(c)))
                                                .child(div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                                                    Button::new(SharedString::from(format!("asb-rd-{}", r.id))).icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                                        this.store.update(cx, |st, _| {
                                                            for c in &mut st.workspaces.api.collections { c.requests.retain(|x| x.id != rid_del); }
                                                            st.workspaces.save_api();
                                                        });
                                                        cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                                                        cx.notify();
                                                    })),
                                                ))
                                        }))
                                }))
                            })
                            .into_any_element()
                    })),
            )
            .into_any_element()
    }

    fn render_envs(&mut self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let (envs, active_id, globals) = {
            let st = self.store.read(cx);
            (st.workspaces.api.environments.clone(), st.workspaces.api.active_env_id.clone(), st.workspaces.api.global_vars.clone())
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mono = cx.theme().mono_font_family.clone();

        let cur_vars = if self.editing_globals {
            globals
        } else {
            active_id.as_ref().and_then(|id| envs.iter().find(|e| &e.id == id)).map(|e| e.vars.clone()).unwrap_or_default()
        };

        v_flex().id("asb-envs-scroll").flex_1().overflow_y_scroll().p_2().gap_2()
            .child(h_flex().justify_between().items_center()
                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("ENVIRONMENTS"))
                .child(Button::new("asb-add-env").icon(LucideIcon::Plus).tooltip("New Environment").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                    this.adding_env = !this.adding_env;
                    cx.notify();
                }))))
            .when(self.adding_env, |el| {
                el.child(h_flex().gap_1()
                    .child(div().flex_1().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.new_env_in).appearance(false).focus_bordered(false).xsmall()))
                    .child(Button::new("asb-env-save").label("Add").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                        let name = this.new_env_in.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            let id = format!("env-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
                            this.store.update(cx, |st, _| {
                                st.workspaces.api.environments.push(ApiEnv { id: id.clone(), name, vars: Vec::new() });
                                st.workspaces.api.active_env_id = Some(id);
                                st.workspaces.save_api();
                            });
                            this.new_env_in.update(cx, |i, cx| i.set_value("", window, cx));
                            this.adding_env = false;
                            cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            cx.notify();
                        }
                    }))))
            })
            .child(h_flex().gap_1().flex_wrap()
                .child(Button::new("asb-env-glob").label("Globals").xsmall().when(self.editing_globals, |b| b.primary()).when(!self.editing_globals, |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.editing_globals = true; cx.notify(); })))
                .children(envs.into_iter().map(|env| {
                    let eid = env.id.clone();
                    let act = !self.editing_globals && active_id.as_deref() == Some(eid.as_str());
                    Button::new(SharedString::from(format!("asb-env-{eid}"))).label(env.name).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.editing_globals = false;
                            this.store.update(cx, |st, _| { st.workspaces.api.active_env_id = Some(eid.clone()); st.workspaces.save_api(); });
                            cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            cx.notify();
                        }))
                })))
            .child(div().text_xs().text_color(muted).child(if self.editing_globals { "Global variables (all environments):" } else { "Active environment variables ({{name}}):" }))
            .children(cur_vars.into_iter().enumerate().map(|(ix, kv)| {
                let k_rm = kv.key.clone();
                let is_gl = self.editing_globals;
                let shown_val = if kv.secret { "••••••••".to_string() } else { kv.value.clone() };
                h_flex().px_2().py_1().gap_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border.opacity(0.45)).items_center().justify_between()
                    .child(div().flex_1().min_w_0().text_xs().font_family(mono.clone()).text_color(if kv.enabled { fg } else { muted }).truncate().child(format!("{} = {}", kv.key, shown_val)))
                    .child(h_flex().gap_0p5()
                        .child(Button::new(SharedString::from(format!("asb-vs-{ix}"))).icon(if kv.secret { LucideIcon::EyeOff } else { LucideIcon::Eye }).tooltip("Toggle secret masking").ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |st, _| {
                                let list = if is_gl { Some(&mut st.workspaces.api.global_vars) } else {
                                    let eid = st.workspaces.api.active_env_id.clone();
                                    st.workspaces.api.environments.iter_mut().find(|e| Some(&e.id) == eid.as_ref()).map(|e| &mut e.vars)
                                };
                                if let Some(vars) = list { if let Some(r) = vars.get_mut(ix) { r.secret = !r.secret; } }
                                st.workspaces.save_api();
                            });
                            cx.notify();
                        })))
                        .child(Button::new(SharedString::from(format!("asb-vx-{ix}"))).icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |st, _| {
                                if is_gl {
                                    st.workspaces.api.global_vars.retain(|v| v.key != k_rm);
                                } else if let Some(eid) = st.workspaces.api.active_env_id.clone() {
                                    if let Some(e) = st.workspaces.api.environments.iter_mut().find(|e| e.id == eid) { e.vars.retain(|v| v.key != k_rm); }
                                }
                                st.workspaces.save_api();
                            });
                            cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            cx.notify();
                        }))))
            }))
            .child(v_flex().gap_1().pt_1()
                .child(h_flex().gap_1()
                    .child(div().flex_1().min_w_0().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.var_key_in).appearance(false).focus_bordered(false).xsmall()))
                    .child(div().flex_1().min_w_0().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.var_val_in).appearance(false).focus_bordered(false).xsmall())))
                .child(h_flex().gap_1p5().justify_between().items_center()
                    .child(Button::new("asb-vsec").icon(if self.new_var_secret { LucideIcon::Lock } else { LucideIcon::Eye }).label(if self.new_var_secret { "Secret" } else { "Plain" }).ghost().xsmall().on_click(cx.listener(|this, _, _, cx| { this.new_var_secret = !this.new_var_secret; cx.notify(); })))
                    .child(Button::new("asb-vadd").icon(LucideIcon::Plus).label("Set Variable").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                        let k = this.var_key_in.read(cx).value().trim().to_string();
                        let v = this.var_val_in.read(cx).value().to_string();
                        let secret = this.new_var_secret;
                        let is_gl = this.editing_globals;
                        if !k.is_empty() {
                            this.store.update(cx, |st, _| {
                                let list = if is_gl { Some(&mut st.workspaces.api.global_vars) } else {
                                    let eid = st.workspaces.api.active_env_id.clone();
                                    st.workspaces.api.environments.iter_mut().find(|e| Some(&e.id) == eid.as_ref()).map(|e| &mut e.vars)
                                };
                                if let Some(vars) = list {
                                    if let Some(ex) = vars.iter_mut().find(|x| x.key == k) { ex.value = v; ex.secret = secret; ex.enabled = true; }
                                    else { vars.push(KvRow { key: k, value: v, enabled: true, secret }); }
                                }
                                st.workspaces.save_api();
                            });
                            this.var_key_in.update(cx, |i, cx| i.set_value("", window, cx));
                            this.var_val_in.update(cx, |i, cx| i.set_value("", window, cx));
                            cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            cx.notify();
                        }
                    })))))
            .into_any_element()
    }

    fn render_history(&mut self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let history = self.store.read(cx).workspaces.api.history.clone();
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let sel_bg = cx.theme().list_active;
        let mono = cx.theme().mono_font_family.clone();

        v_flex().id("asb-hist-scroll").flex_1().overflow_y_scroll().p_2().gap_1()
            .when(history.is_empty(), |el| el.child(div().p_2().text_xs().text_color(muted).child("Sent HTTP requests appear here.")))
            .when(!history.is_empty(), |el| {
                el.child(h_flex().justify_end().child(Button::new("asb-hclr").icon(LucideIcon::Trash).label("Clear").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                    this.store.update(cx, |st, _| { st.workspaces.api.history.clear(); st.workspaces.save_api(); });
                    cx.notify();
                }))))
            })
            .children(history.into_iter().enumerate().map(|(ix, h)| {
                let mc = method_color(&h.method, cx);
                let hm_save = h.method.clone();
                let hu_save = h.url.clone();
                v_flex().id(SharedString::from(format!("asb-h-{ix}"))).p_2().gap_0p5().rounded(ctrl_r).cursor_pointer().hover(|s| s.bg(sel_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let rid = format!("req-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                        this.store.update(cx, |st, _| {
                            if st.workspaces.api.collections.is_empty() {
                                st.workspaces.api.collections.push(ApiCollection { id: "col-hist".into(), name: "Saved from History".into(), tags: Vec::new(), expanded: true, requests: Vec::new() });
                            }
                            st.workspaces.api.collections[0].requests.push(SavedRequest {
                                id: rid.clone(), name: hu_save.clone(), folder: "History".into(),
                                method: hm_save.clone(), url: hu_save.clone(), params: Vec::new(), headers: Vec::new(),
                                auth: ApiAuth { mode: "none".into(), ..Default::default() }, body: String::new(), pre_script: String::new(), test_script: String::new(), tags: Vec::new(),
                            });
                            st.workspaces.active_api_request_id = Some(rid.clone());
                            st.workspaces.save_api();
                        });
                        cx.emit(WorkbenchActionEvent::OpenApiRequest(rid));
                        cx.notify();
                    }))
                    .child(h_flex().justify_between()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(mc).child(h.method))
                        .child(div().text_xs().font_family(mono.clone()).text_color(muted).child(format!("{} · {}ms · {}", h.status, h.elapsed_ms, h.at))))
                    .child(div().text_xs().text_color(fg).truncate().child(h.url))
            }))
            .into_any_element()
    }

    fn render_tags(&mut self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let tags: Vec<_> = {
            let st = self.store.read(cx);
            st.workspaces.tags.tags.iter().map(|t| (t.clone(), st.workspaces.tag_usage_count(&t.id))).collect()
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;

        v_flex().id("asb-tags-scroll").flex_1().overflow_y_scroll().p_2().gap_2()
            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("TAG MANAGER"))
            .child(v_flex().gap_1p5()
                .child(h_flex().gap_1()
                    .child(div().flex_1().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.tag_name_in).appearance(false).focus_bordered(false).xsmall()))
                    .child(Button::new("asb-tadd").icon(LucideIcon::Plus).label("Create").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                        let name = this.tag_name_in.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            let color = TAG_COLOR_PRESETS[this.tag_color_ix % TAG_COLOR_PRESETS.len()].1.to_string();
                            this.store.update(cx, |st, _| { st.workspaces.add_tag(name, color); });
                            this.tag_name_in.update(cx, |i, cx| i.set_value("", window, cx));
                            cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            cx.notify();
                        }
                    }))))
                .child(h_flex().gap_1p5().children(TAG_COLOR_PRESETS.iter().enumerate().map(|(ix, (lbl, hex))| {
                    let c = parse_hex_color(hex).unwrap_or(muted);
                    let sel = self.tag_color_ix == ix;
                    div().id(SharedString::from(format!("asb-tc-{lbl}"))).size(px(16.)).rounded_full().bg(c).cursor_pointer()
                        .border(px(if sel { 2.0 } else { 1.0 })).border_color(if sel { fg } else { c.opacity(0.4) })
                        .on_click(cx.listener(move |this, _, _, cx| { this.tag_color_ix = ix; cx.notify(); }))
                }))))
            .children(tags.into_iter().map(|(t, count)| {
                let c = parse_hex_color(&t.color).unwrap_or(muted);
                let tid_rm = t.id.clone();
                let tid_filter = t.id.clone();
                h_flex().px_2().py_1().gap_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border.opacity(0.45)).items_center().justify_between()
                    .child(h_flex().id(SharedString::from(format!("asb-tg-{tid_filter}"))).gap_1p5().items_center().cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tag_filter = Some(tid_filter.clone());
                            this.tab = "collections";
                            cx.notify();
                        }))
                        .child(div().size(px(8.)).rounded_full().bg(c))
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(t.name))
                        .child(div().text_xs().text_color(muted).child(format!("({count})"))))
                    .child(Button::new(SharedString::from(format!("asb-tdel-{}", t.id))).icon(LucideIcon::Trash).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |st, _| st.workspaces.delete_tag(&tid_rm));
                        if this.tag_filter.as_deref() == Some(tid_rm.as_str()) { this.tag_filter = None; }
                        cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                        cx.notify();
                    })))
            }))
            .into_any_element()
    }
}

impl EventEmitter<WorkbenchActionEvent> for ApiSidebarView {}

impl Render for ApiSidebarView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (density, radius_px) = {
            let st = self.store.read(cx);
            (st.prefs.density, st.prefs.radius_px)
        };
        let _ = density;
        let ctrl_r = px(control_radius(radius_px));
        let body = match self.tab {
            "envs" => self.render_envs(ctrl_r, cx),
            "history" => self.render_history(ctrl_r, cx),
            "tags" => self.render_tags(ctrl_r, cx),
            _ => self.render_collections(ctrl_r, cx),
        };
        v_flex().size_full().overflow_hidden()
            .child(
                h_flex().p_1p5().gap_1().children([("collections", "Cols"), ("envs", "Envs"), ("history", "Hist"), ("tags", "Tags")].into_iter().map(|(k, lbl)| {
                    let act = self.tab == k;
                    Button::new(SharedString::from(format!("asb-tab-{k}"))).label(lbl).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                        .on_click(cx.listener(move |this, _, _, cx| { this.tab = k; cx.notify(); }))
                })),
            )
            .child(body)
    }
}

// ============================================================================
// 2. Full-Width Main Tab (Request Builder + Autosuggestions + Response Viewer)
// ============================================================================

pub struct ApiClientPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    active_request_id: Option<String>,
    req_tab: &'static str, // "params" | "headers" | "auth" | "body" | "pre" | "tests"
    res_tab: &'static str, // "pretty" | "raw" | "headers" | "tests" | "console"
    method: String,
    url_input: Entity<InputState>,
    req_name_input: Entity<InputState>,
    kv_key_input: Entity<InputState>,
    kv_val_input: Entity<InputState>,
    auth_mode: String,
    auth_a_input: Entity<InputState>,
    auth_b_input: Entity<InputState>,
    body_editor: Entity<EditorState>,
    pre_editor: Entity<EditorState>,
    test_editor: Entity<EditorState>,
    res_pretty_editor: Entity<EditorState>,
    res_raw_editor: Entity<EditorState>,
    params: Vec<KvRow>,
    headers: Vec<KvRow>,
    req_tags: Vec<String>,
    tag_picker_open: bool,
    // Autosuggestion state
    url_sug_open: bool,
    url_sug_ix: usize,
    kv_sug_target: Option<&'static str>, // "key" | "val"
    res_headers: BTreeMap<String, String>,
    res_status: Option<u16>,
    res_ms: u64,
    res_bytes: usize,
    test_results: Vec<TestResult>,
    console_logs: Vec<String>,
    status_line: String,
    _subs: Vec<Subscription>,
}

impl ApiClientPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let first_req = {
            let st = store.read(cx);
            let target_id = st.workspaces.active_api_request_id.clone();
            target_id.and_then(|id| {
                st.workspaces.api.collections.iter().flat_map(|c| &c.requests).find(|r| r.id == id).cloned()
            }).or_else(|| st.workspaces.api.collections.first().and_then(|c| c.requests.first()).cloned())
        };
        let (init_id, init_name, init_method, init_url, init_params, init_headers, init_auth, init_body, init_pre, init_test, init_tags) =
            if let Some(r) = first_req {
                (Some(r.id), r.name, r.method, r.url, r.params, r.headers, r.auth, r.body, r.pre_script, r.test_script, r.tags)
            } else {
                (None, "Untitled Request".into(), "GET".into(), "{{baseUrl}}/api/v1/health".into(), Vec::new(), Vec::new(), ApiAuth { mode: "none".into(), ..Default::default() }, String::new(), String::new(), String::new(), Vec::new())
            };

        let url_input = cx.new(|cx| InputState::new(window, cx).default_value(init_url).placeholder("{{baseUrl}}/api/v1/... (type {{ for variables)"));
        let req_name_input = cx.new(|cx| InputState::new(window, cx).default_value(init_name).placeholder("Request name"));
        let kv_key_input = cx.new(|cx| InputState::new(window, cx).placeholder("header / param key"));
        let kv_val_input = cx.new(|cx| InputState::new(window, cx).placeholder("value or {{var}}"));
        let auth_a_input = cx.new(|cx| InputState::new(window, cx).default_value(init_auth.token.clone()).placeholder("token / username / header"));
        let auth_b_input = cx.new(|cx| InputState::new(window, cx).default_value(init_auth.password.clone()).placeholder("password / key value"));
        let body_editor = cx.new(|cx| EditorState::new(window, cx).language("json").line_number(true).default_value(init_body));
        let pre_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).default_value(init_pre));
        let test_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).default_value(init_test));
        let res_pretty_editor = cx.new(|cx| EditorState::new(window, cx).language("json").line_number(true).default_value("// Press Send (Cmd/Ctrl+Enter) to execute the request"));
        let res_raw_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));

        let sub_url = cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.url_sug_open = false;
                    this.send(window, cx);
                }
                InputEvent::Change => {
                    this.url_sug_open = true;
                    this.url_sug_ix = 0;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.url_sug_open = false;
                    cx.notify();
                }
                _ => {}
            }
        });
        let sub_kvk = cx.subscribe_in(&kv_key_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change | InputEvent::Focus) {
                this.kv_sug_target = Some("key");
                cx.notify();
            } else if matches!(ev, InputEvent::Blur) {
                this.kv_sug_target = None;
                cx.notify();
            }
        });
        let sub_kvv = cx.subscribe_in(&kv_val_input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change | InputEvent::Focus) {
                this.kv_sug_target = Some("val");
                cx.notify();
            } else if matches!(ev, InputEvent::Blur) {
                this.kv_sug_target = None;
                cx.notify();
            }
        });

        Self {
            focus_handle: cx.focus_handle(),
            store,
            active_request_id: init_id,
            req_tab: "params",
            res_tab: "pretty",
            method: init_method,
            url_input,
            req_name_input,
            kv_key_input,
            kv_val_input,
            auth_mode: if init_auth.mode.is_empty() { "none".into() } else { init_auth.mode },
            auth_a_input,
            auth_b_input,
            body_editor,
            pre_editor,
            test_editor,
            res_pretty_editor,
            res_raw_editor,
            params: init_params,
            headers: init_headers,
            req_tags: init_tags,
            tag_picker_open: false,
            url_sug_open: false,
            url_sug_ix: 0,
            kv_sug_target: None,
            res_headers: BTreeMap::new(),
            res_status: None,
            res_ms: 0,
            res_bytes: 0,
            test_results: Vec::new(),
            console_logs: Vec::new(),
            status_line: "Ready".into(),
            _subs: vec![sub_url, sub_kvk, sub_kvv],
        }
    }

    pub fn load_request_by_id(&mut self, req_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.store.read(cx).workspaces.api.collections.iter().flat_map(|c| &c.requests).find(|r| r.id == req_id).cloned();
        if let Some(req) = found {
            self.load_request(&req, window, cx);
        }
    }

    pub fn sync_from_store(&mut self, cx: &mut Context<Self>) {
        if let Some(rid) = self.active_request_id.clone() {
            if let Some(r) = self.store.read(cx).workspaces.api.collections.iter().flat_map(|c| &c.requests).find(|r| r.id == rid) {
                self.req_tags = r.tags.clone();
            }
        }
        cx.notify();
    }

    fn load_request(&mut self, req: &SavedRequest, window: &mut Window, cx: &mut Context<Self>) {
        self.active_request_id = Some(req.id.clone());
        self.method = req.method.clone();
        self.params = req.params.clone();
        self.headers = req.headers.clone();
        self.req_tags = req.tags.clone();
        self.url_sug_open = false;
        self.auth_mode = if req.auth.mode.is_empty() { "none".into() } else { req.auth.mode.clone() };
        self.url_input.update(cx, |i, cx| i.set_value(req.url.clone(), window, cx));
        self.req_name_input.update(cx, |i, cx| i.set_value(req.name.clone(), window, cx));
        let a_val = match self.auth_mode.as_str() {
            "bearer" => req.auth.token.clone(),
            "basic" => req.auth.username.clone(),
            "apikey" => req.auth.header_name.clone(),
            _ => String::new(),
        };
        let b_val = match self.auth_mode.as_str() {
            "basic" => req.auth.password.clone(),
            "apikey" => req.auth.token.clone(),
            _ => String::new(),
        };
        self.auth_a_input.update(cx, |i, cx| i.set_value(a_val, window, cx));
        self.auth_b_input.update(cx, |i, cx| i.set_value(b_val, window, cx));
        self.body_editor.update(cx, |e, cx| e.set_value(req.body.clone(), window, cx));
        self.pre_editor.update(cx, |e, cx| e.set_value(req.pre_script.clone(), window, cx));
        self.test_editor.update(cx, |e, cx| e.set_value(req.test_script.clone(), window, cx));
        cx.notify();
    }

    fn save_current_request(&mut self, cx: &mut Context<Self>) {
        let name = self.req_name_input.read(cx).value().trim().to_string();
        let auth = ApiAuth {
            mode: self.auth_mode.clone(),
            token: match self.auth_mode.as_str() {
                "bearer" => self.auth_a_input.read(cx).value().to_string(),
                "apikey" => self.auth_b_input.read(cx).value().to_string(),
                _ => String::new(),
            },
            username: if self.auth_mode == "basic" { self.auth_a_input.read(cx).value().to_string() } else { String::new() },
            password: if self.auth_mode == "basic" { self.auth_b_input.read(cx).value().to_string() } else { String::new() },
            header_name: if self.auth_mode == "apikey" { self.auth_a_input.read(cx).value().to_string() } else { String::new() },
        };
        let req = SavedRequest {
            id: self.active_request_id.clone().unwrap_or_else(|| format!("req-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])),
            name: if name.is_empty() { "Untitled Request".into() } else { name },
            folder: "General".into(),
            method: self.method.clone(),
            url: self.url_input.read(cx).value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            auth,
            body: self.body_editor.read(cx).value().to_string(),
            pre_script: self.pre_editor.read(cx).value().to_string(),
            test_script: self.test_editor.read(cx).value().to_string(),
            tags: self.req_tags.clone(),
        };
        self.active_request_id = Some(req.id.clone());
        self.store.update(cx, |st, _| {
            let mut updated = false;
            for col in &mut st.workspaces.api.collections {
                if let Some(ex) = col.requests.iter_mut().find(|r| r.id == req.id) {
                    let prev_folder = ex.folder.clone();
                    *ex = req.clone();
                    ex.folder = prev_folder;
                    updated = true;
                    break;
                }
            }
            if !updated {
                if st.workspaces.api.collections.is_empty() {
                    st.workspaces.api.collections.push(ApiCollection {
                        id: "col-default".into(), name: "My Collection".into(), tags: Vec::new(), expanded: true, requests: Vec::new(),
                    });
                }
                st.workspaces.api.collections[0].requests.push(req);
            }
            st.workspaces.active_api_request_id = self.active_request_id.clone();
            st.workspaces.save_api();
        });
        cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
        cx.emit(WorkbenchActionEvent::StatusMessage("Saved request to collection".into()));
        cx.notify();
    }

    fn set_env_var(&mut self, key: String, val: String, cx: &mut Context<Self>) {
        self.store.update(cx, |st, _| {
            let eid = st.workspaces.api.active_env_id.clone();
            if let Some(env) = st.workspaces.api.environments.iter_mut().find(|e| Some(&e.id) == eid.as_ref()) {
                if let Some(ex) = env.vars.iter_mut().find(|kv| kv.key == key) {
                    ex.value = val;
                    ex.enabled = true;
                } else {
                    env.vars.push(KvRow { key, value: val, enabled: true, secret: false });
                }
                st.workspaces.save_api();
            }
        });
    }

    fn build_effective_request(&mut self, cx: &mut Context<Self>) -> (String, BTreeMap<String, String>, Option<String>) {
        let mut vars = self.store.read(cx).workspaces.api.effective_vars();
        let mut hdrs = BTreeMap::new();
        self.console_logs.clear();

        let pre = self.pre_editor.read(cx).value().to_string();
        for line in pre.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("log(").and_then(|s| s.strip_suffix(')')) {
                self.console_logs.push(format!("[pre] {}", parse_quoted_arg(rest)));
            } else if let Some(rest) = t.strip_prefix("env.set(").and_then(|s| s.strip_suffix(')')) {
                if let Some((k, v)) = rest.split_once(',') {
                    let kk = parse_quoted_arg(k);
                    let vv = parse_quoted_arg(v);
                    vars.insert(kk.clone(), vv.clone());
                    self.set_env_var(kk, vv, cx);
                }
            } else if let Some(rest) = t.strip_prefix("header.set(").and_then(|s| s.strip_suffix(')')) {
                if let Some((k, v)) = rest.split_once(',') {
                    hdrs.insert(parse_quoted_arg(k), interpolate(&parse_quoted_arg(v), &vars));
                }
            }
        }

        let mut url = interpolate(&self.url_input.read(cx).value(), &vars);
        let active_params: Vec<_> = self.params.iter().filter(|p| p.enabled && !p.key.trim().is_empty()).collect();
        if !active_params.is_empty() {
            let sep = if url.contains('?') { '&' } else { '?' };
            let qs: Vec<String> = active_params
                .into_iter()
                .map(|p| format!("{}={}", interpolate(&p.key, &vars), interpolate(&p.value, &vars)))
                .collect();
            url.push(sep);
            url.push_str(&qs.join("&"));
        }

        for h in &self.headers {
            if h.enabled && !h.key.trim().is_empty() {
                hdrs.insert(interpolate(&h.key, &vars), interpolate(&h.value, &vars));
            }
        }
        match self.auth_mode.as_str() {
            "bearer" => {
                let tok = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                if !tok.is_empty() { hdrs.insert("Authorization".into(), format!("Bearer {tok}")); }
            }
            "basic" => {
                let u = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                let p = interpolate(&self.auth_b_input.read(cx).value(), &vars);
                hdrs.insert("Authorization".into(), format!("Basic {}", base64_encode(format!("{u}:{p}").as_bytes())));
            }
            "apikey" => {
                let name = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                let val = interpolate(&self.auth_b_input.read(cx).value(), &vars);
                if !name.is_empty() { hdrs.insert(name, val); }
            }
            _ => {}
        }

        let raw_body = interpolate(&self.body_editor.read(cx).value(), &vars);
        let body = if raw_body.trim().is_empty() || matches!(self.method.as_str(), "GET" | "HEAD") {
            None
        } else {
            hdrs.entry("Content-Type".into()).or_insert_with(|| "application/json".into());
            Some(raw_body)
        };
        (url, hdrs, body)
    }

    fn run_tests(&mut self, status: u16, ms: u64, body: &str, json_val: Option<&Value>, cx: &mut Context<Self>) {
        self.test_results.clear();
        let script = self.test_editor.read(cx).value().to_string();
        for line in script.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with("//") { continue; }
            if let Some(rest) = t.strip_prefix("log(").and_then(|s| s.strip_suffix(')')) {
                self.console_logs.push(format!("[test] {}", parse_quoted_arg(rest)));
            } else if let Some(rest) = t.strip_prefix("expect status ==").map(str::trim) {
                let want = rest.parse::<u16>().unwrap_or(0);
                self.test_results.push(TestResult { assertion: t.into(), passed: status == want, detail: format!("got {status}") });
            } else if let Some(rest) = t.strip_prefix("expect time <").map(str::trim) {
                let limit = rest.parse::<u64>().unwrap_or(0);
                self.test_results.push(TestResult { assertion: t.into(), passed: ms < limit, detail: format!("{ms} ms") });
            } else if let Some(rest) = t.strip_prefix("expect body contains").map(str::trim) {
                let needle = parse_quoted_arg(rest);
                self.test_results.push(TestResult { assertion: t.into(), passed: body.contains(&needle), detail: if body.contains(&needle) { "matched".into() } else { "not found".into() } });
            } else if let Some(rest) = t.strip_prefix("expect json.") {
                if let Some((path, rhs)) = rest.split_once("==") {
                    let want = parse_quoted_arg(rhs);
                    let got = json_val
                        .and_then(|v| json_path_lookup(v, path.trim()))
                        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                        .unwrap_or_else(|| "<missing>".into());
                    self.test_results.push(TestResult { assertion: t.into(), passed: got == want, detail: format!("got {got}") });
                }
            } else if let Some(rest) = t.strip_prefix("env.set(").and_then(|s| s.strip_suffix(')')) {
                if let Some((k, rhs)) = rest.split_once(',') {
                    let kk = parse_quoted_arg(k);
                    let rhs = rhs.trim();
                    let vv = if let Some(jpath) = rhs.strip_prefix("json.") {
                        json_val.and_then(|v| json_path_lookup(v, jpath)).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_default()
                    } else {
                        parse_quoted_arg(rhs)
                    };
                    self.set_env_var(kk.clone(), vv.clone(), cx);
                    self.console_logs.push(format!("[test] env.set({kk} = {vv})"));
                }
            }
        }
    }

    fn copy_curl(&mut self, cx: &mut Context<Self>) {
        let (url, hdrs, body) = self.build_effective_request(cx);
        let mut parts = vec![format!("curl -X {} '{}'", self.method, url)];
        for (k, v) in hdrs {
            parts.push(format!("-H '{k}: {v}'"));
        }
        if let Some(b) = body {
            parts.push(format!("-d '{}'", b.replace('\'', "'\\''")));
        }
        cx.write_to_clipboard(ClipboardItem::new_string(parts.join(" \\\n  ")));
        cx.emit(WorkbenchActionEvent::StatusMessage("Copied request as cURL".into()));
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_driver = self.store.read(cx).registry.is_enabled("driver-http-rest");
        if !has_driver {
            self.status_line = "HTTP REST Driver required".into();
            self.res_pretty_editor.update(cx, |ed, cx| ed.set_value("// Install 'driver-http-rest' from Extensions to execute live requests.", window, cx));
            cx.emit(WorkbenchActionEvent::StatusMessage("Install HTTP REST Driver (driver-http-rest) first".into()));
            cx.notify();
            return;
        }
        self.url_sug_open = false;
        let (url, hdrs, body) = self.build_effective_request(cx);
        match http_request(&self.method, &url, &hdrs, body.as_deref()) {
            Ok(out) => {
                self.res_status = Some(out.status);
                self.res_ms = out.elapsed_ms;
                self.res_bytes = out.body.len();
                self.res_headers = out.headers.into_iter().collect();
                let json_val = serde_json::from_str::<Value>(&out.body).ok();
                let pretty = json_val.as_ref().and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or_else(|| out.body.clone());
                self.run_tests(out.status, out.elapsed_ms, &out.body, json_val.as_ref(), cx);
                let pass_n = self.test_results.iter().filter(|r| r.passed).count();
                let tot_n = self.test_results.len();
                self.status_line = if tot_n > 0 {
                    format!("{} · {} ms · {} B · Tests {pass_n}/{tot_n}", out.status, out.elapsed_ms, out.body.len())
                } else {
                    format!("{} · {} ms · {} B", out.status, out.elapsed_ms, out.body.len())
                };
                self.res_pretty_editor.update(cx, |ed, cx| ed.set_value(pretty, window, cx));
                self.res_raw_editor.update(cx, |ed, cx| ed.set_value(out.body, window, cx));
                let entry = HistoryEntry {
                    method: self.method.clone(),
                    url: url.clone(),
                    status: out.status,
                    elapsed_ms: out.elapsed_ms,
                    at: chrono::Local::now().format("%H:%M:%S").to_string(),
                };
                self.store.update(cx, |st, cx| {
                    st.workspaces.api.history.insert(0, entry);
                    st.workspaces.api.history.truncate(60);
                    st.workspaces.save_api();
                    st.push_log(format!("HTTP {} {} -> {} ({} ms)", self.method, url, out.status, out.elapsed_ms));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
                cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
            }
            Err(e) => {
                self.res_status = None;
                self.status_line = format!("Error: {e}");
                self.res_pretty_editor.update(cx, |ed, cx| ed.set_value(format!("{e}"), window, cx));
            }
        }
        cx.notify();
    }
}

impl EventEmitter<PanelEvent> for ApiClientPanel {}
impl EventEmitter<WorkbenchActionEvent> for ApiClientPanel {}
impl Focusable for ApiClientPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for ApiClientPanel {
    fn panel_name(&self) -> &'static str { "api_client" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for ApiClientPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("API Client".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Globe, "API Client")
    }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for ApiClientPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (has_driver, http_manifest, density, radius_px, env_vars, saved_urls, all_tags, active_env_name) = {
            let st = self.store.read(cx);
            let ename = st.workspaces.api.active_env_id.as_ref().and_then(|id| st.workspaces.api.environments.iter().find(|e| &e.id == id)).map(|e| e.name.clone()).unwrap_or_else(|| "No Env".into());
            (
                st.registry.is_enabled("driver-http-rest"),
                st.find_catalog_manifest("driver-http-rest"),
                st.prefs.density,
                st.prefs.radius_px,
                st.workspaces.api.effective_vars(),
                st.workspaces.api.all_request_urls(),
                st.workspaces.tags.tags.clone(),
                ename,
            )
        };
        let ctrl_sz = control_size(density);
        let ctrl_r = px(control_radius(radius_px));
        let body_bg = cx.theme().tab_active;
        let bar_bg = cx.theme().tab_bar;
        let border = cx.theme().border;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let warn = cx.theme().warning;
        let mono = cx.theme().mono_font_family.clone();

        let url_raw = self.url_input.read(cx).value().to_string();
        let url_sugs: Vec<Suggestion> = if self.url_sug_open {
            api_url_suggestions(&url_raw, &env_vars, &saved_urls, 8)
        } else {
            Vec::new()
        };

        let kv_key_raw = self.kv_key_input.read(cx).value().to_string();
        let kv_val_raw = self.kv_val_input.read(cx).value().to_string();
        let kv_sugs: Vec<Suggestion> = if self.req_tab == "headers" {
            match self.kv_sug_target {
                Some("key") => http_header_name_suggestions(&kv_key_raw, 8),
                Some("val") => http_header_value_suggestions(&kv_key_raw, &kv_val_raw, &env_vars, 8),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        let kv_editor = |rows: &[KvRow], is_params: bool, cx: &mut Context<Self>| -> AnyElement {
            let list = rows.to_vec();
            let sugs = kv_sugs.clone();
            let sug_tgt = self.kv_sug_target;
            let key_in = self.kv_key_input.clone();
            let val_in = self.kv_val_input.clone();
            v_flex().id(if is_params { "api-params-ed" } else { "api-hdrs-ed" }).size_full().overflow_y_scroll().p_2p5().gap_1p5()
                .children(list.into_iter().enumerate().map(|(ix, kv)| {
                    h_flex().px_2().py_1().gap_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border.opacity(0.4)).justify_between().items_center()
                        .child(div().text_xs().font_family(mono.clone()).text_color(if kv.enabled { fg } else { muted }).truncate().child(format!("{} : {}", kv.key, kv.value)))
                        .child(h_flex().gap_1()
                            .child(Button::new(SharedString::from(format!("kv-tog-{is_params}-{ix}"))).label(if kv.enabled { "on" } else { "off" }).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                let target = if is_params { &mut this.params } else { &mut this.headers };
                                if let Some(r) = target.get_mut(ix) { r.enabled = !r.enabled; }
                                cx.notify();
                            })))
                            .child(Button::new(SharedString::from(format!("kv-rm-{is_params}-{ix}"))).icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                let target = if is_params { &mut this.params } else { &mut this.headers };
                                if ix < target.len() { target.remove(ix); }
                                cx.notify();
                            }))))
                }))
                .child(h_flex().gap_1p5()
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.kv_key_input).appearance(false).focus_bordered(false).xsmall()))
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.kv_val_input).appearance(false).focus_bordered(false).xsmall()))
                    .child(Button::new(if is_params { "kv-add-p" } else { "kv-add-h" }).icon(LucideIcon::Plus).label("Add").outline().xsmall().on_click(cx.listener(move |this, _, window, cx| {
                        let k = this.kv_key_input.read(cx).value().trim().to_string();
                        let v = this.kv_val_input.read(cx).value().to_string();
                        if !k.is_empty() {
                            let target = if is_params { &mut this.params } else { &mut this.headers };
                            target.push(KvRow { key: k, value: v, enabled: true, secret: false });
                            this.kv_key_input.update(cx, |i, cx| i.set_value("", window, cx));
                            this.kv_val_input.update(cx, |i, cx| i.set_value("", window, cx));
                            this.kv_sug_target = None;
                            cx.notify();
                        }
                    }))))
                .when(!sugs.is_empty(), |el| {
                    el.child(render_suggestion_list("api-kv-sug", &sugs, 0, ctrl_r, cx, move |ins, window, cx| {
                        if sug_tgt == Some("key") {
                            key_in.update(cx, |i, cx| i.set_value(ins.clone(), window, cx));
                        } else {
                            val_in.update(cx, |i, cx| i.set_value(ins.clone(), window, cx));
                        }
                    }))
                })
                .into_any_element()
        };

        let req_body_el: AnyElement = match self.req_tab {
            "params" => kv_editor(&self.params.clone(), true, cx),
            "headers" => kv_editor(&self.headers.clone(), false, cx),
            "auth" => v_flex().size_full().p_3().gap_2p5()
                .child(h_flex().gap_1p5().children([("none", "None"), ("bearer", "Bearer"), ("basic", "Basic"), ("apikey", "API Key")].into_iter().map(|(m, l)| {
                    let act = self.auth_mode == m;
                    Button::new(SharedString::from(format!("api-auth-{m}"))).label(l).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                        .on_click(cx.listener(move |this, _, _, cx| { this.auth_mode = m.into(); cx.notify(); }))
                })))
                .when(self.auth_mode == "bearer", |el| el.child(v_flex().gap_1().child(div().text_xs().text_color(muted).child("Bearer Token (supports {{token}})")).child(div().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.auth_a_input).appearance(false).focus_bordered(false).small()))))
                .when(self.auth_mode == "basic", |el| el.child(h_flex().gap_2()
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.auth_a_input).appearance(false).focus_bordered(false).small()))
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.auth_b_input).appearance(false).focus_bordered(false).small()))))
                .when(self.auth_mode == "apikey", |el| el.child(h_flex().gap_2()
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.auth_a_input).appearance(false).focus_bordered(false).small()))
                    .child(div().flex_1().px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.auth_b_input).appearance(false).focus_bordered(false).small()))))
                .into_any_element(),
            "pre" => v_flex().size_full()
                .child(div().px_3().py_1().text_xs().text_color(muted).child("Commands: env.set(\"k\",\"v\") · header.set(\"k\",\"v\") · log(\"msg\")"))
                .child(div().flex_1().min_h_0().child(Editor::new(&self.pre_editor).size_full().bordered(false)))
                .into_any_element(),
            "tests" => v_flex().size_full()
                .child(div().px_3().py_1().text_xs().text_color(muted).child("Assertions: expect status == 200 · expect json.key == \"val\" · expect body contains \"txt\" · expect time < 2000 · env.set(\"k\", json.key)"))
                .child(div().flex_1().min_h_0().child(Editor::new(&self.test_editor).size_full().bordered(false)))
                .into_any_element(),
            _ => div().size_full().child(Editor::new(&self.body_editor).size_full().bordered(false)).into_any_element(),
        };

        let res_body_el: AnyElement = match self.res_tab {
            "raw" => div().size_full().child(Editor::new(&self.res_raw_editor).size_full().readonly(true).bordered(false)).into_any_element(),
            "headers" => v_flex().id("api-rhdrs").size_full().overflow_y_scroll().p_3().gap_1()
                .children(self.res_headers.iter().map(|(k, v)| {
                    h_flex().gap_2().text_xs().font_family(mono.clone())
                        .child(div().w(px(190.)).flex_none().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(k.clone()))
                        .child(div().flex_1().text_color(muted).truncate().child(v.clone()))
                }))
                .into_any_element(),
            "tests" => v_flex().id("api-rtests").size_full().overflow_y_scroll().p_3().gap_1p5()
                .when(self.test_results.is_empty(), |el| el.child(div().text_xs().text_color(muted).child("No test assertions executed yet. Add assertions in the Tests tab and click Send.")))
                .children(self.test_results.iter().map(|r| {
                    h_flex().px_2p5().py_1p5().gap_2().rounded(ctrl_r).bg(if r.passed { cx.theme().success.opacity(0.12) } else { cx.theme().danger.opacity(0.12) }).items_center().justify_between()
                        .child(h_flex().gap_2().items_center()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(if r.passed { cx.theme().success } else { cx.theme().danger }).child(if r.passed { "PASS" } else { "FAIL" }))
                            .child(div().text_xs().font_family(mono.clone()).text_color(fg).child(r.assertion.clone())))
                        .child(div().text_xs().text_color(muted).child(r.detail.clone()))
                }))
                .into_any_element(),
            "console" => v_flex().id("api-rcon").size_full().overflow_y_scroll().p_3().gap_1()
                .when(self.console_logs.is_empty(), |el| el.child(div().text_xs().text_color(muted).child("Script console output appears here.")))
                .children(self.console_logs.iter().map(|l| div().text_xs().font_family(mono.clone()).text_color(fg).child(l.clone())))
                .into_any_element(),
            _ => div().size_full().child(Editor::new(&self.res_pretty_editor).size_full().readonly(true).bordered(false)).into_any_element(),
        };

        let url_in_cb = self.url_input.clone();
        v_flex()
            .id("api-studio-root")
            .relative()
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let m = ev.keystroke.modifiers;
                if (m.platform || m.control) && ev.keystroke.key == "enter" {
                    this.send(window, cx);
                    cx.stop_propagation();
                } else if (m.platform || m.control) && ev.keystroke.key == "s" {
                    this.save_current_request(cx);
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" && this.url_sug_open {
                    this.url_sug_open = false;
                    cx.notify();
                }
            }))
            .when(!has_driver, |el| {
                el.child(
                    h_flex().px_3().py_1p5().gap_2().bg(bar_bg).items_center().justify_between()
                        .child(h_flex().gap_2().items_center()
                            .child(Icon::new(LucideIcon::TriangleAlert).small().text_color(warn))
                            .child(div().text_xs().text_color(fg).child("Install 'driver-http-rest' to execute live HTTP requests.")))
                        .when_some(http_manifest.clone(), |row, m| {
                            row.child(Button::new("api-inst-drv").icon(LucideIcon::Download).label("Install HTTP Driver").primary().xsmall().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::InstallPackage(m.clone())))))
                        }),
                )
            })
            // Request name, assigned tags, env indicator & Save/cURL
            .child(
                h_flex().px_3().pt_2().gap_2().items_center().justify_between().flex_wrap()
                    .child(
                        h_flex().gap_2().items_center().flex_wrap()
                            .child(div().w(px(250.)).px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input.opacity(0.6)).child(Input::new(&self.req_name_input).appearance(false).focus_bordered(false).xsmall()))
                            .children(self.req_tags.iter().filter_map(|tid| all_tags.iter().find(|t| &t.id == tid)).map(|t| {
                                let c = parse_hex_color(&t.color).unwrap_or(muted);
                                div().px_1p5().py_0p5().rounded(ctrl_r).bg(c.opacity(0.18)).border_1().border_color(c.opacity(0.5)).text_xs().text_color(c).child(t.name.clone())
                            }))
                            .child(Button::new("api-tag-pick").icon(LucideIcon::Tag).label("Tags").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| { this.tag_picker_open = !this.tag_picker_open; cx.notify(); }))),
                    )
                    .child(h_flex().gap_2().items_center()
                        .child(div().px_2().py_0p5().rounded(ctrl_r).bg(bar_bg).border_1().border_color(border.opacity(0.5)).text_xs().text_color(muted).child(format!("Env: {active_env_name}")))
                        .child(Button::new("api-save").icon(LucideIcon::Save).label("Save").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.save_current_request(cx))))
                        .child(Button::new("api-curl").icon(LucideIcon::Copy).label("cURL").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.copy_curl(cx))))),
            )
            .when(self.tag_picker_open, |el| {
                el.child(h_flex().px_3().pt_1p5().gap_1p5().flex_wrap().children(all_tags.into_iter().map(|t| {
                    let tid = t.id.clone();
                    let active = self.req_tags.contains(&tid);
                    let c = parse_hex_color(&t.color).unwrap_or(muted);
                    div().id(SharedString::from(format!("api-tp-{tid}"))).px_2().py_0p5().rounded(ctrl_r).cursor_pointer()
                        .bg(c.opacity(if active { 0.32 } else { 0.12 })).border_1().border_color(c.opacity(if active { 0.9 } else { 0.35 }))
                        .text_xs().text_color(c)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(pos) = this.req_tags.iter().position(|x| x == &tid) { this.req_tags.remove(pos); }
                            else { this.req_tags.push(tid.clone()); }
                            if let Some(rid) = this.active_request_id.clone() {
                                this.store.update(cx, |st, _| st.workspaces.toggle_request_tag(&rid, &tid));
                                cx.emit(WorkbenchActionEvent::ApiWorkspaceChanged);
                            }
                            cx.notify();
                        }))
                        .child(format!("{} {}", if active { "✓" } else { "+" }, t.name))
                })))
            })
            // Method + URL (with autosuggest) + Send
            .child(
                v_flex().px_3().py_2().gap_1()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(
                                Button::new("api-method")
                                    .label(self.method.clone())
                                    .tooltip("Cycle HTTP method")
                                    .outline()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.method = match this.method.as_str() {
                                            "GET" => "POST", "POST" => "PUT", "PUT" => "PATCH",
                                            "PATCH" => "DELETE", "DELETE" => "HEAD", "HEAD" => "OPTIONS", _ => "GET",
                                        }.into();
                                        cx.notify();
                                    })),
                            )
                            .child(div().flex_1().min_w(px(180.)).px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.url_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                            .child(Button::new("api-url-sug-btn").icon(LucideIcon::Sparkles).tooltip("Show URL & {{variable}} suggestions").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                this.url_sug_open = !this.url_sug_open;
                                cx.notify();
                            })))
                            .child(Button::new("api-send").icon(LucideIcon::Play).label("Send").primary().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))),
                    )
                    .when(!url_sugs.is_empty(), |el| {
                        el.child(render_suggestion_list("api-url-sug", &url_sugs, self.url_sug_ix, ctrl_r, cx, move |ins, window, cx| {
                            url_in_cb.update(cx, |i, cx| i.set_value(ins.clone(), window, cx));
                        }))
                    }),
            )
            // Split: Request Tabs / Response Tabs (100% full width!)
            .child(
                div().flex_1().min_h_0().size_full().child(
                    v_resizable("api-studio-split")
                        .with_handle_appearance(std::rc::Rc::new(|handle, _, cx| {
                            let active = !matches!(handle.state(), gpui_kit::base::ResizeHandleState::Idle);
                            Some(div().flex_none().w_full().h(px(6.)).mt(px(-3.)).mb(px(-3.)).cursor_row_resize().flex().items_center().child(div().w_full().h(px(if active { 2.0 } else { 0.0 })).bg(cx.theme().ring)).into_any_element())
                        }))
                        .child(
                            resizable_panel().size(px(210.)).size_range(px(100.)..px(500.)).child(
                                v_flex().size_full()
                                    .child(h_flex().px_3().py_1().gap_1().bg(bar_bg).children([("params", "Params"), ("headers", "Headers"), ("auth", "Auth"), ("body", "Body"), ("pre", "Pre-req"), ("tests", "Tests")].into_iter().map(|(k, lbl)| {
                                        let act = self.req_tab == k;
                                        Button::new(SharedString::from(format!("api-rt-{k}"))).label(lbl).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                                            .on_click(cx.listener(move |this, _, _, cx| { this.req_tab = k; cx.notify(); }))
                                    })))
                                    .child(div().flex_1().min_h_0().child(req_body_el)),
                            ),
                        )
                        .child(
                            resizable_panel().child(
                                v_flex().size_full()
                                    .child(h_flex().px_3().py_1().gap_2().bg(bar_bg).items_center().justify_between()
                                        .child(h_flex().gap_1().children([("pretty", "Pretty"), ("raw", "Raw"), ("headers", "Headers"), ("tests", "Tests"), ("console", "Console")].into_iter().map(|(k, lbl)| {
                                            let act = self.res_tab == k;
                                            Button::new(SharedString::from(format!("api-res-{k}"))).label(lbl).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                                                .on_click(cx.listener(move |this, _, _, cx| { this.res_tab = k; cx.notify(); }))
                                        })))
                                        .child(div().text_xs().font_family(mono.clone()).text_color(match self.res_status {
                                            Some(200..=299) => cx.theme().success,
                                            Some(400..=599) => cx.theme().danger,
                                            _ => muted,
                                        }).child(self.status_line.clone())))
                                    .child(div().flex_1().min_h_0().child(res_body_el)),
                            ),
                        ),
                ),
            )
    }
}
