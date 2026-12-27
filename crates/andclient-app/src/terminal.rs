//! Terminal extension:
//! - True interactive PTY terminal emulator (`portable-pty` + `vt100`) with zero separate input bar
//! - Automatic Nerd Font detection & configurable font selector for icon/powerline prompts
//! - Extension-owned left sidepanel managing open terminal sessions (tabs), shell presets,
//!   saved tagged snippets, and Nerd Font status.

use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{WorkbenchStore, control_radius, control_size, parse_hex_color};
use crate::workspace_store::{TerminalSessionInfo, TerminalSnippet};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::cell::Cell;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 100;
const CHAR_W_NF: f32 = 7.35;
const CHAR_W_STD: f32 = 7.45;
const LINE_H: f32 = 16.5;

/// Preferred Nerd Font family candidates ordered from cleanest mono ligature/icon fit.
const PREFERRED_NERD_FONTS: &[(&str, &str)] = &[
    ("JetBrainsMonoNerdFontMono", "JetBrainsMono Nerd Font Mono"),
    ("JetBrainsMonoNLNerdFontMono", "JetBrainsMonoNL Nerd Font Mono"),
    ("MesloLGSNF", "MesloLGS NF"),
    ("FiraCodeNerdFontMono", "FiraCode Nerd Font Mono"),
    ("HackNerdFontMono", "Hack Nerd Font Mono"),
    ("CaskaydiaCoveNerdFontMono", "CaskaydiaCove Nerd Font Mono"),
    ("GeistMonoNerdFontMono", "GeistMono Nerd Font Mono"),
    ("IosevkaNerdFontMono", "Iosevka Nerd Font Mono"),
    ("SauceCodeProNerdFontMono", "SauceCodePro Nerd Font Mono"),
    ("JetBrainsMonoNerdFont", "JetBrainsMono Nerd Font"),
    ("JetBrainsMonoNLNerdFont", "JetBrainsMonoNL Nerd Font"),
    ("FiraCodeNerdFont", "FiraCode Nerd Font"),
    ("HackNerdFont", "Hack Nerd Font"),
    ("CaskaydiaCoveNerdFont", "CaskaydiaCove Nerd Font"),
];

static DETECTED_NERD_FONTS: OnceLock<Vec<String>> = OnceLock::new();

/// Scans installed font directories once (cached) for Nerd Fonts supporting terminal glyphs/icons.
pub fn detect_nerd_fonts() -> &'static [String] {
    DETECTED_NERD_FONTS.get_or_init(|| {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            let h = PathBuf::from(home);
            dirs.push(h.join("Library/Fonts"));
            dirs.push(h.join(".local/share/fonts"));
            dirs.push(h.join(".fonts"));
        }
        dirs.push(PathBuf::from("/Library/Fonts"));
        dirs.push(PathBuf::from("/usr/share/fonts"));

        let mut blob = String::new();
        for dir in dirs {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str() {
                        let norm = name.replace(['-', '_', ' '], "").to_ascii_lowercase();
                        if norm.contains("nerdfont") || norm.contains("lgsnf") || norm.contains("nfregular") {
                            blob.push_str(&norm);
                            blob.push('\n');
                        }
                    }
                }
            }
        }

        let mut found = Vec::new();
        for (needle, family) in PREFERRED_NERD_FONTS {
            let n = needle.to_ascii_lowercase();
            if blob.contains(&n) && !found.iter().any(|f: &String| f == family) {
                found.push((*family).to_string());
            }
        }
        found
    })
}

/// Resolves the terminal font family and whether it is a Nerd Font.
pub fn resolve_terminal_font(pref: &str, fallback: &str) -> (String, bool) {
    let trimmed = pref.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
        let is_nf = trimmed.to_ascii_lowercase().contains("nerd") || trimmed.to_ascii_lowercase().contains(" nf");
        return (trimmed.to_string(), is_nf);
    }
    if let Some(best) = detect_nerd_fonts().first() {
        return (best.clone(), true);
    }
    (fallback.to_string(), false)
}

