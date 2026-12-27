//! Rich Extension/Driver/Theme Details & Welcome page (two-column layout with inner tabs),
//! full Layout & Appearance Settings Studio, and generic Extension Workbench panel.

use crate::icons::{package_tint, resolve_icon};
use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::WorkbenchStore;
use andclient_core::{
    DensityPreset, KeymapPreset, PackageKind, PackageManifest, SettingFieldType,
};
use andclient_drivers::fetch_release_manifest;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::Panel;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

// ============================================================================
// 1. Package Details & Welcome Panel (Auto-opened after install)
// ============================================================================

pub struct PackageDetailPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    manifest: PackageManifest,
    just_installed: bool,
    inner_tab: &'static str, // "details" | "features" | "manifest"
    manifest_editor: Entity<EditorState>,
}

impl PackageDetailPanel {
    pub fn new(
        store: Entity<WorkbenchStore>,
        manifest: PackageManifest,
        just_installed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let json = serde_json::to_string_pretty(&manifest).unwrap_or_default();
        let manifest_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(false)
                .default_value(json)
        });
        Self {
            focus_handle: cx.focus_handle(),
            store,
            manifest,
            just_installed,
            inner_tab: "details",
            manifest_editor,
        }
    }
}

impl EventEmitter<PanelEvent> for PackageDetailPanel {}
impl EventEmitter<WorkbenchActionEvent> for PackageDetailPanel {}
impl Focusable for PackageDetailPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for PackageDetailPanel {
    fn panel_name(&self) -> &'static str { "package_detail" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for PackageDetailPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some(self.manifest.name.clone().into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(resolve_icon(self.manifest.display_icon()), self.manifest.name.clone())
    }
}

