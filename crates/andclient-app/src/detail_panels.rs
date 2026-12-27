//! Rich Extension/Driver/Theme Details & Welcome page (two-column layout with inner tabs),
//! full categorized Settings Studio (live search, User/Workspace scope, JSON view, zoom/reset,
//! expandable category tree, crisp checkboxes, all 10 built-in + marketplace themes),
//! and generic Extension Workbench panel.

use crate::icons::{package_tint, resolve_icon};
use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{WorkbenchStore, builtin_themes, control_radius, control_size, parse_hex_color};
use andclient_core::{
    DensityPreset, KeymapPreset, PackageKind, PackageManifest, SettingFieldType, UiPreferences,
};
use andclient_drivers::fetch_release_manifest;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{Panel, ToggleZoom};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use std::collections::BTreeSet;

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
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for PackageDetailPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.manifest.clone();
        let (installed_rec, req_ext_enabled, req_ext_manifest, attached_drivers) = {
            let st = self.store.read(cx);
            let rec = st.registry.find(&m.id).cloned();
            let req_ok = m.requires_extension.as_deref().map(|r| st.registry.is_enabled(r)).unwrap_or(true);
            let req_man = m.requires_extension.as_deref().and_then(|r| st.find_catalog_manifest(r));
            let deps: Vec<_> = if m.kind == PackageKind::Extension {
                st.registry.installed_drivers_for_extension(&m.id).into_iter().map(|p| p.manifest.clone()).collect()
            } else {
                Vec::new()
            };
            (rec, req_ok, req_man, deps)
        };
        let is_installed = installed_rec.is_some();
        let is_enabled = installed_rec.as_ref().map(|r| r.enabled).unwrap_or(false);
        let (tint_fg, tint_bg) = package_tint(m.kind, &m.id);
        let card = cx.theme().tab_active;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let ok = cx.theme().success;
        let warn = cx.theme().warning;

        let main_col = match self.inner_tab {
            "features" => v_flex()
                .flex_1()
                .min_w_0()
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
                            h_flex().justify_between().items_center().gap_2()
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
                .min_w_0()
                .h(px(420.))
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(Editor::new(&self.manifest_editor).size_full().readonly(true).bordered(false))
                .into_any_element(),
            _ => v_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .when(!m.themes.is_empty(), |el| {
                    el.child(
                        v_flex().p_4().gap_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                            .child(div().text_sm().font_weight(FontWeight::BOLD).text_color(fg).child(format!("Theme Palettes ({})", m.themes.len())))
                            .child(h_flex().gap_2p5().flex_wrap().children(m.themes.iter().cloned().map(|t| {
                                let bg_sw = parse_hex_color(&t.background).unwrap_or(card);
                                let pri_sw = parse_hex_color(&t.primary).unwrap_or(tint_fg);
                                let fg_sw = parse_hex_color(&t.foreground).unwrap_or(fg);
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
                                    div().text_xs().text_color(muted).child(line.replace("**", ""))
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

        v_flex()
            .id(SharedString::from(format!("pkg-det-scroll-{}", m.id)))
            .size_full()
            .overflow_y_scroll()
            .bg(card)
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
                        v_flex().flex_1().min_w_0().gap_1p5()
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
            .child(
                h_flex().gap_2()
                    .children([("details", "DETAILS"), ("features", "FEATURES"), ("manifest", "MANIFEST")].into_iter().map(|(key, label)| {
                        let active = self.inner_tab == key;
                        div()
                            .id(SharedString::from(format!("det-tab-{key}")))
                            .px_3().py_1().rounded_md().border_1()
                            .cursor_pointer()
                            .bg(if active { cx.theme().list_active } else { Hsla::from(rgba(0x00000000)) })
                            .border_color(if active { cx.theme().ring } else { Hsla::from(rgba(0x00000000)) })
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(if active { fg } else { muted })
                            .on_click(cx.listener(move |this, _, _, cx| { this.inner_tab = key; cx.notify(); }))
                            .child(label)
                    })),
            )
            .child(h_flex().gap_5().items_start().child(main_col).child(meta_col))
    }
}

fn meta_row(label: &str, value: &str, cx: &App) -> impl IntoElement {
    h_flex().justify_between().gap_2()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label.to_string()))
        .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().foreground).truncate().child(value.to_string()))
}

// ============================================================================
// 2. Full Categorized Settings Studio Panel
// ============================================================================

pub struct SettingsPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    search_input: Entity<InputState>,
    search_query: String,
    scope: &'static str, // "user" | "workspace"
    json_mode: bool,
    json_editor: Entity<EditorState>,
    active_section: String,
    expanded_cats: BTreeSet<String>,
    _subs: Vec<Subscription>,
}

impl SettingsPanel {
    pub fn new(
        store: Entity<WorkbenchStore>,
        section: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let json_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json".to_string())
                .line_number(true)
                .soft_wrap(false)
        });
        let sub = cx.subscribe_in(&search_input, window, |this, s, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = s.read(cx).value().to_string();
                cx.notify();
            }
        });
        let mut expanded_cats = BTreeSet::new();
        expanded_cats.insert("workbench".into());
        expanded_cats.insert("application".into());
        expanded_cats.insert("extensions".into());

        let initial_section = match section.as_deref() {
            Some("core") | None => "commonly_used".to_string(),
            Some(other) => other.to_string(),
        };
        let mut panel = Self {
            focus_handle: cx.focus_handle(),
            store,
            search_input,
            search_query: String::new(),
            scope: "user",
            json_mode: false,
            json_editor,
            active_section: initial_section,
            expanded_cats,
            _subs: vec![sub],
        };
        panel.refresh_json(window, cx);
        panel
    }

    fn refresh_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let json = {
            let st = self.store.read(cx);
            serde_json::to_string_pretty(&serde_json::json!({
                "scope": self.scope,
                "preferences": st.prefs,
                "extensionSettings": st.registry.setting_values,
            }))
            .unwrap_or_default()
        };
        self.json_editor.update(cx, |ed, cx| ed.set_value(json, window, cx));
    }

    fn matches_query(&self, title: &str, desc: &str) -> bool {
        let q = self.search_query.trim().to_ascii_lowercase();
        q.is_empty()
            || title.to_ascii_lowercase().contains(&q)
            || desc.to_ascii_lowercase().contains(&q)
    }

    fn select_builtin_theme(&mut self, preset: &str, cx: &mut Context<Self>) {
        let spec = builtin_themes().iter().find(|t| t.name == preset);
        let (dark, hc) = spec.map(|s| (s.dark, s.high_contrast)).unwrap_or((true, false));
        self.store.update(cx, |st, _| {
            st.prefs.theme_preset = preset.to_string();
            st.prefs.theme_name = preset.to_string();
            st.prefs.dark_mode = dark;
            st.prefs.high_contrast = hc;
            st.prefs.active_theme_id = None;
            st.save_prefs();
        });
        cx.emit(WorkbenchActionEvent::PreferencesChanged);
        cx.notify();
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
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (prefs, groups, installed_themes, release_status) = {
            let st = self.store.read(cx);
            (
                st.prefs.clone(),
                st.registry.contributed_settings(),
                st.registry.installed_themes(),
                st.release_status.clone(),
            )
        };
        let border = cx.theme().border;
        let card = cx.theme().tab_active;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let ring = cx.theme().ring;
        let sel_bg = cx.theme().list_active;
        let ctrl_sz = control_size(prefs.density);
        let filtering = !self.search_query.trim().is_empty();

        // Top studio header: flat crisp Search settings + right actions (JSON / Reset / Fullscreen)
        let header = v_flex()
            .px_6()
            .pt_4()
            .pb_3()
            .gap_3()
            .bg(cx.theme().tab_bar)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        h_flex()
                            .flex_1()
                            .h(px(34.))
                            .px_2p5()
                            .gap_2()
                            .rounded(px(control_radius(prefs.radius_px)))
                            .bg(cx.theme().background)
                            .border_1()
                            .border_color(cx.theme().input)
                            .items_center()
                            .child(Icon::new(LucideIcon::Search).small().text_color(muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.search_input).appearance(false).focus_bordered(false).small()),
                            )
                            .when(filtering, |el| {
                                el.child(
                                    Button::new("set-search-clr")
                                        .icon(LucideIcon::X)
                                        .ghost()
                                        .xsmall()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.search_query.clear();
                                            this.search_input.update(cx, |i, cx| i.set_value("", window, cx));
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                Button::new("set-json-toggle")
                                    .icon(LucideIcon::Braces)
                                    .label(if self.json_mode { "UI" } else { "JSON" })
                                    .tooltip("Toggle Settings JSON View")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.json_mode = !this.json_mode;
                                        if this.json_mode {
                                            this.refresh_json(window, cx);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("set-reset-defaults")
                                    .icon(LucideIcon::RotateCcw)
                                    .tooltip("Reset layout & appearance preferences to defaults")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.store.update(cx, |st, _| {
                                            st.prefs = UiPreferences::default();
                                            st.save_prefs();
                                        });
                                        this.refresh_json(window, cx);
                                        cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                        cx.emit(WorkbenchActionEvent::StatusMessage("Reset preferences to defaults".into()));
                                    })),
                            )
                            .child(
                                Button::new("set-fullscreen")
                                    .icon(LucideIcon::Maximize2)
                                    .tooltip("Toggle Fullscreen / Maximize Panel (⇧Esc)")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(ToggleZoom), cx);
                                    }),
                            ),
                    ),
            )
            // Scope underline tabs: User | Workspace
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .children([("user", "User"), ("workspace", "Workspace")].into_iter().map(|(key, label)| {
                                let active = self.scope == key;
                                div()
                                    .id(SharedString::from(format!("set-scope-{key}")))
                                    .px_3().py_1().rounded_md().border_1()
                                    .cursor_pointer()
                                    .bg(if active { sel_bg } else { Hsla::from(rgba(0x00000000)) })
                                    .border_color(if active { ring } else { Hsla::from(rgba(0x00000000)) })
                                    .text_sm()
                                    .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                                    .text_color(if active { fg } else { muted })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.scope = key;
                                        if this.json_mode {
                                            this.refresh_json(window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(label)
                            })),
                    )
                    .child(
                        div()
                            .pb_2()
                            .text_xs()
                            .text_color(muted)
                            .child(if self.scope == "user" { "Global preferences across all workspaces" } else { "Active workspace overrides (stored locally)" }),
                    ),
            );

        // Expandable left category tree
        let wb_exp = self.expanded_cats.contains("workbench");
        let app_exp = self.expanded_cats.contains("application");
        let ext_exp = self.expanded_cats.contains("extensions");

        let nav = v_flex()
            .id("set-nav-tree")
            .w(px(236.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .p_3()
            .gap_0p5()
            .bg(cx.theme().tab_bar)
            .child(tree_item("set-cat-common", self.active_section == "commonly_used", 0, "Commonly Used", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                this.active_section = "commonly_used".into(); this.json_mode = false; cx.notify();
            })))
            .child(tree_group_header("set-grp-wb", wb_exp, "Workbench", fg, muted, cx.listener(|this, _, _, cx| {
                if !this.expanded_cats.remove("workbench") { this.expanded_cats.insert("workbench".into()); }
                cx.notify();
            })))
            .when(wb_exp, |el| {
                el.child(tree_item("set-cat-appearance", self.active_section == "themes", 1, &format!("Color Themes ({})", builtin_themes().len() + installed_themes.len()), sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "themes".into(); this.json_mode = false; cx.notify();
                })))
                .child(tree_item("set-cat-layout", self.active_section == "layout", 1, "Layout & Panels", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "layout".into(); this.json_mode = false; cx.notify();
                })))
                .child(tree_item("set-cat-tabs", self.active_section == "tabs", 1, "Tabs & Rounding", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "tabs".into(); this.json_mode = false; cx.notify();
                })))
                .child(tree_item("set-cat-window", self.active_section == "window", 1, "Window & Density", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "window".into(); this.json_mode = false; cx.notify();
                })))
            })
            .child(tree_group_header("set-grp-app", app_exp, "Application", fg, muted, cx.listener(|this, _, _, cx| {
                if !this.expanded_cats.remove("application") { this.expanded_cats.insert("application".into()); }
                cx.notify();
            })))
            .when(app_exp, |el| {
                el.child(tree_item("set-cat-privacy", self.active_section == "privacy", 1, "Developer & Telemetry", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "privacy".into(); this.json_mode = false; cx.notify();
                })))
                .child(tree_item("set-cat-updates", self.active_section == "updates", 1, "Updates & Releases", sel_bg, ring, fg, muted, cx.listener(|this, _, _, cx| {
                    this.active_section = "updates".into(); this.json_mode = false; cx.notify();
                })))
            })
            .child(tree_group_header("set-grp-ext", ext_exp, "Extensions", fg, muted, cx.listener(|this, _, _, cx| {
                if !this.expanded_cats.remove("extensions") { this.expanded_cats.insert("extensions".into()); }
                cx.notify();
            })))
            .when(ext_exp, |el| {
                el.children(groups.iter().map(|g| {
                    let id = g.owner_id.clone();
                    let active = self.active_section == id;
                    tree_item(
                        SharedString::from(format!("set-cat-ext-{id}")),
                        active,
                        1,
                        &g.owner_name,
                        sel_bg, ring, fg, muted,
                        cx.listener(move |this, _, _, cx| {
                            this.active_section = id.clone();
                            this.json_mode = false;
                            cx.notify();
                        }),
                    )
                }))
            });

        // Right-hand scrollable body OR JSON editor
        let body: AnyElement = if self.json_mode {
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    h_flex()
                        .px_4().py_2().justify_between().items_center().bg(cx.theme().tab_bar)
                        .child(div().text_xs().text_color(muted).child("Read-only effective configuration JSON (edit controls in UI mode)"))
                        .child(Button::new("set-json-copy").icon(LucideIcon::Copy).label("Copy JSON").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(this.json_editor.read(cx).value().to_string()));
                            cx.emit(WorkbenchActionEvent::StatusMessage("Copied settings JSON".into()));
                        }))),
                )
                .child(div().flex_1().min_h_0().size_full().child(Editor::new(&self.json_editor).size_full().readonly(true).bordered(false)))
                .into_any_element()
        } else {
            let show_section = |target: &str| filtering || self.active_section == "commonly_used" || self.active_section == target;
            let show_themes = filtering || self.active_section == "themes" || self.active_section == "commonly_used";

            let mut content = v_flex()
                .id("set-content-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .px_8()
                .py_6()
                .gap_6();

            let heading_text = if filtering {
                format!("Search Results for \"{}\"", self.search_query.trim())
            } else {
                match self.active_section.as_str() {
                    "commonly_used" => "Commonly Used".to_string(),
                    "themes" => "Color Themes".to_string(),
                    "layout" => "Workbench > Layout & Panels".to_string(),
                    "tabs" => "Workbench > Tabs & Rounding".to_string(),
                    "window" => "Window > Density & Keymap".to_string(),
                    "privacy" => "Application > Developer & Telemetry".to_string(),
                    "updates" => "Application > Updates & Releases".to_string(),
                    other => groups.iter().find(|g| g.owner_id == other).map(|g| format!("Extensions > {}", g.owner_name)).unwrap_or_else(|| "Settings".to_string()),
                }
            };
            content = content.child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child(heading_text));

            // 1. Color Themes Grid (All 10 Built-in + Installed Marketplace Themes)
            if show_themes && (self.matches_query("Color Theme", "palette dark light high contrast cobalt violet nordic forest solarized rose graphite")) {
                let builtin_cards = builtin_themes().iter().map(|spec| {
                    let is_active = prefs.active_theme_id.is_none() && prefs.theme_preset.eq_ignore_ascii_case(spec.name);
                    let name = spec.name;
                    let sw_bg = Hsla::from(rgba(spec.background));
                    let sw_surf = Hsla::from(rgba(spec.surface));
                    let sw_brd = Hsla::from(rgba(spec.border));
                    let sw_pri = Hsla::from(rgba(spec.primary));
                    let sw_ring = Hsla::from(rgba(spec.ring));
                    let sw_fg = Hsla::from(rgba(spec.foreground));
                    let sw_mut = Hsla::from(rgba(spec.muted_fg));
                    v_flex()
                        .id(SharedString::from(format!("st-th-{name}")))
                        .w(px(196.))
                        .p_3()
                        .gap_2()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(sw_bg)
                        .border(px(if is_active { 2.0 } else { 1.0 }))
                        .border_color(if is_active { sw_ring } else { sw_brd })
                        .hover(|s| s.border_color(sw_ring))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_builtin_theme(name, cx)))
                        .child(
                            h_flex().justify_between().items_center()
                                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(sw_fg).child(name))
                                .child(h_flex().gap_1()
                                    .child(div().size(px(10.)).rounded_full().bg(sw_pri))
                                    .child(div().size(px(10.)).rounded_full().bg(sw_ring))),
                        )
                        .child(div().h(px(22.)).w_full().rounded_sm().bg(sw_surf).border_1().border_color(sw_brd))
                        .child(
                            h_flex().justify_between().items_center()
                                .child(div().text_xs().text_color(sw_mut).child(if spec.high_contrast { "High Contrast" } else if spec.dark { "Dark" } else { "Light" }))
                                .when(is_active, |el| el.child(div().px_1p5().py_0p5().rounded_sm().bg(sw_pri).text_xs().text_color(Hsla::from(rgba(0xffffffff))).child("Active"))),
                        )
                });

                let mkt_cards = installed_themes.into_iter().map(|(pkg_id, pal)| {
                    let active = prefs.active_theme_id.as_deref() == Some(pal.id.as_str());
                    let p_apply = pal.clone();
                    let sw_bg = parse_hex_color(&pal.background).unwrap_or(card);
                    let sw_pri = parse_hex_color(&pal.primary).unwrap_or(cx.theme().primary);
                    let sw_fg = parse_hex_color(&pal.foreground).unwrap_or(fg);
                    v_flex()
                        .id(SharedString::from(format!("st-mth-{}", pal.id)))
                        .w(px(196.)).p_3().gap_2().rounded_md().cursor_pointer()
                        .border(px(if active { 2.0 } else { 1.0 }))
                        .border_color(if active { ring } else { border })
                        .bg(sw_bg)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::ApplyTheme(p_apply.clone()))))
                        .child(h_flex().justify_between().items_center()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(sw_fg).truncate().child(pal.name.clone()))
                            .child(div().size(px(11.)).rounded_full().bg(sw_pri)))
                        .child(div().text_xs().text_color(muted).child(format!("{} · {}", pal.mode, pkg_id)))
                });

                content = content.child(
                    v_flex().gap_2p5()
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Workbench: Color Theme"))
                        .child(div().text_xs().text_color(muted).child("Applies immediately across all panels, tabs, borders, inputs, tables, buttons, and modals."))
                        .child(h_flex().gap_2p5().flex_wrap().children(builtin_cards).children(mkt_cards)),
                );
            }

            // 2. Layout & Panels
            if show_section("layout") {
                if self.matches_query("Outer Panel Gaps", "Floating gap spacing between workspace panels") {
                    content = content.child(setting_check_row(
                        "chk-gapped",
                        "Workbench: Outer Panel Gaps",
                        "Separate top-level panels with a crisp floating outer margin instead of edge-to-edge dividers.",
                        prefs.gapped_mode,
                        fg, muted,
                        cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, _| { st.prefs.gapped_mode = *c; st.save_prefs(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        }),
                    ));
                }
                if self.matches_query("Activity Bar Visibility", "Show or hide left icon navigation rail") {
                    content = content.child(setting_check_row(
                        "chk-actbar",
                        "Workbench > Activity Bar: Visible",
                        "Display the vertical icon rail attached flush to the Primary Side Bar.",
                        prefs.show_activity_bar,
                        fg, muted,
                        cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, _| { st.prefs.show_activity_bar = *c; st.save_prefs(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        }),
                    ));
                }
                if self.matches_query("Status Bar Visibility", "Show or hide bottom status bar") {
                    content = content.child(setting_check_row(
                        "chk-statbar",
                        "Workbench > Status Bar: Visible",
                        "Show active connection, session count, keymap, and live RSS telemetry along the bottom edge.",
                        prefs.show_status_bar,
                        fg, muted,
                        cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, _| { st.prefs.show_status_bar = *c; st.save_prefs(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        }),
                    ));
                }
                if self.matches_query("Panel Gap Size", "Outer spacing between floating panels pixels") {
                    content = content.child(setting_options_row(
                        "Workbench: Panel Gap (px)",
                        "Width of the breathing room between adjacent outer panels.",
                        fg, muted,
                        [0.0f32, 2.0, 4.0, 6.0, 8.0, 12.0].into_iter().map(|g| {
                            let active = (prefs.dock_gap_px - g).abs() < 0.1;
                            Button::new(SharedString::from(format!("sgap-{g}")))
                                .label(format!("{g:.0}px"))
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| {
                                        st.prefs.dock_gap_px = g;
                                        st.prefs.gapped_mode = g > 0.0;
                                        st.save_prefs();
                                    });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
            }

            // 3. Tabs & Rounding
            if show_section("tabs") {
                if self.matches_query("Curved Volcano Tabs", "Rounded active tab opening seamlessly into panel body") {
                    content = content.child(setting_check_row(
                        "chk-volcano",
                        "Workbench > Editor: Curved Volcano Tabs",
                        "Shape the active tab with curved top corners that open seamlessly into the panel body (close buttons appear on hover for inactive tabs).",
                        prefs.volcano_tabs,
                        fg, muted,
                        cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, _| { st.prefs.volcano_tabs = *c; st.save_prefs(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        }),
                    ));
                }
                if self.matches_query("Corner Rounding", "Radius for panels tabs buttons inputs") {
                    content = content.child(setting_options_row(
                        "Workbench: Corner Rounding (px)",
                        "Controls rounding across outer panel frames, curved active tabs, buttons, and menus.",
                        fg, muted,
                        [0.0f32, 4.0, 6.0, 8.0, 10.0, 12.0, 16.0].into_iter().map(|r| {
                            let active = (prefs.radius_px - r).abs() < 0.1;
                            Button::new(SharedString::from(format!("srad-{r}")))
                                .label(format!("{r:.0}px"))
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| { st.prefs.radius_px = r; st.save_prefs(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
                if self.matches_query("Focus Ring Thickness", "Active panel border width") {
                    content = content.child(setting_options_row(
                        "Workbench: Active Panel Border Width",
                        "Highlight width applied to the focused panel's outer border.",
                        fg, muted,
                        [0.0f32, 1.0, 1.5, 2.0].into_iter().map(|w| {
                            let active = (prefs.focus_ring_px - w).abs() < 0.1;
                            Button::new(SharedString::from(format!("sring-{w}")))
                                .label(format!("{w}px"))
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| { st.prefs.focus_ring_px = w; st.save_prefs(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
            }

            // 4. Window & Density
            if show_section("window") {
                if self.matches_query("Density Layout", "Compact normal relaxed spacing inputs buttons rows") {
                    content = content.child(setting_options_row(
                        "Window > Density: Layout",
                        "Controls the height and spacing of buttons, inputs, sidebar rows, and toolbars.",
                        fg, muted,
                        [DensityPreset::Compact, DensityPreset::Normal, DensityPreset::Relaxed].into_iter().map(|d| {
                            let active = prefs.density == d;
                            Button::new(SharedString::from(format!("sd-{d:?}")))
                                .label(format!("{d:?}"))
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| { st.prefs.density = d; st.save_prefs(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
                if self.matches_query("Keymap Profile", "Keyboard shortcut profile standard classic compact grid chord") {
                    content = content.child(setting_options_row(
                        "Window: Keymap Profile",
                        "Select the active shortcut profile displayed in the Status Bar and Command Palette.",
                        fg, muted,
                        [KeymapPreset::Standard, KeymapPreset::Classic, KeymapPreset::Compact, KeymapPreset::Grid, KeymapPreset::Chord].into_iter().map(|kp| {
                            let active = prefs.keymap == kp;
                            Button::new(SharedString::from(format!("skp-{}", kp.label())))
                                .label(kp.label())
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| { st.prefs.keymap = kp; st.save_prefs(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
                if self.matches_query("Terminal Font Nerd Font", "Monospace icons powerline glyphs terminal font") {
                    let mut opts: Vec<(String, String)> = vec![("".into(), "Auto (Nerd Font)".into())];
                    for f in crate::terminal::detect_nerd_fonts() {
                        opts.push((f.clone(), f.clone()));
                    }
                    for fallback in ["Menlo", "SF Mono", "Courier New"] {
                        opts.push((fallback.into(), fallback.into()));
                    }
                    let (resolved, is_nf) = crate::terminal::resolve_terminal_font(&prefs.terminal_font, &prefs.mono_font);
                    content = content.child(setting_options_row(
                        "Terminal: Font Family (Nerd Font)",
                        &format!("Active: {} ({})", resolved, if is_nf { "Nerd Font icons enabled" } else { "standard monospace" }),
                        fg, muted,
                        opts.into_iter().map(|(val, lbl)| {
                            let active = prefs.terminal_font == val;
                            Button::new(SharedString::from(format!("stf-{lbl}")))
                                .label(lbl)
                                .with_size(ctrl_sz)
                                .when(active, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| { st.prefs.terminal_font = val.clone(); st.save_prefs(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                }))
                        }),
                    ));
                }
            }

            // 5. Developer, Crash Reports & Telemetry
            if show_section("privacy") {
                if self.matches_query("Developer Mode", "Load local extension and driver manifests") {
                    content = content.child(setting_check_row(
                        "chk-dev",
                        "Application: Developer Mode",
                        "Enable loading local extension folders, unpacked manifests, and driver diagnostics.",
                        prefs.developer_mode,
                        fg, muted,
                        cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.developer_mode = *c; st.save_prefs(); }); cx.notify(); }),
                    ));
                }
                if self.matches_query("Crash Reports", "Upload crash diagnostics to platform") {
                    content = content.child(setting_check_row(
                        "chk-crash",
                        "Application > Telemetry: Crash Reports",
                        "Send crash diagnostics to https://aaclient.cc.cd/api/v1/crashes when unexpected errors occur.",
                        prefs.crash_reports_enabled,
                        fg, muted,
                        cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.crash_reports_enabled = *c; st.save_prefs(); }); cx.notify(); }),
                    ));
                }
                if self.matches_query("Anonymous Telemetry", "Usage stats opt out") {
                    content = content.child(setting_check_row(
                        "chk-tel",
                        "Application > Telemetry: Anonymous Usage Metrics",
                        "Optional anonymized feature counters to improve performance and reliability.",
                        prefs.telemetry_enabled,
                        fg, muted,
                        cx.listener(|this, c, _, cx| { this.store.update(cx, |st, _| { st.prefs.telemetry_enabled = *c; st.save_prefs(); }); cx.notify(); }),
                    ));
                }
            }

            // 6. Updates & Releases
            if show_section("updates") && self.matches_query("Updates Releases", "Check release manifest downloads") {
                content = content.child(
                    v_flex().gap_2().pt_2()
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Application: Updates & Releases"))
                        .child(div().text_xs().text_color(muted).child(release_status))
                        .child(h_flex().gap_2()
                            .child(Button::new("set-check-upd").icon(LucideIcon::Download).label("Check Updates").primary().with_size(ctrl_sz).on_click(cx.listener(|this, _, _, cx| {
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
                            .child(Button::new("set-dl-page").icon(LucideIcon::ExternalLink).label("Downloads Portal").ghost().with_size(ctrl_sz).on_click(|_, _, cx| cx.open_url("https://aaclient.cc.cd/downloads")))),
                );
            }

            // 7. Dynamically contributed Extension / Driver Settings
            for g in groups {
                if !filtering && self.active_section != g.owner_id {
                    continue;
                }
                for field in g.fields {
                    if !self.matches_query(&field.title, &field.description) && !self.matches_query(&g.owner_name, &field.key) {
                        continue;
                    }
                    let key = field.key.clone();
                    let cur_bool = self.store.read(cx).registry.setting_bool(&key, field.default.as_bool().unwrap_or(false));
                    let cur_str = self.store.read(cx).registry.setting_string(&key, field.default.as_str().unwrap_or(""));
                    let full_title = format!("{}: {}", g.owner_name, field.title);
                    content = content.child(match field.field_type {
                        SettingFieldType::Boolean => {
                            let k = key.clone();
                            setting_check_row(
                                SharedString::from(format!("dyn-chk-{k}")),
                                &full_title,
                                &field.description,
                                cur_bool,
                                fg, muted,
                                cx.listener(move |this, c, _, cx| {
                                    this.store.update(cx, |st, _| st.registry.set_setting(k.clone(), Value::Bool(*c)));
                                    cx.emit(WorkbenchActionEvent::StatusMessage(format!("Updated {k}")));
                                    cx.notify();
                                }),
                            )
                            .into_any_element()
                        }
                        SettingFieldType::Select => setting_options_row(
                            &full_title,
                            &field.description,
                            fg, muted,
                            field.options.into_iter().map(|opt| {
                                let k = key.clone();
                                let val = opt.clone();
                                let active = cur_str == opt;
                                Button::new(SharedString::from(format!("dyn-sel-{k}-{opt}")))
                                    .label(opt)
                                    .with_size(ctrl_sz)
                                    .when(active, |b| b.primary())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |st, _| st.registry.set_setting(k.clone(), Value::String(val.clone())));
                                        cx.notify();
                                    }))
                            }),
                        )
                        .into_any_element(),
                        _ => v_flex().gap_1().pb_3()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(full_title))
                            .child(div().text_xs().text_color(muted).child(field.description.clone()))
                            .child(div().px_2p5().py_1().rounded_md().bg(cx.theme().background).border_1().border_color(cx.theme().input).text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(fg).child(cur_str))
                            .into_any_element(),
                    });
                }
            }

            content.into_any_element()
        };

        v_flex()
            .size_full()
            .bg(card)
            .overflow_hidden()
            .child(header)
            .child(h_flex().flex_1().min_h_0().child(nav).child(body))
    }
}

fn tree_group_header(
    id: impl Into<SharedString>,
    expanded: bool,
    label: &str,
    fg: Hsla,
    muted: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id.into())
        .px_2().py_1p5().gap_1p5().rounded_sm().items_center().cursor_pointer()
        .hover(|s| s.bg(muted.opacity(0.10)))
        .on_click(on_click)
        .child(Icon::new(if expanded { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted))
        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(label.to_string()))
}

fn tree_item(
    id: impl Into<SharedString>,
    active: bool,
    depth: usize,
    label: &str,
    sel_bg: Hsla,
    ring: Hsla,
    fg: Hsla,
    muted: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id.into())
        .pl(px(10.0 + depth as f32 * 14.0))
        .pr_2()
        .py_1p5()
        .rounded(px(4.))
        .border_1()
        .border_color(if active { ring } else { Hsla::from(rgba(0x00000000)) })
        .items_center()
        .cursor_pointer()
        .when(active, |el| el.bg(sel_bg))
        .hover(|s| s.bg(sel_bg.opacity(0.65)))
        .on_click(on_click)
        .child(div().text_xs().font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).text_color(if active { fg } else { muted }).truncate().child(label.to_string()))
}

fn setting_check_row(
    id: impl Into<SharedString>,
    title: &str,
    description: &str,
    checked: bool,
    fg: Hsla,
    _muted: Hsla,
    on_click: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    v_flex()
        .gap_1p5()
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(title.to_string()))
        .child(
            Checkbox::new(id.into())
                .checked(checked)
                .label(description.to_string())
                .on_click(on_click),
        )
}

fn setting_options_row<I, E>(
    title: &str,
    description: &str,
    fg: Hsla,
    muted: Hsla,
    options: I,
) -> impl IntoElement
where
    I: IntoIterator<Item = E>,
    E: IntoElement,
{
    v_flex()
        .gap_1p5()
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(title.to_string()))
        .child(div().text_xs().text_color(muted).child(description.to_string()))
        .child(h_flex().pt_1().gap_1p5().flex_wrap().children(options))
}

// ============================================================================
// 3. Generic Extension / Driver Workbench Panel
// ============================================================================

pub struct ExtensionWorkbenchPanel {
    focus_handle: FocusHandle,
    _store: Entity<WorkbenchStore>,
    manifest: PackageManifest,
}

impl ExtensionWorkbenchPanel {
    pub fn new(store: Entity<WorkbenchStore>, manifest: PackageManifest, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), _store: store, manifest }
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
    fn inner_padding(&self, _: &App) -> bool { false }
}

impl Render for ExtensionWorkbenchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.manifest.clone();
        let (tint_fg, tint_bg) = package_tint(m.kind, &m.id);
        v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .bg(cx.theme().tab_active)
            .overflow_hidden()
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
            )
    }
}
