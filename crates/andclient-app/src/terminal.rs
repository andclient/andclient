//! True interactive PTY terminal emulator powered by `portable-pty` and `vt100`.
//! No separate input bar: focus the terminal surface and type directly into the live shell!

use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::WorkbenchStore;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::cell::Cell;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 100;
const CHAR_W: f32 = 7.4;
const LINE_H: f32 = 16.5;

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
    fn spawn(rows: u16, cols: u16, cwd: PathBuf) -> anyhow::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows: rows.max(4),
            cols: cols.max(20),
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let (shell_prog, shell_label) = if cfg!(target_os = "windows") {
            ("powershell.exe".to_string(), "powershell".to_string())
        } else {
            let s = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
            let name = std::path::Path::new(&s)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("sh")
                .to_string();
            (s, name)
        };

        let mut cmd = CommandBuilder::new(&shell_prog);
        if !cfg!(target_os = "windows") {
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
    focus_handle: FocusHandle,
    _store: Entity<WorkbenchStore>,
    session: Option<PtySession>,
    last_dims: Rc<Cell<(u16, u16)>>,
    error_msg: Option<String>,
    _poll_task: Task<()>,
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

impl TerminalPanel {
    pub fn new(store: Entity<WorkbenchStore>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = default_shell_cwd();
        let (session, error_msg) = match PtySession::spawn(DEFAULT_ROWS, DEFAULT_COLS, cwd) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("Failed to start shell PTY: {e}"))),
        };
        let last_dims = Rc::new(Cell::new((DEFAULT_ROWS, DEFAULT_COLS)));
        let poll_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(28)).await;
                let keep_going = this
                    .update(cx, |panel, cx| {
                        let (rows, cols) = panel.last_dims.get();
                        if let Some(ref s) = panel.session {
                            if let Ok(p) = s.parser.lock() {
                                let (pr, pc) = p.screen().size();
                                drop(p);
                                if pr.get() != rows || pc.get() != cols {
                                    s.resize(rows, cols);
                                }
                            }
                            if s.dirty.swap(false, Ordering::AcqRel) {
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
            focus_handle: cx.focus_handle(),
            _store: store,
            session,
            last_dims,
            error_msg,
            _poll_task: poll_task,
        }
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        let cwd = default_shell_cwd();
        let (rows, cols) = self.last_dims.get();
        match PtySession::spawn(rows, cols, cwd) {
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
        let Some(ref s) = self.session else {
            return;
        };
        let ks = &ev.keystroke;
        if ks.modifiers.platform {
            // Leave Cmd+C/V/P/B/J etc. to workbench bindings
            return;
        }
        if ks.modifiers.control && ks.key.len() == 1 {
            let ch = ks.key.chars().next().unwrap_or(' ').to_ascii_lowercase();
            if ch.is_ascii_lowercase() {
                let byte = (ch as u8) - b'a' + 1;
                s.write_bytes(&[byte]);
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
            "tab" => {
                if ks.modifiers.shift {
                    s.write_bytes(b"\x1b[Z");
                } else {
                    s.write_bytes(b"\t");
                }
            }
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
        let Some(ref s) = self.session else {
            return String::new();
        };
        s.parser.lock().map(|p| p.screen().contents()).unwrap_or_default()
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
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Terminal".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::SquareTerminal, "Terminal")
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
        let mono = cx.theme().mono_font_family.clone();

        let (shell_info, lines, cursor_rc, alive) = if let Some(ref s) = self.session {
            let alive = s.alive.load(Ordering::Acquire);
            let label = format!("{} · {}", s.shell_label, s.cwd.display());
            let mut rows_out: Vec<Vec<(String, Hsla, Hsla, bool, bool)>> = Vec::new();
            let mut cur = (0u16, 0u16);
            if let Ok(p) = s.parser.lock() {
                let scr = p.screen();
                let (nrows, ncols) = scr.size();
                cur = scr.cursor_position();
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
                                    if bg_c.a == 0.0 {
                                        bg_c = fg;
                                    }
                                    if fg_c.a == 0.0 {
                                        fg_c = body_bg;
                                    }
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
            (label, rows_out, cur, alive)
        } else {
            ("shell unavailable".to_string(), Vec::new(), (0, 0), false)
        };
        let _ = cursor_rc;
        let last_dims = self.last_dims.clone();

        v_flex()
            .id("pty-terminal-root")
            .size_full()
            .bg(body_bg)
            .overflow_hidden()
            .track_focus(&self.focus_handle)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.focus_handle.focus(window, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                this.handle_key(ev);
                cx.stop_propagation();
            }))
            // Minimal quiet header strip with ghost utility icons only (zero input bar!)
            .child(
                h_flex()
                    .h(px(26.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .bg(body_bg)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().size(px(6.)).rounded_full().bg(if alive { cx.theme().success } else { muted }))
                            .child(div().text_xs().font_family(mono.clone()).text_color(muted).truncate().child(shell_info))
                            .when(!alive, |el| {
                                el.child(div().text_xs().text_color(cx.theme().warning).child("(exited — click Restart)"))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(Button::new("pty-copy").icon(LucideIcon::Copy).tooltip("Copy terminal buffer").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.copy_screen_text()));
                                cx.emit(WorkbenchActionEvent::StatusMessage("Copied terminal output".into()));
                            })))
                            .child(Button::new("pty-clear").icon(LucideIcon::Eraser).tooltip("Clear screen (Ctrl+L)").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ref s) = this.session {
                                    s.write_bytes(b"\x0c");
                                }
                                cx.notify();
                            })))
                            .child(Button::new("pty-restart").icon(LucideIcon::RotateCcw).tooltip("Restart shell session").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                                this.restart(cx);
                            }))),
                    ),
            )
            // Live PTY screen grid — click anywhere to focus and type directly
            .child(
                div()
                    .id("pty-viewport")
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
                                let cols = ((f32::from(bounds.size.width) - 24.0) / CHAR_W).floor().max(20.0) as u16;
                                let rows = ((f32::from(bounds.size.height) - 8.0) / LINE_H).floor().max(4.0) as u16;
                                last_dims.set((rows, cols));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when_some(self.error_msg.clone(), |el, msg| {
                        el.child(div().text_xs().font_family(mono.clone()).text_color(cx.theme().danger).child(msg))
                    })
                    .child(
                        v_flex()
                            .size_full()
                            .font_family(mono)
                            .text_xs()
                            .line_height(px(LINE_H))
                            .children(lines.into_iter().map(|spans| {
                                h_flex()
                                    .h(px(LINE_H))
                                    .w_full()
                                    .whitespace_nowrap()
                                    .children(spans.into_iter().map(|(text, sfg, sbg, bold, hollow_cur)| {
                                        let d = div()
                                            .h_full()
                                            .text_color(sfg)
                                            .when(sbg.a > 0.0, |e| e.bg(sbg))
                                            .when(hollow_cur, |e| e.border_1().border_color(fg.opacity(0.65)))
                                            .when(bold, |e| e.font_weight(FontWeight::BOLD))
                                            .child(text);
                                        d
                                    }))
                            })),
                    ),
            )
    }
}