impl Render for PackageDetailPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.manifest.clone();
        let (installed_rec, req_ext_enabled, req_ext_manifest, attached_drivers, focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            let rec = st.registry.find(&m.id).cloned();
            let req_ok = m.requires_extension.as_deref().map(|r| st.registry.is_enabled(r)).unwrap_or(true);
            let req_man = m.requires_extension.as_deref().and_then(|r| st.find_catalog_manifest(r));
            let deps: Vec<_> = if m.kind == PackageKind::Extension {
                st.registry.installed_drivers_for_extension(&m.id).into_iter().map(|p| p.manifest.clone()).collect()
            } else {
                Vec::new()
            };
            (rec, req_ok, req_man, deps, st.focused_pane == "center", st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode)
        };
        let is_installed = installed_rec.is_some();
        let is_enabled = installed_rec.as_ref().map(|r| r.enabled).unwrap_or(false);
        let (tint_fg, tint_bg) = package_tint(m.kind, &m.id);
        let border = if focused && ring_px > 0.0 { cx.theme().ring } else { cx.theme().border };
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let ok = cx.theme().success;
        let warn = cx.theme().warning;

        let main_col = match self.inner_tab {
            "features" => v_flex()
                .flex_1()
                .gap_3()
                .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Contributed UI & API Surface"))
                .when(!m.activity_items.is_empty(), |el| {
                    el.child(v_flex().p_3().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("ACTIVITY BAR ICONS"))
                        .children(m.activity_items.iter().map(|a| {
                            h_flex().gap_2().items_center()
                                .child(Icon::new(resolve_icon(&a.icon)).small().text_color(tint_fg))
                                .child(div().text_xs().text_color(fg).child(format!("{} — {}", a.label, a.tooltip)))
                        })))
                })
                .when(!m.commands.is_empty(), |el| {
                    el.child(v_flex().p_3().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("COMMANDS"))
                        .children(m.commands.iter().map(|c| {
                            h_flex().justify_between().items_center()
                                .child(div().text_xs().text_color(fg).child(c.title.clone()))
                                .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(c.id.clone()))
                        })))
                })
                .when(!m.settings_schema.is_empty(), |el| {
                    el.child(v_flex().p_3().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("SETTINGS SCHEMA"))
                        .children(m.settings_schema.iter().map(|s| {
                            v_flex().gap_0p5()
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("{} ({})", s.title, s.key)))
                                .child(div().text_xs().text_color(muted).child(s.description.clone()))
                        })))
                })
                .when(!m.connection_fields.is_empty(), |el| {
                    el.child(v_flex().p_3().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("CONNECTION FIELDS"))
                        .children(m.connection_fields.iter().map(|f| {
                            div().text_xs().text_color(fg).child(format!("{} — {:?} {}", f.label, f.field_type, if f.required { "(required)" } else { "" }))
                        })))
                })
                .into_any_element(),
            "manifest" => div()
                .flex_1()
                .h(px(420.))
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(Editor::new(&self.manifest_editor).readonly(true).bordered(false))
                .into_any_element(),
            _ => v_flex()
                .flex_1()
                .gap_4()
                .when(!m.themes.is_empty(), |el| {
                    el.child(
                        v_flex().p_4().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(format!("Theme Palettes ({})", m.themes.len())))
                            .child(h_flex().gap_2p5().flex_wrap().children(m.themes.iter().cloned().map(|t| {
                                let bg_sw = crate::state::parse_hex_color(&t.background).unwrap_or(card);
                                let pri_sw = crate::state::parse_hex_color(&t.primary).unwrap_or(tint_fg);
                                let fg_sw = crate::state::parse_hex_color(&t.foreground).unwrap_or(fg);
                                let t_apply = t.clone();
                                v_flex().w(px(178.)).p_3().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(bg_sw)
                                    .child(h_flex().justify_between().items_center()
                                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(fg_sw).child(t.name.clone()))
                                        .child(div().size(px(12.)).rounded_full().bg(pri_sw)))
                                    .child(Button::new(SharedString::from(format!("det-thm-{}", t.id))).label("Apply").xsmall().primary().on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkbenchActionEvent::ApplyTheme(t_apply.clone()));
                                    })))
                            }))),
                    )
                })
                .when(!m.welcome_markdown.is_empty(), |el| {
                    el.child(
                        v_flex().p_4().gap_1p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                            .children(m.welcome_markdown.lines().map(|line| {
                                let clean = line.trim();
                                if let Some(h) = clean.strip_prefix("# ") {
                                    div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(h.to_string())
                                } else if let Some(h) = clean.strip_prefix("## ") {
                                    div().pt_2().text_sm().font_weight(FontWeight::BOLD).text_color(tint_fg).child(h.to_string())
                                } else {
                                    div().text_xs().text_color(muted).child(line.to_string())
                                }
                            })),
                    )
                })
                .when(!attached_drivers.is_empty(), |el| {
                    el.child(
                        v_flex().p_4().gap_2().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Attached Installed Drivers"))
                            .child(h_flex().gap_2().flex_wrap().children(attached_drivers.into_iter().map(|dm| {
                                let dm_label = dm.name.clone();
                                let dm_icon = resolve_icon(dm.display_icon());
                                let dm_id = dm.id.clone();
                                Button::new(SharedString::from(format!("det-att-{dm_id}")))
                                    .icon(dm_icon).label(dm_label).xsmall()
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(dm.clone()))))
                            }))),
                    )
                })
                .into_any_element(),
        };

        // Right metadata sidebar matching rich marketplace extension details
        let meta_col = v_flex()
            .w(px(230.))
            .flex_shrink_0()
            .p_4()
            .gap_3()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("MARKETPLACE"))
            .child(meta_row("Identifier", &m.id, cx))
            .child(meta_row("Version", &m.version, cx))
            .child(meta_row("Kind", m.kind.label(), cx))
            .child(meta_row("Author", &m.author, cx))
            .child(meta_row("License", &m.license, cx))
            .when_some(m.provides_driver_slot.clone(), |el, s| el.child(meta_row("Driver Slot", &s, cx)))
            .when_some(m.requires_extension.clone(), |el, r| el.child(meta_row("Requires Ext", &r, cx)))
            .when(!m.categories.is_empty(), |el| {
                el.child(
                    v_flex().gap_1()
                        .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("CATEGORIES"))
                        .child(h_flex().gap_1().flex_wrap().children(m.categories.iter().map(|c| {
                            div().px_1p5().py_0p5().rounded_sm().bg(cx.theme().secondary).border_1().border_color(cx.theme().border).text_xs().text_color(fg).child(c.clone())
                        }))),
                )
            });

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".to_string());
                cx.notify();
            }))
            .child(
                v_flex()
                    .id(SharedString::from(format!("pkg-det-scroll-{}", m.id)))
                    .size_full()
                    .overflow_y_scroll()
                    .bg(card)
                    .rounded(px(radius))
                    .border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 }))
                    .border_color(border)
                    .p_6()
                    .gap_4()
                    .when(self.just_installed && is_installed, |el| {
                        el.child(
                            h_flex().p_3().gap_2().rounded_md().border_1().border_color(ok).bg(ok.opacity(0.12)).items_center()
                                .child(Icon::new(LucideIcon::CircleCheck).small().text_color(ok))
                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("Installed {} v{} — icons, menus, commands, and settings are live.", m.name, m.version))),
                        )
                    })
                    .child(
                        h_flex().gap_4().items_start()
                            .child(
                                div()
                                    .size(px(64.))
                                    .rounded_lg()
                                    .bg(tint_bg)
                                    .border_1()
                                    .border_color(tint_fg.opacity(0.45))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(Icon::new(resolve_icon(m.display_icon())).large().text_color(tint_fg)),
                            )
                            .child(
                                v_flex().flex_1().gap_1p5()
                                    .child(
                                        h_flex().gap_2().items_center().flex_wrap()
                                            .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(fg).child(m.name.clone()))
                                            .child(div().px_1p5().py_0p5().rounded_sm().bg(tint_bg).text_xs().text_color(tint_fg).child(m.kind.label()))
                                            .when(m.verified, |el| el.child(Icon::new(LucideIcon::BadgeCheck).small().text_color(Hsla::from(rgba(0x38bdf8ff))))),
                                    )
                                    .child(div().text_xs().text_color(muted).child(format!("{} · v{} · {}", m.author, m.version, m.id)))
                                    .child(div().text_sm().text_color(fg).child(m.description.clone()))
                                    .child(
                                        h_flex().pt_1().gap_2().flex_wrap()
                                            .when(!is_installed, |el| {
                                                let mi = m.clone();
                                                el.child(Button::new("det-install").icon(LucideIcon::Download).label("Install").primary().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::InstallPackage(mi.clone())))))
                                            })
                                            .when(is_installed, |el| {
                                                let id_tog = m.id.clone();
                                                let id_un = m.id.clone();
                                                let id_set = m.id.clone();
                                                let first_act = m.activity_items.first().map(|a| a.id.clone());
                                                let is_term = m.id == "ext-terminal" || m.id == "driver-pty-shell";
                                                el.when(is_term, |r| {
                                                    r.child(Button::new("det-open-term").icon(LucideIcon::SquareTerminal).label("Open Terminal").primary().small().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTerminal))))
                                                })
                                                .when_some(first_act, |row, act_id| {
                                                    row.child(Button::new("det-open-view").icon(LucideIcon::ArrowRight).label("Open Sidebar").primary().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar(act_id.clone())))))
                                                })
                                                .child(Button::new("det-toggle").icon(LucideIcon::Power).label(if is_enabled { "Disable" } else { "Enable" }).small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::TogglePackageEnabled { id: id_tog.clone(), enabled: !is_enabled }))))
                                                .child(Button::new("det-uninstall").icon(LucideIcon::Trash).label("Uninstall").ghost().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::UninstallPackage { id: id_un.clone(), cascade: false }))))
                                                .when(!m.settings_schema.is_empty(), |r| {
                                                    r.child(Button::new("det-cfg").icon(LucideIcon::Settings).tooltip("Configure settings").ghost().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings { section: Some(id_set.clone()) }))))
                                                })
                                            })
                                            .when(!m.repo_url.is_empty(), |el| {
                                                let url = m.repo_url.clone();
                                                el.child(Button::new("det-repo").icon(LucideIcon::ExternalLink).label("Repo").ghost().small().on_click(move |_, _, cx| cx.open_url(&url)))
                                            }),
                                    ),
                            ),
                    )
                    .when_some(m.requires_extension.clone(), |el, req_id| {
                        el.child(
                            h_flex().p_3().gap_2().rounded_md().border_1().border_color(if req_ext_enabled { ok } else { warn }).bg(if req_ext_enabled { ok.opacity(0.08) } else { warn.opacity(0.10) })
                                .justify_between().items_center()
                                .child(h_flex().gap_2().items_center()
                                    .child(Icon::new(if req_ext_enabled { LucideIcon::CircleCheck } else { LucideIcon::TriangleAlert }).small().text_color(if req_ext_enabled { ok } else { warn }))
                                    .child(div().text_xs().text_color(fg).child(format!("Requires parent extension '{req_id}' — {}", if req_ext_enabled { "Active" } else { "Missing (direct install denied)" }))))
                                .when(!req_ext_enabled, |r| {
                                    r.when_some(req_ext_manifest.clone(), |r2, rm| {
                                        r2.child(Button::new("det-inst-req").icon(LucideIcon::Download).label(format!("Install {}", rm.name)).primary().xsmall().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::InstallPackage(rm.clone())))))
                                    })
                                }),
                        )
                    })
                    // Inner tab bar (DETAILS | FEATURES | MANIFEST)
                    .child(
                        h_flex().gap_4().border_b_1().border_color(cx.theme().border)
                            .children([("details", "DETAILS"), ("features", "FEATURES"), ("manifest", "MANIFEST")].into_iter().map(|(key, label)| {
                                let active = self.inner_tab == key;
                                div()
                                    .id(SharedString::from(format!("det-tab-{key}")))
                                    .pb_2()
                                    .cursor_pointer()
                                    .border_b_2()
                                    .border_color(if active { cx.theme().primary } else { Hsla::from(rgba(0x00000000)) })
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if active { fg } else { muted })
                                    .on_click(cx.listener(move |this, _, _, cx| { this.inner_tab = key; cx.notify(); }))
                                    .child(label)
                            })),
                    )
                    // Two-column body
                    .child(h_flex().gap_5().items_start().child(main_col).child(meta_col)),
            )
    }
}