fn default_shell_cwd() -> PathBuf {
    let cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cur == PathBuf::from("/") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let p = PathBuf::from(home);
            if p.is_dir() {
                return p;
            }
        }
    }
    cur
}

fn pick_shell(override_shell: Option<&str>) -> (String, String) {
    if cfg!(target_os = "windows") {
        let s = override_shell
            .filter(|v| !v.is_empty() && *v != "auto")
            .unwrap_or("powershell.exe")
            .to_string();
        let lbl = std::path::Path::new(&s)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("ps")
            .to_string();
        return (s, lbl);
    }
    let s = match override_shell {
        Some("zsh") => "/bin/zsh".to_string(),
        Some("bash") => "/bin/bash".to_string(),
        Some("sh") => "/bin/sh".to_string(),
        Some(other) if !other.is_empty() && other != "auto" => other.to_string(),
        _ => std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string()),
    };
    let name = std::path::Path::new(&s)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sh")
        .to_string();
    (s, name)
}

struct PtySession {
    parser: Arc<Mutex<vt100::Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    dirty: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    shell_label: String,
    cwd: PathBuf,
}

impl PtySession {
    fn spawn(rows: u16, cols: u16, cwd: PathBuf, shell_override: Option<&str>) -> anyhow::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows: rows.max(4),
            cols: cols.max(20),
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let (shell_prog, shell_label) = pick_shell(shell_override);
        let mut cmd = CommandBuilder::new(&shell_prog);
        if !cfg!(target_os = "windows") && shell_label != "sh" {
            cmd.arg("-l");
        }
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let nr = NonZeroU16::new(rows.max(4)).unwrap();
        let nc = NonZeroU16::new(cols.max(20)).unwrap();
        let parser = Arc::new(Mutex::new(vt100::Parser::new(nr, nc, 2000)));
        let dirty = Arc::new(AtomicBool::new(true));
        let alive = Arc::new(AtomicBool::new(true));

