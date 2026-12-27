//! Real interactive integrated terminal panel executing host shell commands with persistent cwd.

use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{WorkbenchStore, control_size};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

pub struct TerminalPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    cwd: PathBuf,
    output_editor: Entity<EditorState>,
    cmd_input: Entity<InputState>,
    transcript: String,
    last_exit: Option<i32>,
    last_ms: Option<u64>,
    _subs: Vec<Subscription>,
}

impl TerminalPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let banner = format!(
            "andclient integrated terminal ready\ncwd: {}\nType any shell command and press Enter (supports cd, pwd, clear).\n",
            cwd.display()
        );
        let output_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(false)
                .soft_wrap(true)
                .default_value(banner.clone())
        });
        let cmd_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Enter command (e.g. ls -la, pwd, git status, cargo --version)...")
        });
        let sub = cx.subscribe_in(&cmd_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run_current_command(window, cx);
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            store,
            cwd,
            output_editor,
            cmd_input,
            transcript: banner,
            last_exit: Some(0),
            last_ms: None,
            _subs: vec![sub],
        }
    }

    fn append(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.transcript.push_str(text);
        if self.transcript.len() > 200_000 {
            let cut = self.transcript.len() - 150_000;
            self.transcript = self.transcript[cut..].to_string();
        }
        let copy = self.transcript.clone();
        self.output_editor.update(cx, |ed, cx| ed.set_value(copy, window, cx));
        cx.notify();
    }

    pub fn run_current_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.cmd_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.cmd_input.update(cx, |i, cx| i.set_value("", window, cx));

        if raw == "clear" {
            self.transcript.clear();
            self.output_editor.update(cx, |ed, cx| ed.set_value("", window, cx));
            cx.notify();
            return;
        }

        if raw == "pwd" {
            let line = format!("\n$ pwd\n{}\n", self.cwd.display());
            self.last_exit = Some(0);
            self.append(&line, window, cx);
            return;
        }

        if let Some(target) = raw.strip_prefix("cd ").map(str::trim) {
            let expanded = if target == "~" || target.is_empty() {
                std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| self.cwd.clone())
            } else if let Some(rest) = target.strip_prefix("~/") {
                std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)).unwrap_or_else(|| self.cwd.join(target))
            } else {
                let p = PathBuf::from(target);
                if p.is_absolute() { p } else { self.cwd.join(p) }
            };
            if let Ok(canon) = std::fs::canonicalize(&expanded) {
                self.cwd = canon;
                self.last_exit = Some(0);
                let line = format!("\n$ {raw}\n→ {}\n", self.cwd.display());
                self.append(&line, window, cx);
            } else {
                self.last_exit = Some(1);
                let line = format!("\n$ {raw}\ncd: no such directory: {}\n", expanded.display());
                self.append(&line, window, cx);
            }
            return;
        }

        let start = Instant::now();
        let out = if cfg!(target_os = "windows") {
            Command::new("cmd").args(["/C", &raw]).current_dir(&self.cwd).output()
        } else {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
            Command::new(shell).args(["-c", &raw]).current_dir(&self.cwd).output()
        };
        let ms = start.elapsed().as_millis() as u64;
        self.last_ms = Some(ms);

        match out {
            Ok(result) => {
                let code = result.status.code().unwrap_or(-1);
                self.last_exit = Some(code);
                let stdout = String::from_utf8_lossy(&result.stdout);
                let stderr = String::from_utf8_lossy(&result.stderr);
                let mut block = format!("\n$ {raw}  [exit {code} · {ms} ms]\n");
                if !stdout.is_empty() {
                    block.push_str(&stdout);
                    if !stdout.ends_with('\n') { block.push('\n'); }
                }
                if !stderr.is_empty() {
                    block.push_str(&stderr);
                    if !stderr.ends_with('\n') { block.push('\n'); }
                }
                self.append(&block, window, cx);
            }
            Err(e) => {
                self.last_exit = Some(127);
                let block = format!("\n$ {raw}\nerror: {e}\n");
                self.append(&block, window, cx);
            }
        }
        self.store.update(cx, |st, cx| {
            st.push_log(format!("Terminal ran '{raw}' ({ms} ms)"));
            cx.notify();
        });
        cx.emit(WorkbenchActionEvent::LogsUpdated);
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
        tab_title_with_icon(LucideIcon::Terminal, "Terminal")
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> { Some(PanelControl::Toolbar) }
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for TerminalPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped, density) = {
            let st = self.store.read(cx);
            (
                st.focused_pane == "bottom",
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
                st.prefs.density,
            )
        };
        let ctrl_sz = control_size(density);
        let border = if focused && ring_px > 0.0 { cx.theme().ring } else { cx.theme().border };
        let ok = cx.theme().success;
        let danger = cx.theme().danger;
        let exit_color = if self.last_exit == Some(0) { ok } else { danger };
        let cwd_str = self.cwd.file_name().and_then(|n| n.to_str()).unwrap_or("~").to_string();

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "bottom".to_string());
                cx.notify();
            }))
            .child(
                v_flex()
                    .size_full()
                    .bg(cx.theme().secondary)
                    .rounded(px(radius))
                    .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
                    .border_color(border)
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .px_2()
                            .py_1()
                            .gap_2()
                            .bg(cx.theme().tab_bar)
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Icon::new(LucideIcon::SquareTerminal).xsmall().text_color(Hsla::from(rgba(0xfbbf24ff))))
                                    .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().foreground).child(format!("{cwd_str} — host shell")))
                                    .when_some(self.last_exit, |el, code| {
                                        el.child(
                                            div()
                                                .px_1p5().py_0p5().rounded_sm()
                                                .bg(exit_color.opacity(0.18))
                                                .text_xs().text_color(exit_color)
                                                .child(match self.last_ms {
                                                    Some(ms) => format!("exit {code} · {ms}ms"),
                                                    None => format!("exit {code}"),
                                                }),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(Button::new("trm-pwd").label("pwd").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| {
                                        this.cmd_input.update(cx, |i, cx| i.set_value("pwd", window, cx));
                                        this.run_current_command(window, cx);
                                    })))
                                    .child(Button::new("trm-copy").icon(LucideIcon::Copy).tooltip("Copy terminal output").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(this.transcript.clone()));
                                    })))
                                    .child(Button::new("trm-clear").icon(LucideIcon::Trash).tooltip("Clear terminal").ghost().with_size(ctrl_sz).on_click(cx.listener(|this, _, window, cx| {
                                        this.transcript.clear();
                                        this.output_editor.update(cx, |ed, cx| ed.set_value("", window, cx));
                                        cx.notify();
                                    }))),
                            ),
                    )
                    .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.output_editor).size_full().readonly(true).bordered(false)))
                    .child(
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().tab_bar)
                            .items_center()
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(Hsla::from(rgba(0x4ade80ff))).child("$"))
                            .child(div().flex_1().min_w(px(180.)).child(Input::new(&self.cmd_input).with_size(ctrl_sz)))
                            .child(
                                Button::new("trm-run")
                                    .icon(LucideIcon::Play)
                                    .label("Run")
                                    .primary()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| this.run_current_command(window, cx))),
                            ),
                    ),
            )
    }
}