fn meta_row(label: &str, value: &str, cx: &App) -> impl IntoElement {
    h_flex().justify_between().gap_2()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label.to_string()))
        .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().foreground).truncate().child(value.to_string()))
}

// ============================================================================
// 2. Dynamic Settings & Layout Studio Panel
// ============================================================================

pub struct SettingsPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    active_section: String,
}

impl SettingsPanel {
    pub fn new(store: Entity<WorkbenchStore>, section: Option<String>, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), store, active_section: section.unwrap_or_else(|| "core".to_string()) }
    }
}

impl EventEmitter<PanelEvent> for SettingsPanel {}
impl EventEmitter<WorkbenchActionEvent> for SettingsPanel {}
impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for SettingsPanel {
    fn panel_name(&self) -> &'static str { "settings" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for SettingsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some("Settings".into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(LucideIcon::Settings, "Settings")
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (prefs, groups, installed_themes, release_status, focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            (
                st.prefs.clone(),
                st.registry.contributed_settings(),
                st.registry.installed_themes(),
                st.release_status.clone(),
                st.focused_pane == "center",
                st.prefs.radius_px,
                st.prefs.focus_ring_px,
                st.prefs.dock_gap_px,
                st.prefs.gapped_mode,
            )
        };
        let border = if focused && ring_px > 0.0 { cx.theme().ring } else { cx.theme().border };
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let hover_bg = cx.theme().list_active;

        let nav = v_flex()
            .w(px(220.)).h_full().border_r_1().border_color(cx.theme().border).p_2().gap_1().bg(cx.theme().tab_bar)
            .child(div().px_2().py_1().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("CORE SHELL"))
            .child(nav_row("set-nav-core", self.active_section == "core", LucideIcon::SlidersHorizontal, "Layout & Appearance", hover_bg, fg, muted, cx.listener(|this, _, _, cx| { this.active_section = "core".into(); cx.notify(); })))
            .child(nav_row("set-nav-themes", self.active_section == "themes", LucideIcon::Palette, &format!("Themes ({})", installed_themes.len() + 2), hover_bg, fg, muted, cx.listener(|this, _, _, cx| { this.active_section = "themes".into(); cx.notify(); })))
            .child(div().pt_2().px_2().py_1().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("EXTENSIONS & DRIVERS"))
            .children(groups.iter().map(|g| {
                let id = g.owner_id.clone();
                let active = self.active_section == id;
                nav_row(
                    SharedString::from(format!("set-nav-{id}")),
                    active,
                    if g.owner_kind == PackageKind::Driver { LucideIcon::Plug } else { LucideIcon::Package },
                    &g.owner_name,
                    hover_bg, fg, muted,
                    cx.listener(move |this, _, _, cx| { this.active_section = id.clone(); cx.notify(); }),
                )
            }));

        let body: AnyElement = if self.active_section == "core" {
            v_flex()
                .flex_1().id("set-body-core").overflow_y_scroll().p_6().gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child("Layout, Volcano Tabs & Appearance"))
                .child(
                    v_flex().p_4().gap_3().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Floating Cards, Gaps, Rounding & Tabs"))
                        .child(h_flex().gap_4().flex_wrap()
                            .child(Switch::new("st-gap-on").checked(prefs.gapped_mode).label("Gapped floating cards").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.gapped_mode = *c; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); })))
                            .child(Switch::new("st-nest-gap-on").checked(prefs.nested_gapped_mode).label("Nested split gaps").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.nested_gapped_mode = *c; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); })))
                            .child(Switch::new("st-volcano").checked(prefs.volcano_tabs).label("Curved volcano active tabs").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.volcano_tabs = *c; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); })))
                            .child(Switch::new("st-act-bar").checked(prefs.show_activity_bar).label("Show Activity Bar").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.show_activity_bar = *c; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); })))
                            .child(Switch::new("st-stat-bar").checked(prefs.show_status_bar).label("Show Status Bar").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.show_status_bar = *c; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))))
                        .child(h_flex().gap_1p5().flex_wrap().items_center()
                            .child(div().text_xs().text_color(muted).child("Gap:"))
                            .children([0.0f32, 2.0, 4.0, 6.0, 8.0].into_iter().map(|g| {
                                Button::new(SharedString::from(format!("sgap-{g}"))).label(format!("{g:.0}px")).xsmall().when((prefs.dock_gap_px - g).abs() < 0.1, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.dock_gap_px = g; st.prefs.gapped_mode = g > 0.0; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            }))
                            .child(div().pl_2().text_xs().text_color(muted).child("Nested:"))
                            .children([0.0f32, 2.0, 3.0, 4.0, 6.0].into_iter().map(|g| {
                                Button::new(SharedString::from(format!("sngap-{g}"))).label(format!("{g:.0}px")).xsmall().when((prefs.dock_nested_gap_px - g).abs() < 0.1, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.dock_nested_gap_px = g; st.prefs.nested_gapped_mode = g > 0.0; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            }))
                            .child(div().pl_2().text_xs().text_color(muted).child("Radius:"))
                            .children([0.0f32, 4.0, 6.0, 8.0, 12.0].into_iter().map(|r| {
                                Button::new(SharedString::from(format!("srad-{r}"))).label(format!("{r:.0}px")).xsmall().when((prefs.radius_px - r).abs() < 0.1, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.radius_px = r; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            }))
                            .child(div().pl_2().text_xs().text_color(muted).child("Focus Ring:"))
                            .children([0.0f32, 1.0, 1.5, 2.0].into_iter().map(|w| {
                                Button::new(SharedString::from(format!("sring-{w}"))).label(format!("{w}px")).xsmall().when((prefs.focus_ring_px - w).abs() < 0.1, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.focus_ring_px = w; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            })))
                        .child(h_flex().gap_1p5().flex_wrap().items_center()
                            .child(div().text_xs().text_color(muted).child("Density:"))
                            .children([DensityPreset::Compact, DensityPreset::Normal, DensityPreset::Relaxed].into_iter().map(|d| {
                                Button::new(SharedString::from(format!("sd-{d:?}"))).label(format!("{d:?}")).xsmall().when(prefs.density == d, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.density = d; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            }))
                            .child(div().pl_2().text_xs().text_color(muted).child("Keymap:"))
                            .children([KeymapPreset::Standard, KeymapPreset::Classic, KeymapPreset::Compact, KeymapPreset::Grid, KeymapPreset::Chord].into_iter().map(|kp| {
                                Button::new(SharedString::from(format!("skp-{}", kp.label()))).label(kp.label()).xsmall().when(prefs.keymap == kp, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.keymap = kp; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))
                            }))),
                )
                .child(
                    v_flex().p_4().gap_3().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Developer Mode, Crash Reports & Telemetry"))
                        .child(Switch::new("sw-dev").checked(prefs.developer_mode).label("Developer Mode (load local extensions & manifests)").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.developer_mode = *c; st.save_prefs(); }); })))
                        .child(Switch::new("sw-crash").checked(prefs.crash_reports_enabled).label("Crash reports (https://aaclient.cc.cd/api/v1/crashes)").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.crash_reports_enabled = *c; st.save_prefs(); }); })))
                        .child(Switch::new("sw-tel").checked(prefs.telemetry_enabled).label("Anonymous telemetry (optional)").on_click(cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.telemetry_enabled = *c; st.save_prefs(); }); }))),
                )
                .child(
                    v_flex().p_4().gap_2().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child("Updates & Releases"))
                        .child(div().text_xs().text_color(muted).child(release_status))
                        .child(h_flex().gap_2()
                            .child(Button::new("set-check-upd").icon(LucideIcon::Download).label("Check Updates").primary().small().on_click(cx.listener(|this, _, _, cx| {
                                let url = this.store.read(cx).prefs.release_manifest_url.clone();
                                let msg = match fetch_release_manifest(&url) {
                                    Ok(m) => {
                                        let cur = env!("CARGO_PKG_VERSION");
                                        let t = if m.version == cur { format!("Up to date (v{cur})") } else { format!("Update available: {} (running v{cur})", m.tag_name) };
                                        this.store.update(cx, |st, _| { st.latest_release = Some(m); st.release_status = t.clone(); });
                                        t
                                    }
                                    Err(e) => { let t = format!("Check failed: {e}"); this.store.update(cx, |st, _| st.release_status = t.clone()); t }
                                };
                                cx.emit(WorkbenchActionEvent::StatusMessage(msg));
                                cx.notify();
                            })))
                            .child(Button::new("set-dl-page").icon(LucideIcon::ExternalLink).label("Downloads Portal").ghost().small().on_click(|_, _, cx| cx.open_url("https://aaclient.cc.cd/downloads")))),
                )
                .into_any_element()
        } else if self.active_section == "themes" {
            v_flex()
                .flex_1().id("set-body-themes").overflow_y_scroll().p_6().gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child("Color Themes"))
                .child(h_flex().gap_2()
                    .child(Button::new("thm-volcano-dark").icon(LucideIcon::Moon).label("Volcano Cobalt (Dark)").small().when(prefs.active_theme_id.is_none() && prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.dark_mode = true; st.prefs.active_theme_id = None; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); })))
                    .child(Button::new("thm-volcano-light").icon(LucideIcon::Sun).label("Daylight Cobalt (Light)").small().when(prefs.active_theme_id.is_none() && !prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| { this.store.update(cx, |st, _| { st.prefs.dark_mode = false; st.prefs.active_theme_id = None; st.save_prefs(); }); cx.emit(WorkbenchActionEvent::PreferencesChanged); }))))
                .child(h_flex().gap_3().flex_wrap().children(installed_themes.into_iter().map(|(pkg_id, pal)| {
                    let active = prefs.active_theme_id.as_deref() == Some(pal.id.as_str());
                    let p_apply = pal.clone();
                    let sw_bg = crate::state::parse_hex_color(&pal.background).unwrap_or(card);
                    let sw_pri = crate::state::parse_hex_color(&pal.primary).unwrap_or(cx.theme().primary);
                    let sw_fg = crate::state::parse_hex_color(&pal.foreground).unwrap_or(fg);
                    v_flex().w(px(210.)).p_3().gap_2().rounded_md().border_1().border_color(if active { cx.theme().ring } else { cx.theme().border }).bg(sw_bg)
                        .child(h_flex().justify_between().child(div().text_sm().font_weight(FontWeight::BOLD).text_color(sw_fg).child(pal.name.clone())).child(div().size(px(14.)).rounded_full().bg(sw_pri)))
                        .child(div().text_xs().text_color(muted).child(format!("{} · {}", pal.mode, pkg_id)))
                        .child(Button::new(SharedString::from(format!("thm-ap-{}", pal.id))).label(if active { "Active" } else { "Apply" }).xsmall().when(active, |b| b.primary()).on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::ApplyTheme(p_apply.clone())))))
                })))
                .into_any_element()
        } else {
            let Some(g) = groups.into_iter().find(|g| g.owner_id == self.active_section) else {
                return div().size_full().child(h_flex().size_full().child(nav).child(div().p_6().text_sm().text_color(muted).child("Select a settings section."))).into_any_element();
            };
            v_flex()
                .flex_1().id(SharedString::from(format!("set-body-{}", g.owner_id))).overflow_y_scroll().p_6().gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child(format!("{} Settings", g.owner_name)))
                .child(div().text_xs().text_color(muted).child(format!("Dynamically contributed by {} ({})", g.owner_id, g.owner_kind.label())))
                .children(g.fields.into_iter().map(|field| {
                    let key = field.key.clone();
                    let cur_bool = self.store.read(cx).registry.setting_bool(&key, field.default.as_bool().unwrap_or(false));
                    let cur_str = self.store.read(cx).registry.setting_string(&key, field.default.as_str().unwrap_or(""));
                    v_flex().p_4().gap_2().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                        .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(field.title.clone()))
                        .child(div().text_xs().text_color(muted).child(field.description.clone()))
                        .child(match field.field_type {
                            SettingFieldType::Boolean => {
                                let k = key.clone();
                                Switch::new(SharedString::from(format!("dyn-sw-{k}"))).checked(cur_bool).label(if cur_bool { "Enabled" } else { "Disabled" })
                                    .on_click(cx.listener(move |this, c, _, cx| { this.store.update(cx, |st, _| st.registry.set_setting(k.clone(), Value::Bool(*c))); cx.emit(WorkbenchActionEvent::StatusMessage(format!("Updated {k}"))); }))
                                    .into_any_element()
                            }
                            SettingFieldType::Select => h_flex().gap_1p5().flex_wrap().children(field.options.into_iter().map(|opt| {
                                let k = key.clone();
                                let val = opt.clone();
                                let active = cur_str == opt;
                                Button::new(SharedString::from(format!("dyn-sel-{k}-{opt}"))).label(opt).xsmall().when(active, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| { this.store.update(cx, |st, _| st.registry.set_setting(k.clone(), Value::String(val.clone()))); cx.notify(); }))
                            })).into_any_element(),
                            _ => div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(fg).child(format!("Current value: {cur_str}")).into_any_element(),
                        })
                }))
                .into_any_element()
        };

        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.store.update(cx, |st, _| st.focused_pane = "center".into()); cx.notify(); }))
            .child(h_flex().size_full().bg(card).rounded(px(radius)).border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 })).border_color(border).overflow_hidden().child(nav).child(body))
            .into_any_element()
    }
}