        let parser_bg = parser.clone();
        let dirty_bg = dirty.clone();
        let alive_bg = alive.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut p) = parser_bg.lock() {
                            p.process(&buf[..n]);
                        }
                        dirty_bg.store(true, Ordering::Release);
                    }
                }
            }
            alive_bg.store(false, Ordering::Release);
            dirty_bg.store(true, Ordering::Release);
            let _ = child.wait();
        });

        Ok(Self {
            parser,
            writer: Arc::new(Mutex::new(writer)),
            master: Arc::new(Mutex::new(pair.master)),
            dirty,
            alive,
            shell_label,
            cwd,
        })
    }

    fn write_bytes(&self, data: &[u8]) {
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_all(data);
            let _ = w.flush();
        }
    }

    fn resize(&self, rows: u16, cols: u16) {
        let r = rows.max(4);
        let c = cols.max(20);
        if let Ok(m) = self.master.lock() {
            let _ = m.resize(PtySize {
                rows: r,
                cols: c,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        if let Ok(mut p) = self.parser.lock() {
            if let (Some(nr), Some(nc)) = (NonZeroU16::new(r), NonZeroU16::new(c)) {
                p.screen_mut().set_size(nr, nc);
            }
        }
        self.dirty.store(true, Ordering::Release);
    }
}

fn ansi_to_hsla(c: vt100::Color, fallback: Hsla, dark: bool) -> Hsla {
    match c {
        vt100::Color::Default => fallback,
        vt100::Color::Rgb(r, g, b) => rgba(((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xff).into(),
        vt100::Color::Idx(idx) => {
            let hex = match idx {
                0 => if dark { 0x1e1e2eff } else { 0x24292fff },
                1 => 0xf87171ff,
                2 => 0x4ade80ff,
                3 => 0xfbbf24ff,
                4 => 0x60a5faff,
                5 => 0xc084fcff,
                6 => 0x22d3eeff,
                7 => if dark { 0xe5e7ebff } else { 0x57606aff },
                8 => 0x6b7280ff,
                9 => 0xfca5a5ff,
                10 => 0x86efacff,
                11 => 0xfde047ff,
                12 => 0x93c5fdff,
                13 => 0xd8b4feff,
                14 => 0x67e8f9ff,
                15 => if dark { 0xffffffff } else { 0x0f172aff },
                16..=231 => {
                    let v = idx - 16;
                    let r = ((v / 36) % 6) * 51;
                    let g = ((v / 6) % 6) * 51;
                    let b = (v % 6) * 51;
                    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xff
                }
                232..=255 => {
                    let l = 8 + (idx - 232) as u32 * 10;
                    (l << 24) | (l << 16) | (l << 8) | 0xff
                }
            };
            rgba(hex).into()
        }
    }
}

pub struct TerminalPanel {
    pub session_id: String,
    pub tab_title: String,
    shell_override: Option<String>,
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    session: Option<PtySession>,
    last_dims: Rc<Cell<(u16, u16)>>,
    error_msg: Option<String>,
    _poll_task: Task<()>,
}

impl TerminalPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_shell(store, None, None, window, cx)
    }

    pub fn new_with_shell(
        store: Entity<WorkbenchStore>,
        shell_override: Option<String>,
        title_override: Option<String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session_id = format!("term-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let cwd = default_shell_cwd();
        let pref_shell = shell_override.clone().or_else(|| {
            let s = store.read(cx).workspaces.terminal.default_shell.clone();
            if s == "auto" { None } else { Some(s) }
        });
        let (session, error_msg) = match PtySession::spawn(DEFAULT_ROWS, DEFAULT_COLS, cwd.clone(), pref_shell.as_deref()) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("Failed to start shell PTY: {e}"))),
        };
        let shell_lbl = session.as_ref().map(|s| s.shell_label.clone()).unwrap_or_else(|| "sh".into());
        let tab_title = title_override.unwrap_or_else(|| format!("Terminal · {shell_lbl}"));
        let alive = session.as_ref().is_some_and(|s| s.alive.load(Ordering::Acquire));

        store.update(cx, |st, _| {
            st.workspaces.terminal_sessions.push(TerminalSessionInfo {
                id: session_id.clone(),
                title: tab_title.clone(),
                shell: shell_lbl,
                cwd: cwd.display().to_string(),
                alive,
            });
            st.workspaces.active_terminal_id = Some(session_id.clone());
        });

        let last_dims = Rc::new(Cell::new((DEFAULT_ROWS, DEFAULT_COLS)));
        let sid_poll = session_id.clone();
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(28)).await;
                let keep_going = this
                    .update(cx, |panel, cx| {
                        let (rows, cols) = panel.last_dims.get();
                        if let Some(ref s) = panel.session {
                            let alive_now = s.alive.load(Ordering::Acquire);
                            if let Ok(p) = s.parser.lock() {
                                let (pr, pc) = p.screen().size();
                                drop(p);
                                if pr.get() != rows || pc.get() != cols {
                                    s.resize(rows, cols);
                                }
                            }
                            if s.dirty.swap(false, Ordering::AcqRel) {
                                panel.store.update(cx, |st, _| {
                                    if let Some(meta) = st.workspaces.terminal_sessions.iter_mut().find(|m| m.id == sid_poll) {
                                        meta.alive = alive_now;
                                    }
                                });
                                cx.notify();
                            }
                        }
                    })
                    .is_ok();
                if !keep_going {
                    break;
                }
            }
        });

        Self {
            session_id,
            tab_title,
            shell_override: pref_shell,
            focus_handle: cx.focus_handle(),
            store,
            session,
            last_dims,
            error_msg,
            _poll_task: poll_task,
        }
    }

    pub fn send_command(&self, cmd: &str) {
        if let Some(ref s) = self.session {
            let mut buf = cmd.as_bytes().to_vec();
            if !buf.ends_with(b"\r") && !buf.ends_with(b"\n") {
                buf.push(b'\r');
            }
            s.write_bytes(&buf);
        }
    }

    pub fn focus_pty(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        self.store.update(cx, |st, _| st.workspaces.active_terminal_id = Some(self.session_id.clone()));
        cx.notify();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        let cwd = default_shell_cwd();
        let (rows, cols) = self.last_dims.get();
        match PtySession::spawn(rows, cols, cwd, self.shell_override.as_deref()) {
            Ok(s) => {
                self.session = Some(s);
                self.error_msg = None;
            }
            Err(e) => {
                self.error_msg = Some(format!("Failed to restart shell: {e}"));
            }
        }
        cx.notify();
    }

    fn handle_key(&mut self, ev: &KeyDownEvent) {
        let Some(ref s) = self.session else { return };
        let ks = &ev.keystroke;
        if ks.modifiers.platform {
            return;
        }
        if ks.modifiers.control && ks.key.len() == 1 {
            let ch = ks.key.chars().next().unwrap_or(' ').to_ascii_lowercase();
            if ch.is_ascii_lowercase() {
                s.write_bytes(&[(ch as u8) - b'a' + 1]);
                return;
            }
            if ch == '[' {
                s.write_bytes(&[0x1b]);
                return;
            }
        }
        match ks.key.as_str() {
            "enter" => s.write_bytes(b"\r"),
            "backspace" => s.write_bytes(b"\x7f"),
            "tab" => s.write_bytes(if ks.modifiers.shift { b"\x1b[Z" } else { b"\t" }),
            "escape" => s.write_bytes(b"\x1b"),
            "up" => s.write_bytes(b"\x1b[A"),
            "down" => s.write_bytes(b"\x1b[B"),
            "right" => s.write_bytes(b"\x1b[C"),
            "left" => s.write_bytes(b"\x1b[D"),
            "home" => s.write_bytes(b"\x1b[H"),
            "end" => s.write_bytes(b"\x1b[F"),
            "delete" => s.write_bytes(b"\x1b[3~"),
            "pageup" => s.write_bytes(b"\x1b[5~"),
            "pagedown" => s.write_bytes(b"\x1b[6~"),
            "space" => s.write_bytes(b" "),
            _ => {
                if let Some(ch) = ks.key_char.as_deref() {
                    s.write_bytes(ch.as_bytes());
                } else if ks.key.len() == 1 {
                    s.write_bytes(ks.key.as_bytes());
                }
            }
        }
    }

    fn copy_screen_text(&self) -> String {
        self.session.as_ref().and_then(|s| s.parser.lock().ok().map(|p| p.screen().contents())).unwrap_or_default()
    }
}

