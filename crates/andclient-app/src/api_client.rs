//! Full API Client Studio: Collections, Environments with `{{variable}}` interpolation,
//! Query Params, Headers, Auth (None/Bearer/Basic/API Key), Body, Pre-request & Test Scripts,
//! Request History, cURL export, and Pretty/Raw/Headers/Tests/Console response viewer.

use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{WorkbenchStore, control_radius, control_size};
use andclient_core::{config_dir, load_json, save_json};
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
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KvRow {
    pub key: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool { true }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ApiAuth {
    pub mode: String, // "none" | "bearer" | "basic" | "apikey"
    pub token: String,
    pub username: String,
    pub password: String,
    pub header_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedRequest {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<KvRow>,
    #[serde(default)]
    pub headers: Vec<KvRow>,
    #[serde(default)]
    pub auth: ApiAuth,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub pre_script: String,
    #[serde(default)]
    pub test_script: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiCollection {
    pub id: String,
    pub name: String,
    pub requests: Vec<SavedRequest>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiEnv {
    pub id: String,
    pub name: String,
    pub vars: Vec<KvRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub elapsed_ms: u64,
    pub at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiWorkspace {
    pub collections: Vec<ApiCollection>,
    pub environments: Vec<ApiEnv>,
    pub active_env_id: Option<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

impl Default for ApiWorkspace {
    fn default() -> Self {
        Self {
            collections: vec![ApiCollection {
                id: "col-platform".into(),
                name: "andclient Platform".into(),
                requests: vec![
                    SavedRequest {
                        id: "req-health".into(),
                        name: "Health Check".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/health".into(),
                        params: Vec::new(),
                        headers: vec![KvRow { key: "Accept".into(), value: "application/json".into(), enabled: true }],
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: "log(\"Checking platform health...\")".into(),
                        test_script: "expect status == 200\nexpect time < 5000".into(),
                    },
                    SavedRequest {
                        id: "req-stats".into(),
                        name: "Platform Stats".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/stats".into(),
                        params: Vec::new(),
                        headers: vec![KvRow { key: "Accept".into(), value: "application/json".into(), enabled: true }],
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: String::new(),
                        test_script: "expect status == 200\nexpect body contains \"packages\"".into(),
                    },
                    SavedRequest {
                        id: "req-registry".into(),
                        name: "Marketplace Registry".into(),
                        method: "GET".into(),
                        url: "{{baseUrl}}/api/v1/marketplace/registry.json".into(),
                        params: Vec::new(),
                        headers: Vec::new(),
                        auth: ApiAuth { mode: "none".into(), ..Default::default() },
                        body: String::new(),
                        pre_script: String::new(),
                        test_script: "expect status == 200\nexpect body contains \"driver-sqlite\"".into(),
                    },
                ],
            }],
            environments: vec![
                ApiEnv {
                    id: "env-prod".into(),
                    name: "Production".into(),
                    vars: vec![KvRow { key: "baseUrl".into(), value: "https://aaclient.cc.cd".into(), enabled: true }],
                },
                ApiEnv {
                    id: "env-local".into(),
                    name: "Local".into(),
                    vars: vec![KvRow { key: "baseUrl".into(), value: "http://127.0.0.1:8787".into(), enabled: true }],
                },
            ],
            active_env_id: Some("env-prod".into()),
            history: Vec::new(),
        }
    }
}

fn api_workspace_path() -> std::path::PathBuf {
    config_dir().join("api_workspace.json")
}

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

#[derive(Clone, Debug)]
struct TestResult {
    assertion: String,
    passed: bool,
    detail: String,
}

pub struct ApiClientPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    workspace: ApiWorkspace,
    active_request_id: Option<String>,
    side_tab: &'static str, // "collections" | "history" | "env"
    req_tab: &'static str,  // "params" | "headers" | "auth" | "body" | "pre" | "tests"
    res_tab: &'static str,  // "pretty" | "raw" | "headers" | "tests" | "console"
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
        let workspace: ApiWorkspace = load_json(&api_workspace_path()).unwrap_or_default();
        let first_req = workspace.collections.first().and_then(|c| c.requests.first()).cloned();
        let (init_id, init_name, init_method, init_url, init_params, init_headers, init_auth, init_body, init_pre, init_test) =
            if let Some(r) = first_req {
                (Some(r.id), r.name, r.method, r.url, r.params, r.headers, r.auth, r.body, r.pre_script, r.test_script)
            } else {
                (None, "Untitled Request".into(), "GET".into(), "https://aaclient.cc.cd/api/v1/stats".into(), Vec::new(), Vec::new(), ApiAuth { mode: "none".into(), ..Default::default() }, String::new(), String::new(), String::new())
            };

        let url_input = cx.new(|cx| InputState::new(window, cx).default_value(init_url).placeholder("{{baseUrl}}/api/v1/..."));
        let req_name_input = cx.new(|cx| InputState::new(window, cx).default_value(init_name).placeholder("Request name"));
        let kv_key_input = cx.new(|cx| InputState::new(window, cx).placeholder("key"));
        let kv_val_input = cx.new(|cx| InputState::new(window, cx).placeholder("value"));
        let auth_a_input = cx.new(|cx| InputState::new(window, cx).default_value(init_auth.token.clone()).placeholder("token / username / header"));
        let auth_b_input = cx.new(|cx| InputState::new(window, cx).default_value(init_auth.password.clone()).placeholder("password / key value"));
        let body_editor = cx.new(|cx| EditorState::new(window, cx).language("json").line_number(true).default_value(init_body));
        let pre_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).default_value(init_pre));
        let test_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true).default_value(init_test));
        let res_pretty_editor = cx.new(|cx| EditorState::new(window, cx).language("json").line_number(true).default_value("// Press Send (Cmd+Enter) to execute the request"));
        let res_raw_editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));

        let sub_url = cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.send(window, cx);
            }
        });

        Self {
            focus_handle: cx.focus_handle(),
            store,
            workspace,
            active_request_id: init_id,
            side_tab: "collections",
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
            res_headers: BTreeMap::new(),
            res_status: None,
            res_ms: 0,
            res_bytes: 0,
            test_results: Vec::new(),
            console_logs: Vec::new(),
            status_line: "Ready".into(),
            _subs: vec![sub_url],
        }
    }

    fn save_workspace(&self) {
        let _ = save_json(&api_workspace_path(), &self.workspace);
    }

    fn active_env_vars(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        if let Some(id) = &self.workspace.active_env_id {
            if let Some(env) = self.workspace.environments.iter().find(|e| &e.id == id) {
                for kv in &env.vars {
                    if kv.enabled && !kv.key.trim().is_empty() {
                        map.insert(kv.key.trim().to_string(), kv.value.clone());
                    }
                }
            }
        }
        map
    }

    fn load_request(&mut self, r: &SavedRequest, window: &mut Window, cx: &mut Context<Self>) {
        self.active_request_id = Some(r.id.clone());
        self.method = r.method.clone();
        self.params = r.params.clone();
        self.headers = r.headers.clone();
        self.auth_mode = if r.auth.mode.is_empty() { "none".into() } else { r.auth.mode.clone() };
        self.url_input.update(cx, |i, cx| i.set_value(r.url.clone(), window, cx));
        self.req_name_input.update(cx, |i, cx| i.set_value(r.name.clone(), window, cx));
        self.auth_a_input.update(cx, |i, cx| i.set_value(if r.auth.mode == "basic" { r.auth.username.clone() } else if r.auth.mode == "apikey" { r.auth.header_name.clone() } else { r.auth.token.clone() }, window, cx));
        self.auth_b_input.update(cx, |i, cx| i.set_value(if r.auth.mode == "basic" { r.auth.password.clone() } else { r.auth.token.clone() }, window, cx));
        self.body_editor.update(cx, |e, cx| e.set_value(r.body.clone(), window, cx));
        self.pre_editor.update(cx, |e, cx| e.set_value(r.pre_script.clone(), window, cx));
        self.test_editor.update(cx, |e, cx| e.set_value(r.test_script.clone(), window, cx));
        cx.notify();
    }

    fn save_current_request(&mut self, cx: &mut Context<Self>) {
        let name = self.req_name_input.read(cx).value().trim().to_string();
        let req = SavedRequest {
            id: self.active_request_id.clone().unwrap_or_else(|| format!("req-{}", uuid::Uuid::new_v4().simple())),
            name: if name.is_empty() { "Untitled Request".into() } else { name },
            method: self.method.clone(),
            url: self.url_input.read(cx).value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            auth: ApiAuth {
                mode: self.auth_mode.clone(),
                token: if self.auth_mode == "bearer" { self.auth_a_input.read(cx).value().to_string() } else { self.auth_b_input.read(cx).value().to_string() },
                username: if self.auth_mode == "basic" { self.auth_a_input.read(cx).value().to_string() } else { String::new() },
                password: if self.auth_mode == "basic" { self.auth_b_input.read(cx).value().to_string() } else { String::new() },
                header_name: if self.auth_mode == "apikey" { self.auth_a_input.read(cx).value().to_string() } else { String::new() },
            },
            body: self.body_editor.read(cx).value().to_string(),
            pre_script: self.pre_editor.read(cx).value().to_string(),
            test_script: self.test_editor.read(cx).value().to_string(),
        };
        if self.workspace.collections.is_empty() {
            self.workspace.collections.push(ApiCollection {
                id: format!("col-{}", uuid::Uuid::new_v4().simple()),
                name: "Default Collection".into(),
                requests: Vec::new(),
            });
        }
        let mut updated = false;
        for col in &mut self.workspace.collections {
            if let Some(slot) = col.requests.iter_mut().find(|r| r.id == req.id) {
                *slot = req.clone();
                updated = true;
                break;
            }
        }
        if !updated {
            self.workspace.collections[0].requests.push(req.clone());
        }
        self.active_request_id = Some(req.id);
        self.save_workspace();
        self.status_line = "Saved to collection".into();
        cx.emit(WorkbenchActionEvent::StatusMessage("Saved API request".into()));
        cx.notify();
    }

    fn build_effective_request(&mut self, cx: &App) -> (String, BTreeMap<String, String>, Option<String>) {
        let mut vars = self.active_env_vars();
        let mut hdrs = BTreeMap::new();
        for kv in &self.headers {
            if kv.enabled && !kv.key.trim().is_empty() {
                hdrs.insert(interpolate(&kv.key, &vars), interpolate(&kv.value, &vars));
            }
        }
        self.console_logs.clear();
        // Run pre-request script lines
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
                    self.set_env_var(kk, vv);
                }
            } else if let Some(rest) = t.strip_prefix("header.set(").and_then(|s| s.strip_suffix(')')) {
                if let Some((k, v)) = rest.split_once(',') {
                    hdrs.insert(parse_quoted_arg(k), interpolate(&parse_quoted_arg(v), &vars));
                }
            }
        }
        match self.auth_mode.as_str() {
            "bearer" => {
                let tok = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                if !tok.is_empty() {
                    hdrs.insert("Authorization".into(), format!("Bearer {tok}"));
                }
            }
            "basic" => {
                let u = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                let p = interpolate(&self.auth_b_input.read(cx).value(), &vars);
                hdrs.insert("Authorization".into(), format!("Basic {}", base64_encode(format!("{u}:{p}").as_bytes())));
            }
            "apikey" => {
                let hn = interpolate(&self.auth_a_input.read(cx).value(), &vars);
                let hv = interpolate(&self.auth_b_input.read(cx).value(), &vars);
                if !hn.is_empty() {
                    hdrs.insert(hn, hv);
                }
            }
            _ => {}
        }

        let mut url = interpolate(&self.url_input.read(cx).value(), &vars);
        let qs: Vec<String> = self
            .params
            .iter()
            .filter(|kv| kv.enabled && !kv.key.trim().is_empty())
            .map(|kv| format!("{}={}", interpolate(&kv.key, &vars), interpolate(&kv.value, &vars)))
            .collect();
        if !qs.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&qs.join("&"));
        }

        let body_raw = interpolate(&self.body_editor.read(cx).value(), &vars);
        let body = if body_raw.trim().is_empty() || matches!(self.method.as_str(), "GET" | "HEAD") {
            None
        } else {
            if !hdrs.contains_key("Content-Type") {
                hdrs.insert("Content-Type".into(), "application/json".into());
            }
            Some(body_raw)
        };
        (url, hdrs, body)
    }

    fn set_env_var(&mut self, key: String, value: String) {
        let env_id = self.workspace.active_env_id.clone().or_else(|| self.workspace.environments.first().map(|e| e.id.clone()));
        let Some(eid) = env_id else { return };
        if let Some(env) = self.workspace.environments.iter_mut().find(|e| e.id == eid) {
            if let Some(slot) = env.vars.iter_mut().find(|v| v.key == key) {
                slot.value = value;
                slot.enabled = true;
            } else {
                env.vars.push(KvRow { key, value, enabled: true });
            }
        }
    }

    fn evaluate_tests(&mut self, status: u16, elapsed_ms: u64, body: &str, json_val: Option<&Value>, cx: &App) {
        self.test_results.clear();
        let script = self.test_editor.read(cx).value().to_string();
        for line in script.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with("//") {
                continue;
            }
            if let Some(rest) = t.strip_prefix("log(").and_then(|s| s.strip_suffix(')')) {
                self.console_logs.push(format!("[test] {}", parse_quoted_arg(rest)));
                continue;
            }
            if let Some(rest) = t.strip_prefix("env.set(").and_then(|s| s.strip_suffix(')')) {
                if let Some((k, v)) = rest.split_once(',') {
                    let kk = parse_quoted_arg(k);
                    let expr = v.trim();
                    let resolved = if let Some(path) = expr.strip_prefix("json.") {
                        json_val.and_then(|jv| json_path_lookup(jv, path)).map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).unwrap_or_default()
                    } else {
                        parse_quoted_arg(expr)
                    };
                    self.set_env_var(kk.clone(), resolved.clone());
                    self.console_logs.push(format!("[env] {kk} = {resolved}"));
                }
                continue;
            }
            if let Some(expr) = t.strip_prefix("expect ") {
                if let Some(rhs) = expr.strip_prefix("status ==").map(str::trim) {
                    let exp = rhs.parse::<u16>().unwrap_or(0);
                    self.test_results.push(TestResult { assertion: t.into(), passed: status == exp, detail: format!("got {status}") });
                } else if let Some(rhs) = expr.strip_prefix("time <").map(str::trim) {
                    let exp = rhs.parse::<u64>().unwrap_or(0);
                    self.test_results.push(TestResult { assertion: t.into(), passed: elapsed_ms < exp, detail: format!("got {elapsed_ms} ms") });
                } else if let Some(rhs) = expr.strip_prefix("body contains").map(str::trim) {
                    let needle = parse_quoted_arg(rhs);
                    self.test_results.push(TestResult { assertion: t.into(), passed: body.contains(&needle), detail: if body.contains(&needle) { "matched".into() } else { format!("missing '{needle}'") } });
                } else if let Some(rest) = expr.strip_prefix("json.") {
                    if let Some((path, rhs)) = rest.split_once("==") {
                        let exp = parse_quoted_arg(rhs);
                        let actual = json_val.and_then(|jv| json_path_lookup(jv, path.trim())).map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_else(|| "<missing>".into());
                        self.test_results.push(TestResult { assertion: t.into(), passed: actual == exp, detail: format!("got '{actual}'") });
                    }
                }
            }
        }
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store.read(cx).registry.is_enabled("driver-http-rest") {
            self.status_line = "HTTP REST Driver required".into();
            self.res_pretty_editor.update(cx, |ed, cx| ed.set_value("// Install 'driver-http-rest' from Extensions to execute live requests.", window, cx));
            cx.emit(WorkbenchActionEvent::StatusMessage("Install HTTP REST Driver first".into()));
            cx.notify();
            return;
        }
        let (url, hdrs, body) = self.build_effective_request(cx);
        match http_request(&self.method, &url, &hdrs, body.as_deref()) {
            Ok(out) => {
                self.res_status = Some(out.status);
                self.res_ms = out.elapsed_ms;
                self.res_bytes = out.body.len();
                self.res_headers = out.headers;
                let json_val = serde_json::from_str::<Value>(&out.body).ok();
                let pretty = json_val.as_ref().and_then(|v| serde_json::to_string_pretty(v).ok()).unwrap_or_else(|| out.body.clone());
                self.evaluate_tests(out.status, out.elapsed_ms, &out.body, json_val.as_ref(), cx);
                let passed = self.test_results.iter().filter(|r| r.passed).count();
                let total_t = self.test_results.len();
                self.status_line = if total_t > 0 {
                    format!("HTTP {} · {} ms · {} B · tests {passed}/{total_t}", out.status, out.elapsed_ms, out.body.len())
                } else {
                    format!("HTTP {} · {} ms · {} B", out.status, out.elapsed_ms, out.body.len())
                };
                self.res_pretty_editor.update(cx, |ed, cx| ed.set_value(pretty, window, cx));
                self.res_raw_editor.update(cx, |ed, cx| ed.set_value(out.body, window, cx));
                self.workspace.history.insert(0, HistoryEntry {
                    method: self.method.clone(),
                    url: url.clone(),
                    status: out.status,
                    elapsed_ms: out.elapsed_ms,
                    at: chrono::Utc::now().format("%H:%M:%S").to_string(),
                });
                self.workspace.history.truncate(50);
                self.save_workspace();
                self.store.update(cx, |st, cx| {
                    st.push_log(format!("HTTP {} {} -> {} ({} ms)", self.method, url, out.status, out.elapsed_ms));
                    cx.notify();
                });
                cx.emit(WorkbenchActionEvent::LogsUpdated);
            }
            Err(e) => {
                self.res_status = None;
                self.status_line = format!("Error: {e}");
                self.res_pretty_editor.update(cx, |ed, cx| ed.set_value(format!("{e}"), window, cx));
            }
        }
        cx.notify();
    }

    fn copy_curl(&mut self, cx: &mut Context<Self>) {
        let (url, hdrs, body) = self.build_effective_request(cx);
        let mut parts = vec![format!("curl -X {} '{}'", self.method, url.replace('\'', "'\\''"))];
        for (k, v) in hdrs {
            parts.push(format!("-H '{}: {}'", k, v.replace('\'', "'\\''")));
        }
        if let Some(b) = body {
            parts.push(format!("-d '{}'", b.replace('\'', "'\\''")));
        }
        cx.write_to_clipboard(ClipboardItem::new_string(parts.join(" \\\n  ")));
        cx.emit(WorkbenchActionEvent::StatusMessage("Copied cURL command".into()));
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
        let (has_driver, http_manifest, density, radius_px) = {
            let st = self.store.read(cx);
            (st.registry.is_enabled("driver-http-rest"), st.find_catalog_manifest("driver-http-rest"), st.prefs.density, st.prefs.radius_px)
        };
        let ctrl_sz = control_size(density);
        let ctrl_r = px(control_radius(radius_px));
        let body_bg = cx.theme().tab_active;
        let bar_bg = cx.theme().tab_bar;
        let border = cx.theme().border;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let ring = cx.theme().ring;
        let sel_bg = cx.theme().list_active;
        let warn = cx.theme().warning;
        let mono = cx.theme().mono_font_family.clone();

        let method_color = |m: &str| match m {
            "GET" => cx.theme().success,
            "POST" => cx.theme().warning,
            "PUT" | "PATCH" => Hsla::from(rgba(0x60a5faff)),
            "DELETE" => cx.theme().danger,
            _ => muted,
        };

        let active_env_name = self.workspace.active_env_id.as_ref().and_then(|id| self.workspace.environments.iter().find(|e| &e.id == id)).map(|e| e.name.clone()).unwrap_or_else(|| "No Env".into());

        // Left Sidebar: Collections | History | Env
        let side_content: AnyElement = match self.side_tab {
            "history" => v_flex().id("api-hist-list").flex_1().overflow_y_scroll().p_2().gap_1()
                .when(self.workspace.history.is_empty(), |el| el.child(div().p_2().text_xs().text_color(muted).child("No requests sent yet.")))
                .children(self.workspace.history.iter().cloned().enumerate().map(|(ix, h)| {
                    let mc = method_color(&h.method);
                    let hm_click = h.method.clone();
                    let hu_click = h.url.clone();
                    let hm_lbl = h.method.clone();
                    let hu_lbl = h.url.clone();
                    v_flex().id(SharedString::from(format!("api-h-{ix}"))).p_2().gap_0p5().rounded(ctrl_r).cursor_pointer().hover(|s| s.bg(sel_bg))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.method = hm_click.clone();
                            this.url_input.update(cx, |i, cx| i.set_value(hu_click.clone(), window, cx));
                            cx.notify();
                        }))
                        .child(h_flex().justify_between()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(mc).child(hm_lbl))
                            .child(div().text_xs().font_family(mono.clone()).text_color(muted).child(format!("{} · {}ms", h.status, h.elapsed_ms))))
                        .child(div().text_xs().text_color(fg).truncate().child(hu_lbl))
                }))
                .into_any_element(),
            "env" => {
                let envs = self.workspace.environments.clone();
                let active_id = self.workspace.active_env_id.clone();
                let cur_vars = active_id.as_ref().and_then(|id| envs.iter().find(|e| &e.id == id)).map(|e| e.vars.clone()).unwrap_or_default();
                v_flex().id("api-env-pane").flex_1().overflow_y_scroll().p_2().gap_2()
                    .child(h_flex().gap_1().flex_wrap().children(envs.into_iter().map(|env| {
                        let is_act = active_id.as_deref() == Some(env.id.as_str());
                        let eid = env.id.clone();
                        Button::new(SharedString::from(format!("api-env-{eid}"))).label(env.name).xsmall().when(is_act, |b| b.primary()).when(!is_act, |b| b.ghost())
                            .on_click(cx.listener(move |this, _, _, cx| { this.workspace.active_env_id = Some(eid.clone()); this.save_workspace(); cx.notify(); }))
                    })))
                    .child(div().text_xs().text_color(muted).child("Use {{varName}} anywhere in URL, headers, auth, or body."))
                    .children(cur_vars.into_iter().enumerate().map(|(ix, kv)| {
                        let k_rm = kv.key.clone();
                        h_flex().px_2().py_1().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border.opacity(0.4)).justify_between().gap_1()
                            .child(div().text_xs().font_family(mono.clone()).text_color(fg).truncate().child(format!("{} = {}", kv.key, kv.value)))
                            .child(Button::new(SharedString::from(format!("api-ev-x-{ix}"))).icon(LucideIcon::X).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(eid) = this.workspace.active_env_id.clone() {
                                    if let Some(env) = this.workspace.environments.iter_mut().find(|e| e.id == eid) {
                                        env.vars.retain(|v| v.key != k_rm);
                                        this.save_workspace();
                                    }
                                }
                                cx.notify();
                            })))
                    }))
                    .child(h_flex().gap_1()
                        .child(div().flex_1().min_w_0().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.kv_key_input).appearance(false).focus_bordered(false).xsmall()))
                        .child(div().flex_1().min_w_0().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.kv_val_input).appearance(false).focus_bordered(false).xsmall()))
                        .child(Button::new("api-ev-add").icon(LucideIcon::Plus).outline().xsmall().on_click(cx.listener(|this, _, window, cx| {
                            let k = this.kv_key_input.read(cx).value().trim().to_string();
                            let v = this.kv_val_input.read(cx).value().to_string();
                            if !k.is_empty() {
                                this.set_env_var(k, v);
                                this.save_workspace();
                                this.kv_key_input.update(cx, |i, cx| i.set_value("", window, cx));
                                this.kv_val_input.update(cx, |i, cx| i.set_value("", window, cx));
                                cx.notify();
                            }
                        }))))
                    .into_any_element()
            }
            _ => {
                let cols = self.workspace.collections.clone();
                v_flex().id("api-col-list").flex_1().overflow_y_scroll().p_2().gap_2()
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("Collections"))
                        .child(Button::new("api-new-req").icon(LucideIcon::Plus).tooltip("New Request").ghost().xsmall().on_click(cx.listener(|this, _, window, cx| {
                            let r = SavedRequest {
                                id: format!("req-{}", uuid::Uuid::new_v4().simple()),
                                name: "New Request".into(),
                                method: "GET".into(),
                                url: "{{baseUrl}}/api/v1/health".into(),
                                params: Vec::new(),
                                headers: Vec::new(),
                                auth: ApiAuth { mode: "none".into(), ..Default::default() },
                                body: String::new(),
                                pre_script: String::new(),
                                test_script: String::new(),
                            };
                            this.load_request(&r, window, cx);
                        }))))
                    .children(cols.into_iter().map(|col| {
                        v_flex().gap_0p5()
                            .child(div().px_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(col.name))
                            .children(col.requests.into_iter().map(|req| {
                                let is_act = self.active_request_id.as_deref() == Some(req.id.as_str());
                                let mc = method_color(&req.method);
                                let req_load = req.clone();
                                h_flex().id(SharedString::from(format!("api-r-{}", req.id))).px_2().py_1p5().gap_1p5().rounded(ctrl_r).cursor_pointer().items_center()
                                    .border_1().border_color(if is_act { ring } else { Hsla::from(rgba(0x00000000)) })
                                    .when(is_act, |el| el.bg(sel_bg))
                                    .hover(|s| s.bg(sel_bg.opacity(0.65)))
                                    .on_click(cx.listener(move |this, _, window, cx| this.load_request(&req_load, window, cx)))
                                    .child(div().w(px(36.)).text_xs().font_weight(FontWeight::BOLD).font_family(mono.clone()).text_color(mc).child(req.method))
                                    .child(div().text_xs().text_color(fg).truncate().flex_1().child(req.name))
                            }))
                    }))
                    .into_any_element()
            }
        };

        let side_pane = v_flex()
            .w(px(248.))
            .flex_none()
            .h_full()
            .bg(bar_bg)
            .border_r_1()
            .border_color(border.opacity(0.35))
            .child(
                h_flex().p_1p5().gap_1().children([("collections", "Collections"), ("history", "History"), ("env", "Env")].into_iter().map(|(k, lbl)| {
                    let act = self.side_tab == k;
                    Button::new(SharedString::from(format!("api-stab-{k}"))).label(lbl).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                        .on_click(cx.listener(move |this, _, _, cx| { this.side_tab = k; cx.notify(); }))
                })),
            )
            .child(side_content);

        // Request builder tab body
        let kv_editor = |rows: &[KvRow], is_params: bool, cx: &mut Context<Self>| -> AnyElement {
            let list = rows.to_vec();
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
                            target.push(KvRow { key: k, value: v, enabled: true });
                            this.kv_key_input.update(cx, |i, cx| i.set_value("", window, cx));
                            this.kv_val_input.update(cx, |i, cx| i.set_value("", window, cx));
                            cx.notify();
                        }
                    }))))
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

        let main_pane = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(body_bg)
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
            // Request name + environment bar
            .child(
                h_flex().px_3().pt_2().gap_2().items_center().justify_between()
                    .child(div().w(px(260.)).px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input.opacity(0.6)).child(Input::new(&self.req_name_input).appearance(false).focus_bordered(false).xsmall()))
                    .child(h_flex().gap_2().items_center()
                        .child(div().px_2().py_0p5().rounded(ctrl_r).bg(bar_bg).border_1().border_color(border.opacity(0.5)).text_xs().text_color(muted).child(format!("Env: {active_env_name}")))
                        .child(Button::new("api-save").icon(LucideIcon::Save).label("Save").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.save_current_request(cx))))
                        .child(Button::new("api-curl").icon(LucideIcon::Copy).label("cURL").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.copy_curl(cx))))),
            )
            // Method + URL + Send
            .child(
                h_flex().p_2p5().gap_2().items_center()
                    .child(
                        Button::new("api-method")
                            .label(self.method.clone())
                            .tooltip("Cycle HTTP method")
                            .outline()
                            .with_size(ctrl_sz)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.method = match this.method.as_str() {
                                    "GET" => "POST",
                                    "POST" => "PUT",
                                    "PUT" => "PATCH",
                                    "PATCH" => "DELETE",
                                    "DELETE" => "HEAD",
                                    "HEAD" => "OPTIONS",
                                    _ => "GET",
                                }.into();
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w(px(180.)).px_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.url_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                    .child(Button::new("api-send").icon(LucideIcon::Play).label("Send").primary().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))),
            )
            // Split: Request Tabs / Response Tabs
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
            );

        h_flex()
            .id("api-studio-root")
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
                }
            }))
            .child(side_pane)
            .child(main_pane)
    }
}