fn nav_row(
    id: impl Into<SharedString>,
    active: bool,
    icon: LucideIcon,
    label: &str,
    hover_bg: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id.into())
        .px_2().py_1p5().gap_2().rounded_sm().items_center().cursor_pointer()
        .when(active, |el| el.bg(hover_bg))
        .hover(|s| s.bg(hover_bg))
        .on_click(on_click)
        .child(Icon::new(icon).xsmall().text_color(if active { Hsla::from(rgba(0x60a5faff)) } else { muted }))
        .child(div().text_xs().text_color(fg).truncate().child(label.to_string()))
}

// ============================================================================
// 3. Generic Extension / Driver Workbench Panel
// ============================================================================

pub struct ExtensionWorkbenchPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    manifest: PackageManifest,
}

impl ExtensionWorkbenchPanel {
    pub fn new(store: Entity<WorkbenchStore>, manifest: PackageManifest, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), store, manifest }
    }
}

impl EventEmitter<PanelEvent> for ExtensionWorkbenchPanel {}
impl EventEmitter<WorkbenchActionEvent> for ExtensionWorkbenchPanel {}
impl Focusable for ExtensionWorkbenchPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for ExtensionWorkbenchPanel {
    fn panel_name(&self) -> &'static str { "extension_workbench" }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for ExtensionWorkbenchPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> { Some(self.manifest.name.clone().into()) }
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tab_title_with_icon(resolve_icon(self.manifest.display_icon()), self.manifest.name.clone())
    }
}