impl EventEmitter<PanelEvent> for TerminalPanel {}
impl EventEmitter<WorkbenchActionEvent> for TerminalPanel {}
impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for TerminalPanel {
    fn panel_name(&self) -> &'static str { "terminal" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for TerminalPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some(self.tab_title.clone().into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::SquareTerminal, self.tab_title.clone())
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> { Some(PanelControl::Toolbar) }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body_bg = cx.theme().tab_active;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let is_dark = cx.theme().is_dark();
        let is_focused = self.focus_handle.is_focused(window);

        let (pref_font, fallback_mono) = {
            let st = self.store.read(cx);
            (st.prefs.terminal_font.clone(), st.prefs.mono_font.clone())
        };
        let (term_font_name, is_nerd) = resolve_terminal_font(&pref_font, &fallback_mono);
        let term_font: SharedString = term_font_name.clone().into();
        let char_w = if is_nerd { CHAR_W_NF } else { CHAR_W_STD };

        let (shell_info, lines, alive) = if let Some(ref s) = self.session {
            let alive = s.alive.load(Ordering::Acquire);
            let label = format!("{} · {}", s.shell_label, s.cwd.display());
            let mut rows_out: Vec<Vec<(String, Hsla, Hsla, bool, bool)>> = Vec::new();
            if let Ok(p) = s.parser.lock() {
                let scr = p.screen();
                let (nrows, ncols) = scr.size();
                let cur = scr.cursor_position();
                for r in 0..nrows.get() {
                    let mut spans: Vec<(String, Hsla, Hsla, bool, bool)> = Vec::new();
                    let mut run_text = String::new();
                    let mut run_style: Option<(Hsla, Hsla, bool, bool)> = None;
                    for c in 0..ncols.get() {
                        let cell_opt = scr.cell(r, c);
                        let is_cur = alive && r == cur.0 && c == cur.1;
                        let (txt, mut cfg, mut cbg, bold, mut hollow_cur) = match cell_opt {
                            Some(cell) => {
                                let ch = cell.contents();
                                let t = if ch.is_empty() { " " } else { ch };
                                let mut fg_c = ansi_to_hsla(cell.fgcolor(), fg, is_dark);
                                let mut bg_c = ansi_to_hsla(cell.bgcolor(), Hsla::from(rgba(0x00000000)), is_dark);
                                if cell.inverse() {
                                    std::mem::swap(&mut fg_c, &mut bg_c);
                                    if bg_c.a == 0.0 { bg_c = fg; }
                                    if fg_c.a == 0.0 { fg_c = body_bg; }
                                }
                                (t, fg_c, bg_c, cell.bold(), false)
                            }
                            None => (" ", fg, Hsla::from(rgba(0x00000000)), false, false),
                        };
                        if is_cur {
                            if is_focused {
                                cfg = body_bg;
                                cbg = fg;
                            } else {
                                hollow_cur = true;
                            }
                        }
                        let st = (cfg, cbg, bold, hollow_cur);
                        if run_style == Some(st) {
                            run_text.push_str(txt);
                        } else {
                            if let Some((rfg, rbg, rbold, rhol)) = run_style {
                                spans.push((std::mem::take(&mut run_text), rfg, rbg, rbold, rhol));
                            }
                            run_style = Some(st);
                            run_text.push_str(txt);
                        }
                    }
                    if let Some((rfg, rbg, rbold, rhol)) = run_style {
                        let trimmed = run_text.trim_end();
                        if !trimmed.is_empty() || rbg.a > 0.0 || rhol {
                            spans.push((run_text, rfg, rbg, rbold, rhol));
                        }
                    }
                    rows_out.push(spans);
                }
            }
            (label, rows_out, alive)
        } else {
            ("shell unavailable".to_string(), Vec::new(), false)
        };
        let last_dims = self.last_dims.clone();

        v_flex()
            .id(SharedString::from(format!("pty-root-{}", self.session_id)))
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.focus_pty(window, cx);
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                this.handle_key(ev);
                cx.stop_propagation();
            }))
            .child(
                h_flex()
                    .h(px(24.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .bg(body_bg)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().size(px(6.)).rounded_full().bg(if alive { cx.theme().success } else { muted }))
                            .child(div().text_xs().font_family(term_font.clone()).text_color(muted).truncate().child(shell_info))
                            .when(is_nerd, |el| {
                                el.child(div().px_1().rounded_sm().bg(cx.theme().primary.opacity(0.16)).text_xs().text_color(cx.theme().primary).child("NF"))
                            })
                            .when(!alive, |el| {
                                el.child(div().text_xs().text_color(cx.theme().warning).child("(exited)"))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(Button::new(SharedString::from(format!("pty-copy-{}", self.session_id))).icon(LucideIcon::Copy).tooltip("Copy terminal buffer").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.copy_screen_text()));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied terminal output".into()));
                            })))
                            .child(Button::new(SharedString::from(format!("pty-clr-{}", self.session_id))).icon(LucideIcon::Eraser).tooltip("Clear screen (Ctrl+L)").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ref s) = this.session { s.write_bytes(b"\x0c"); }
                                cx.notify();
                            })))
                            .child(Button::new(SharedString::from(format!("pty-rst-{}", self.session_id))).icon(LucideIcon::RotateCcw).tooltip("Restart shell session").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                this.restart(cx);
                            }))),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("pty-vp-{}", self.session_id)))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_3()
                    .py_1()
                    .overflow_hidden()
                    .bg(body_bg)
                    .cursor_text()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                let cols = ((f32::from(bounds.size.width) - 24.0) / char_w).floor().max(20.0) as u16;
                                let rows = ((f32::from(bounds.size.height) - 8.0) / LINE_H).floor().max(4.0) as u16;
                                last_dims.set((rows, cols));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when_some(self.error_msg.clone(), |el, msg| {
                        el.child(div().text_xs().font_family(term_font.clone()).text_color(cx.theme().danger).child(msg))
                    })
                    .child(
                        v_flex()
                            .size_full()
                            .font_family(term_font)
                            .text_xs()
                            .line_height(px(LINE_H))
                            .children(lines.into_iter().map(|spans| {
                                h_flex()
                                    .h(px(LINE_H))
                                    .w_full()
                                    .whitespace_nowrap()
                                    .children(spans.into_iter().map(|(text, sfg, sbg, bold, hollow_cur)| {
                                        div()
                                            .h_full()
                                            .text_color(sfg)
                                            .when(sbg.a > 0.0, |e| e.bg(sbg))
                                            .when(hollow_cur, |e| e.border_1().border_color(fg.opacity(0.65)))
                                            .when(bold, |e| e.font_weight(FontWeight::BOLD))
                                            .child(text)
                                    }))
                            })),
                    ),
            )
    }
}

// ============================================================================
// Extension-Owned Terminal Sidepanel (Sessions/Tabs, Shells, Snippets, Tags, Font)
// ============================================================================

pub struct TerminalSidebarView {
    store: Entity<WorkbenchStore>,
    snip_name_in: Entity<InputState>,
    snip_cmd_in: Entity<InputState>,
    adding_snip: bool,
    tag_filter: Option<String>,
}

impl TerminalSidebarView {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            store,
            snip_name_in: cx.new(|cx| InputState::new(window, cx).placeholder("Snippet name")),
            snip_cmd_in: cx.new(|cx| InputState::new(window, cx).placeholder("Command (e.g. git status)")),
            adding_snip: false,
            tag_filter: None,
        }
    }
}

impl EventEmitter<WorkbenchActionEvent> for TerminalSidebarView {}

impl Render for TerminalSidebarView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (sessions, active_id, snippets, tags, default_shell, term_font_pref, mono_fallback, density, radius_px) = {
            let st = self.store.read(cx);
            (
                st.workspaces.terminal_sessions.clone(),
                st.workspaces.active_terminal_id.clone(),
                st.workspaces.terminal.snippets.clone(),
                st.workspaces.tags.tags.clone(),
                st.workspaces.terminal.default_shell.clone(),
                st.prefs.terminal_font.clone(),
                st.prefs.mono_font.clone(),
                st.prefs.density,
                st.prefs.radius_px,
            )
        };
        let (resolved_font, is_nf) = resolve_terminal_font(&term_font_pref, &mono_fallback);
        let ctrl_sz = control_size(density);
        let ctrl_r = px(control_radius(radius_px));
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let sel_bg = cx.theme().list_active;
        let ring = cx.theme().ring;
        let border = cx.theme().border;
        let active_tag = self.tag_filter.clone();
        let filtered_snips: Vec<_> = snippets
            .into_iter()
            .filter(|sn| active_tag.as_ref().is_none_or(|tid| sn.tags.contains(tid)))
            .collect();

        let shells: &[(&str, &str)] = if cfg!(target_os = "windows") {
            &[("auto", "Auto"), ("powershell.exe", "PS"), ("cmd.exe", "CMD")]
        } else {
            &[("auto", "Auto"), ("zsh", "zsh"), ("bash", "bash"), ("sh", "sh")]
        };

        v_flex()
            .id("term-sb-root")
            .size_full()
            .overflow_y_scroll()
            .p_2()
            .gap_3()
            .child(
                v_flex().gap_1p5()
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("TERMINAL TABS"))
                        .child(
                            Button::new("tsb-new-term")
                                .icon(LucideIcon::Plus)
                                .label("New")
                                .primary()
                                .with_size(ctrl_sz)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(WorkbenchActionEvent::NewTerminal { shell: None });
                                })),
                        ))
                    .child(h_flex().gap_1().flex_wrap().children(shells.iter().map(|(k, lbl)| {
                        let key = (*k).to_string();
                        let active = default_shell == *k;
                        Button::new(SharedString::from(format!("tsb-sh-{k}")))
                            .label(*lbl)
                            .xsmall()
                            .when(active, |b| b.primary())
                            .when(!active, |b| b.ghost())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |st, _| {
                                    st.workspaces.terminal.default_shell = key.clone();
                                    st.workspaces.save_terminal();
                                });
                                cx.notify();
                            }))
                    }))),
            )
            .child(
                v_flex().gap_1()
                    .when(sessions.is_empty(), |el| {
                        el.child(div().px_2().py_1().text_xs().text_color(muted).child("No active terminal tabs."))
                    })
                    .children(sessions.into_iter().map(|s| {
                        let is_act = active_id.as_deref() == Some(s.id.as_str());
                        let id_focus = s.id.clone();
                        let id_close = s.id.clone();
                        h_flex()
                            .id(SharedString::from(format!("tsb-tab-{}", s.id)))
                            .px_2().py_1p5().gap_2().rounded(ctrl_r).cursor_pointer().items_center()
                            .border_1()
                            .border_color(if is_act { ring } else { Hsla::from(rgba(0x00000000)) })
                            .when(is_act, |el| el.bg(sel_bg))
                            .hover(|st| st.bg(sel_bg.opacity(0.6)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::FocusTerminal(id_focus.clone()));
                            }))
                            .child(div().size(px(6.)).rounded_full().bg(if s.alive { cx.theme().success } else { muted }))
                            .child(
                                v_flex().flex_1().min_w_0()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(s.title))
                                    .child(div().text_xs().text_color(muted).truncate().child(format!("{} · {}", s.shell, s.cwd))),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        Button::new(SharedString::from(format!("tsb-cls-{}", s.id)))
                                            .icon(LucideIcon::X)
                                            .tooltip("Close terminal tab")
                                            .ghost()
                                            .xsmall()
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(WorkbenchActionEvent::CloseTerminal(id_close.clone()));
                                            })),
                                    ),
                            )
                    })),
            )
            .child(
                v_flex().gap_1p5().pt_1()
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("SNIPPETS"))
                        .child(Button::new("tsb-add-snip").icon(if self.adding_snip { LucideIcon::X } else { LucideIcon::Plus }).tooltip("Add Snippet").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                            this.adding_snip = !this.adding_snip;
                            cx.notify();
                        }))))
                    .child(h_flex().gap_1().flex_wrap()
                        .child(
                            Button::new("tsb-tag-all").label("All").xsmall()
                                .when(self.tag_filter.is_none(), |b| b.primary())
                                .when(self.tag_filter.is_some(), |b| b.ghost())
                                .on_click(cx.listener(|this, _, _, cx| { this.tag_filter = None; cx.notify(); })),
                        )
                        .children(tags.iter().take(6).map(|t| {
                            let tid = t.id.clone();
                            let active = self.tag_filter.as_deref() == Some(tid.as_str());
                            let tcol = parse_hex_color(&t.color).unwrap_or(muted);
                            div()
                                .id(SharedString::from(format!("tsb-tf-{tid}")))
                                .px_1p5().py_0p5().rounded(ctrl_r).cursor_pointer()
                                .bg(tcol.opacity(if active { 0.34 } else { 0.14 }))
                                .border_1().border_color(tcol.opacity(if active { 0.9 } else { 0.4 }))
                                .text_xs().text_color(tcol)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tag_filter = if active { None } else { Some(tid.clone()) };
                                    cx.notify();
                                }))
                                .child(t.name.clone())
                        })))
                    .when(self.adding_snip, |el| {
                        el.child(
                            v_flex().p_2().gap_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border)
                                .child(div().px_1p5().rounded(ctrl_r).border_1().border_color(cx.theme().input).child(Input::new(&self.snip_name_in).appearance(false).focus_bordered(false).xsmall()))
                                .child(div().px_1p5().rounded(ctrl_r).border_1().border_color(cx.theme().input).child(Input::new(&self.snip_cmd_in).appearance(false).focus_bordered(false).xsmall()))
                                .child(Button::new("tsb-save-snip").label("Save Snippet").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                                    let name = this.snip_name_in.read(cx).value().trim().to_string();
                                    let cmd = this.snip_cmd_in.read(cx).value().trim().to_string();
                                    if !name.is_empty() && !cmd.is_empty() {
                                        let initial_tags = this.tag_filter.clone().into_iter().collect();
                                        this.store.update(cx, |st, _| {
                                            st.workspaces.terminal.snippets.push(TerminalSnippet {
                                                id: format!("snip-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
                                                name,
                                                command: cmd,
                                                tags: initial_tags,
                                            });
                                            st.workspaces.save_terminal();
                                        });
                                        this.snip_name_in.update(cx, |i, cx| i.set_value("", window, cx));
                                        this.snip_cmd_in.update(cx, |i, cx| i.set_value("", window, cx));
                                        this.adding_snip = false;
                                        cx.notify();
                                    }
                                }))),
                        )
                    })
                    .children(filtered_snips.into_iter().map(|sn| {
                        let cmd_run = sn.command.clone();
                        let id_rm = sn.id.clone();
                        h_flex()
                            .id(SharedString::from(format!("tsb-sn-{}", sn.id)))
                            .px_2().py_1p5().gap_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(border.opacity(0.45)).items_center().cursor_pointer()
                            .hover(|st| st.border_color(ring))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::RunTerminalSnippet(cmd_run.clone()));
                            }))
                            .child(Icon::new(LucideIcon::Play).small().text_color(cx.theme().success))
                            .child(
                                v_flex().flex_1().min_w_0()
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(sn.name))
                                    .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).truncate().child(sn.command)),
                            )
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        Button::new(SharedString::from(format!("tsb-sn-rm-{}", sn.id)))
                                            .icon(LucideIcon::X).ghost().xsmall()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, _| {
                                                    st.workspaces.terminal.snippets.retain(|x| x.id != id_rm);
                                                    st.workspaces.save_terminal();
                                                });
                                                cx.notify();
                                            })),
                                    ),
                            )
                    })),
            )
            .child(
                h_flex()
                    .id("tsb-font-pill")
                    .px_2().py_1p5().gap_1p5().rounded(ctrl_r)
                    .bg(cx.theme().background)
                    .border_1().border_color(border.opacity(0.5))
                    .items_center().cursor_pointer()
                    .hover(|s| s.border_color(ring))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(WorkbenchActionEvent::OpenSettings { section: Some("window".into()) });
                    }))
                    .child(Icon::new(LucideIcon::Type).small().text_color(if is_nf { cx.theme().success } else { muted }))
                    .child(
                        v_flex().flex_1().min_w_0()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(resolved_font))
                            .child(div().text_xs().text_color(muted).child(if is_nf { "Nerd Font active (icons enabled)" } else { "Standard mono — click to pick Nerd Font" })),
                    ),
            )
    }
}