impl Render for ExtensionWorkbenchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (focused, radius, ring_px, gap_px, gapped) = {
            let st = self.store.read(cx);
            (st.focused_pane == "center", st.prefs.radius_px, st.prefs.focus_ring_px, st.prefs.dock_gap_px, st.prefs.gapped_mode)
        };
        let m = self.manifest.clone();
        let (tint_fg, tint_bg) = package_tint(m.kind, &m.id);
        let frame_border = if focused && ring_px > 0.0 { cx.theme().ring } else { cx.theme().border };
        div()
            .size_full()
            .when(gapped, |el| el.p(px(gap_px * 0.5)))
            .bg(cx.theme().background)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.store.update(cx, |st, _| st.focused_pane = "center".into());
                cx.notify();
            }))
            .child(
        v_flex()
            .size_full().p_6().gap_4().bg(cx.theme().secondary).rounded(px(radius)).border(px(if focused && ring_px > 0.0 { ring_px } else { 1.0 })).border_color(frame_border).overflow_hidden()
            .child(
                h_flex().gap_3().items_center()
                    .child(div().size(px(48.)).rounded_lg().bg(tint_bg).border_1().border_color(tint_fg.opacity(0.4)).flex().items_center().justify_center().child(Icon::new(resolve_icon(m.display_icon())).large().text_color(tint_fg)))
                    .child(v_flex()
                        .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child(m.name.clone()))
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{} · v{} · adapter: {}", m.id, m.version, m.adapter.as_deref().unwrap_or("external:stdio"))))),
            )
            .child(
                v_flex().p_4().gap_2().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                    .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(cx.theme().foreground).child("Workbench Extension Host"))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(m.description.clone()))
                    .child(h_flex().gap_2().pt_2()
                        .child(Button::new("wb-det").icon(LucideIcon::Info).label("Details & Welcome").small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone())))))
                        .when(!self.manifest.settings_schema.is_empty(), |el| {
                            let id = self.manifest.id.clone();
                            el.child(Button::new("wb-cfg").icon(LucideIcon::Settings).label("Configure").small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings { section: Some(id.clone()) }))))
                        })),
            ))
    }
}
