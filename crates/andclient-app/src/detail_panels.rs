//! Package Details & Welcome tab (auto-opened after every install),
//! dynamic schema-driven Settings UI, and generic Extension/Driver Workbench tab.

use crate::icons::resolve_icon;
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
// 1. Package Details & Welcome Panel (Auto-opened on install or click)
// ============================================================================

pub struct PackageDetailPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    manifest: PackageManifest,
    just_installed: bool,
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
        let (installed_rec, req_ext_enabled, req_ext_manifest, attached_drivers) = {
            let st = self.store.read(cx);
            let rec = st.registry.find(&m.id).cloned();
            let req_ok = m
                .requires_extension
                .as_deref()
                .map(|r| st.registry.is_enabled(r))
                .unwrap_or(true);
            let req_man = m.requires_extension.as_deref().and_then(|r| st.find_catalog_manifest(r));
            let deps: Vec<_> = if m.kind == PackageKind::Extension {
                st.registry
                    .installed_drivers_for_extension(&m.id)
                    .into_iter()
                    .map(|p| p.manifest.clone())
                    .collect()
            } else {
                Vec::new()
            };
            (rec, req_ok, req_man, deps)
        };
        let is_installed = installed_rec.is_some();
        let is_enabled = installed_rec.as_ref().map(|r| r.enabled).unwrap_or(false);

        let bg = cx.theme().background;
        let card = cx.theme().secondary;
        let border = cx.theme().border;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;
        let ok = cx.theme().success;
        let warn = cx.theme().warning;

        v_flex()
            .id(SharedString::from(format!("pkg-det-scroll-{}", m.id)))
            .size_full()
            .overflow_y_scroll()
            .bg(bg)
            .p_6()
            .gap_5()
            .when(self.just_installed && is_installed, |el| {
                el.child(
                    h_flex()
                        .p_3()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(ok)
                        .bg(card)
                        .items_center()
                        .child(Icon::new(LucideIcon::CircleCheck).small().text_color(ok))
                        .child(div().text_sm().text_color(fg).child(format!("Installed {} v{} — icons, menus, commands, and settings are now active.", m.name, m.version))),
                )
            })
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .size(px(52.))
                                    .rounded_lg()
                                    .bg(card)
                                    .border_1()
                                    .border_color(border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(resolve_icon(m.display_icon())).large().text_color(accent)),
                            )
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(div().text_2xl().font_weight(FontWeight::BOLD).text_color(fg).child(m.name.clone()))
                                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(format!("v{}", m.version)))
                                            .when(m.verified, |el| el.child(Icon::new(LucideIcon::BadgeCheck).small().text_color(accent))),
                                    )
                                    .child(div().text_xs().text_color(muted).child(format!("{} · {} · {} · {}", m.id, m.kind.label(), m.author, m.license)))
                                    .child(div().text_sm().text_color(fg).child(m.description.clone())),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(!is_installed, |el| {
                                let mi = m.clone();
                                el.child(
                                    Button::new("det-install")
                                        .icon(LucideIcon::Download)
                                        .label("Install")
                                        .primary()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(WorkbenchActionEvent::InstallPackage(mi.clone()));
                                        })),
                                )
                            })
                            .when(is_installed, |el| {
                                let id_tog = m.id.clone();
                                let id_un = m.id.clone();
                                let id_set = m.id.clone();
                                let first_act = m.activity_items.first().map(|a| a.id.clone());
                                let driver_id = if m.kind == PackageKind::Driver { Some(m.id.clone()) } else { None };
                                el.child(
                                    Button::new("det-toggle")
                                        .icon(LucideIcon::Power)
                                        .label(if is_enabled { "Disable" } else { "Enable" })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(WorkbenchActionEvent::TogglePackageEnabled { id: id_tog.clone(), enabled: !is_enabled });
                                        })),
                                )
                                .child(
                                    Button::new("det-uninstall")
                                        .icon(LucideIcon::Trash)
                                        .label("Uninstall")
                                        .ghost()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(WorkbenchActionEvent::UninstallPackage { id: id_un.clone(), cascade: false });
                                        })),
                                )
                                .when(!m.settings_schema.is_empty(), |row| {
                                    row.child(
                                        Button::new("det-settings")
                                            .icon(LucideIcon::Settings)
                                            .label("Configure")
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(WorkbenchActionEvent::OpenSettings { section: Some(id_set.clone()) });
                                            })),
                                    )
                                })
                                .when_some(first_act, |row, act_id| {
                                    row.child(
                                        Button::new("det-open-view")
                                            .icon(LucideIcon::ArrowRight)
                                            .label("Open Sidebar View")
                                            .primary()
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(WorkbenchActionEvent::OpenSidebar(act_id.clone()));
                                            })),
                                    )
                                })
                                .when_some(driver_id, |row, did| {
                                    let is_db = m.engine_kind().is_some();
                                    if is_db {
                                        row.child(
                                            Button::new("det-new-conn")
                                                .icon(LucideIcon::Plus)
                                                .label("New Connection")
                                                .primary()
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(WorkbenchActionEvent::OpenNewConnection { initial_driver_id: Some(did.clone()) });
                                                })),
                                        )
                                    } else {
                                        let m_wb = m.clone();
                                        row.child(
                                            Button::new("det-open-wb")
                                                .icon(LucideIcon::Play)
                                                .label("Open Workbench")
                                                .primary()
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(WorkbenchActionEvent::OpenExtensionWorkbench(m_wb.clone()));
                                                })),
                                        )
                                    }
                                })
                            })
                            .when(!m.repo_url.is_empty(), |el| {
                                let url = m.repo_url.clone();
                                el.child(
                                    Button::new("det-repo")
                                        .icon(LucideIcon::ExternalLink)
                                        .label("Repository")
                                        .ghost()
                                        .on_click(move |_, _, cx| cx.open_url(&url)),
                                )
                            }),
                    ),
            )
            // Dependency card for drivers
            .when_some(m.requires_extension.clone(), |el, req_id| {
                el.child(
                    h_flex()
                        .p_4()
                        .gap_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(if req_ext_enabled { border } else { warn })
                        .bg(card)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(if req_ext_enabled { LucideIcon::CircleCheck } else { LucideIcon::TriangleAlert }).small().text_color(if req_ext_enabled { ok } else { warn }))
                                .child(div().text_sm().text_color(fg).child(format!(
                                    "Requires parent extension: {} — {}",
                                    req_id,
                                    if req_ext_enabled { "Installed & Active" } else { "Missing (direct driver install will be denied)" }
                                ))),
                        )
                        .when(!req_ext_enabled, |row| {
                            row.when_some(req_ext_manifest.clone(), |r2, rm| {
                                r2.child(
                                    Button::new("det-inst-req")
                                        .icon(LucideIcon::Download)
                                        .label(format!("Install {}", rm.name))
                                        .primary()
                                        .small()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(WorkbenchActionEvent::InstallPackage(rm.clone()));
                                        })),
                                )
                            })
                        }),
                )
            })
            // Theme swatches if theme package
            .when(!m.themes.is_empty(), |el| {
                el.child(
                    v_flex()
                        .p_4()
                        .gap_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("Included Themes ({})", m.themes.len())))
                        .child(
                            h_flex()
                                .gap_2p5()
                                .flex_wrap()
                                .children(m.themes.iter().cloned().map(|t| {
                                    let bg_sw = crate::state::parse_hex_color(&t.background).unwrap_or(bg);
                                    let pri_sw = crate::state::parse_hex_color(&t.primary).unwrap_or(accent);
                                    let t_apply = t.clone();
                                    v_flex()
                                        .w(px(190.))
                                        .p_3()
                                        .gap_2()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(border)
                                        .bg(bg_sw)
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(crate::state::parse_hex_color(&t.foreground).unwrap_or(fg)).child(t.name.clone()))
                                                .child(div().size(px(12.)).rounded_full().bg(pri_sw)),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!("det-thm-{}", t.id)))
                                                .label("Apply Theme")
                                                .xsmall()
                                                .when(is_installed, |b| b.primary())
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(WorkbenchActionEvent::ApplyTheme(t_apply.clone()));
                                                })),
                                        )
                                })),
                        ),
                )
            })
            // Welcome markdown guide (rendered cleanly as readable structured text)
            .when(!m.welcome_markdown.is_empty(), |el| {
                el.child(
                    v_flex()
                        .p_4()
                        .gap_1p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Welcome Guide"))
                        .children(m.welcome_markdown.lines().map(|line| {
                            let clean = line.trim();
                            if let Some(h) = clean.strip_prefix("# ") {
                                div().text_lg().font_weight(FontWeight::BOLD).text_color(fg).child(h.to_string())
                            } else if let Some(h) = clean.strip_prefix("## ") {
                                div().pt_1().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(accent).child(h.to_string())
                            } else {
                                div().text_xs().text_color(muted).child(line.to_string())
                            }
                        })),
                )
            })
            // Contributions summary (icons, menus, commands, settings, connection fields, attached drivers)
            .child(
                v_flex()
                    .p_4()
                    .gap_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Contributed UI & API Surface"))
                    .child(div().text_xs().text_color(muted).child(format!(
                        "Activity Bar Icons: {} · Sidebar Views: {} · Menus: {} · Commands: {} · Settings: {} · Connection Fields: {}",
                        m.activity_items.len(),
                        m.sidebar_views.len(),
                        m.menus.len(),
                        m.commands.len(),
                        m.settings_schema.len(),
                        m.connection_fields.len()
                    )))
                    .when(!m.activity_items.is_empty(), |el| {
                        el.child(
                            h_flex().gap_2().flex_wrap().children(m.activity_items.iter().map(|a| {
                                h_flex().px_2().py_1().gap_1p5().rounded_sm().border_1().border_color(border)
                                    .child(Icon::new(resolve_icon(&a.icon)).xsmall().text_color(accent))
                                    .child(div().text_xs().text_color(fg).child(format!("{} ({})", a.label, a.tooltip)))
                            })),
                        )
                    })
                    .when(!attached_drivers.is_empty(), |el| {
                        el.child(div().pt_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Attached Installed Drivers"))
                            .child(
                                h_flex().gap_2().flex_wrap().children(attached_drivers.into_iter().map(|dm| {
                                    let dm_label = dm.name.clone();
                                    let dm_icon = resolve_icon(dm.display_icon());
                                    let dm_id = dm.id.clone();
                                    Button::new(SharedString::from(format!("det-att-{dm_id}")))
                                        .icon(dm_icon)
                                        .label(dm_label)
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(WorkbenchActionEvent::OpenPackageDetail(dm.clone()));
                                        }))
                                })),
                            )
                    }),
            )
            // Full selectable Manifest JSON
            .child(
                v_flex()
                    .gap_1p5()
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Package Manifest (JSON)"))
                    .child(div().h(px(280.)).rounded_md().border_1().border_color(border).overflow_hidden().child(Editor::new(&self.manifest_editor).readonly(true).bordered(false))),
            )
    }
}

// ============================================================================
// 2. Dynamic Settings Panel (Shell + Every Installed Extension + Every Driver)
// ============================================================================

pub struct SettingsPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    active_section: String,
}

impl SettingsPanel {
    pub fn new(store: Entity<WorkbenchStore>, section: Option<String>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            store,
            active_section: section.unwrap_or_else(|| "core".to_string()),
        }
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
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let hover_bg = cx.theme().list_active;

        let nav = v_flex()
            .w(px(220.))
            .h_full()
            .border_r_1()
            .border_color(border)
            .p_2()
            .gap_1()
            .bg(cx.theme().sidebar)
            .child(div().px_2().py_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("CORE SHELL"))
            .child(
                h_flex()
                    .id("set-nav-core")
                    .px_2().py_1p5().gap_2().rounded_sm().items_center().cursor_pointer()
                    .when(self.active_section == "core", |el| el.bg(hover_bg))
                    .hover(|s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| { this.active_section = "core".into(); cx.notify(); }))
                    .child(Icon::new(LucideIcon::SlidersHorizontal).xsmall().text_color(muted))
                    .child(div().text_xs().text_color(fg).child("Workbench & Appearance")),
            )
            .child(
                h_flex()
                    .id("set-nav-themes")
                    .px_2().py_1p5().gap_2().rounded_sm().items_center().cursor_pointer()
                    .when(self.active_section == "themes", |el| el.bg(hover_bg))
                    .hover(|s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| { this.active_section = "themes".into(); cx.notify(); }))
                    .child(Icon::new(LucideIcon::Palette).xsmall().text_color(muted))
                    .child(div().text_xs().text_color(fg).child(format!("Themes ({})", installed_themes.len() + 2))),
            )
            .child(div().pt_2().px_2().py_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("EXTENSIONS & DRIVERS"))
            .children(groups.iter().map(|g| {
                let id = g.owner_id.clone();
                let active = self.active_section == id;
                h_flex()
                    .id(SharedString::from(format!("set-nav-{id}")))
                    .px_2().py_1p5().gap_2().rounded_sm().items_center().cursor_pointer()
                    .when(active, |el| el.bg(hover_bg))
                    .hover(|s| s.bg(hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| { this.active_section = id.clone(); cx.notify(); }))
                    .child(Icon::new(if g.owner_kind == PackageKind::Driver { LucideIcon::Plug } else { LucideIcon::Package }).xsmall().text_color(muted))
                    .child(div().text_xs().text_color(fg).truncate().child(g.owner_name.clone()))
            }));

        let body: AnyElement = if self.active_section == "core" {
            v_flex()
                .flex_1()
                .id("set-body-core")
                .overflow_y_scroll()
                .p_6()
                .gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child("Workbench & Appearance"))
                .child(
                    v_flex()
                        .p_4().gap_3().rounded_lg().border_1().border_color(border).bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Mode, Density & Rounding"))
                        .child(
                            h_flex().gap_2().flex_wrap()
                                .child(Button::new("set-dark").icon(LucideIcon::Moon).label("Dark").small().when(prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |st, cx| { st.prefs.dark_mode = true; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                })))
                                .child(Button::new("set-light").icon(LucideIcon::Sun).label("Light").small().when(!prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |st, cx| { st.prefs.dark_mode = false; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                                    cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                })))
                                .children([DensityPreset::Compact, DensityPreset::Normal, DensityPreset::Relaxed].into_iter().map(|d| {
                                    Button::new(SharedString::from(format!("set-d-{d:?}"))).label(format!("{d:?}")).small().when(prefs.density == d, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |st, cx| { st.prefs.density = d; st.save_prefs(); cx.notify(); });
                                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                        }))
                                }))
                                .children([0.0f32, 4.0, 6.0, 10.0, 14.0].into_iter().map(|r| {
                                    Button::new(SharedString::from(format!("set-r-{r}"))).label(format!("Radius {r:.0}px")).small().when((prefs.radius_px - r).abs() < 0.1, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |st, cx| { st.prefs.radius_px = r; st.save_prefs(); cx.notify(); });
                                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                        }))
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .p_4().gap_3().rounded_lg().border_1().border_color(border).bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Keyboard Profile"))
                        .child(
                            h_flex().gap_2().flex_wrap().children(
                                [KeymapPreset::Standard, KeymapPreset::Classic, KeymapPreset::Compact, KeymapPreset::Grid, KeymapPreset::Chord]
                                    .into_iter()
                                    .map(|kp| {
                                        Button::new(SharedString::from(format!("set-kp-{}", kp.label()))).label(kp.label()).small().when(prefs.keymap == kp, |b| b.primary())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.store.update(cx, |st, cx| { st.prefs.keymap = kp; st.save_prefs(); cx.notify(); });
                                                cx.emit(WorkbenchActionEvent::PreferencesChanged);
                                            }))
                                    }),
                            ),
                        ),
                )
                .child(
                    v_flex()
                        .p_4().gap_3().rounded_lg().border_1().border_color(border).bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Developer Mode, Crash Reports & Telemetry"))
                        .child(Switch::new("sw-dev").checked(prefs.developer_mode).label("Developer Mode (load local extensions & manifests)").on_click(cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, cx| { st.prefs.developer_mode = *c; st.save_prefs(); cx.notify(); });
                        })))
                        .child(Switch::new("sw-crash").checked(prefs.crash_reports_enabled).label("Send crash reports to https://aaclient.cc.cd/api/v1/crashes").on_click(cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, cx| { st.prefs.crash_reports_enabled = *c; st.save_prefs(); cx.notify(); });
                        })))
                        .child(Switch::new("sw-tel").checked(prefs.telemetry_enabled).label("Anonymous telemetry (optional)").on_click(cx.listener(|this, c, _, cx| {
                            this.store.update(cx, |st, cx| { st.prefs.telemetry_enabled = *c; st.save_prefs(); cx.notify(); });
                        }))),
                )
                .child(
                    v_flex()
                        .p_4().gap_2().rounded_lg().border_1().border_color(border).bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Updates & Releases"))
                        .child(div().text_xs().text_color(muted).child(release_status))
                        .child(
                            h_flex().gap_2()
                                .child(Button::new("set-check-upd").icon(LucideIcon::Download).label("Check Updates").small().on_click(cx.listener(|this, _, _, cx| {
                                    let url = this.store.read(cx).prefs.release_manifest_url.clone();
                                    let msg = match fetch_release_manifest(&url) {
                                        Ok(m) => {
                                            let cur = env!("CARGO_PKG_VERSION");
                                            let t = if m.version == cur { format!("Up to date (v{cur})") } else { format!("Update available: {} (running v{cur})", m.tag_name) };
                                            this.store.update(cx, |st, cx| { st.latest_release = Some(m); st.release_status = t.clone(); cx.notify(); });
                                            t
                                        }
                                        Err(e) => {
                                            let t = format!("Check failed: {e}");
                                            this.store.update(cx, |st, cx| { st.release_status = t.clone(); cx.notify(); });
                                            t
                                        }
                                    };
                                    cx.emit(WorkbenchActionEvent::StatusMessage(msg));
                                    cx.notify();
                                })))
                                .child(Button::new("set-dl-page").icon(LucideIcon::ExternalLink).label("Downloads").ghost().small().on_click(|_, _, cx| cx.open_url("https://aaclient.cc.cd/downloads"))),
                        ),
                )
                .into_any_element()
        } else if self.active_section == "themes" {
            v_flex()
                .flex_1()
                .id("set-body-themes")
                .overflow_y_scroll()
                .p_6()
                .gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child("Installed Themes"))
                .child(div().text_xs().text_color(muted).child("Built-in baseline dark/light themes are always available. Install theme packs like 'themes-core' from Extensions to add more palettes."))
                .child(
                    h_flex().gap_2()
                        .child(Button::new("thm-base-dark").icon(LucideIcon::Moon).label("Baseline Dark").small().when(prefs.active_theme_id.is_none() && prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |st, cx| { st.prefs.dark_mode = true; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        })))
                        .child(Button::new("thm-base-light").icon(LucideIcon::Sun).label("Baseline Light").small().when(prefs.active_theme_id.is_none() && !prefs.dark_mode, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |st, cx| { st.prefs.dark_mode = false; st.prefs.active_theme_id = None; st.save_prefs(); cx.notify(); });
                            cx.emit(WorkbenchActionEvent::PreferencesChanged);
                        }))),
                )
                .child(
                    h_flex().gap_3().flex_wrap().children(installed_themes.into_iter().map(|(pkg_id, pal)| {
                        let active = prefs.active_theme_id.as_deref() == Some(pal.id.as_str());
                        let p_apply = pal.clone();
                        let sw_bg = crate::state::parse_hex_color(&pal.background).unwrap_or(card);
                        let sw_pri = crate::state::parse_hex_color(&pal.primary).unwrap_or(cx.theme().primary);
                        let sw_fg = crate::state::parse_hex_color(&pal.foreground).unwrap_or(fg);
                        v_flex()
                            .w(px(210.)).p_3().gap_2().rounded_md().border_1().border_color(if active { cx.theme().primary } else { border }).bg(sw_bg)
                            .child(h_flex().justify_between().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(sw_fg).child(pal.name.clone())).child(div().size(px(14.)).rounded_full().bg(sw_pri)))
                            .child(div().text_xs().text_color(muted).child(format!("{} · {}", pal.mode, pkg_id)))
                            .child(Button::new(SharedString::from(format!("thm-ap-{}", pal.id))).label(if active { "Active" } else { "Apply" }).xsmall().when(active, |b| b.primary()).on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::ApplyTheme(p_apply.clone()));
                            })))
                    })),
                )
                .into_any_element()
        } else {
            let group = groups.into_iter().find(|g| g.owner_id == self.active_section);
            let Some(g) = group else {
                return h_flex().size_full().child(nav).child(div().p_6().text_sm().text_color(muted).child("Select a settings section.")).into_any_element();
            };
            v_flex()
                .flex_1()
                .id(SharedString::from(format!("set-body-{}", g.owner_id)))
                .overflow_y_scroll()
                .p_6()
                .gap_4()
                .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child(format!("{} Settings", g.owner_name)))
                .child(div().text_xs().text_color(muted).child(format!("Dynamically contributed by {} ({})", g.owner_id, g.owner_kind.label())))
                .children(g.fields.into_iter().map(|field| {
                    let key = field.key.clone();
                    let cur_bool = self.store.read(cx).registry.setting_bool(&key, field.default.as_bool().unwrap_or(false));
                    let cur_str = self.store.read(cx).registry.setting_string(&key, field.default.as_str().unwrap_or(""));
                    v_flex()
                        .p_4().gap_2().rounded_lg().border_1().border_color(border).bg(card)
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(field.title.clone()))
                        .child(div().text_xs().text_color(muted).child(field.description.clone()))
                        .child(match field.field_type {
                            SettingFieldType::Boolean => {
                                let k = key.clone();
                                Switch::new(SharedString::from(format!("dyn-sw-{k}")))
                                    .checked(cur_bool)
                                    .label(if cur_bool { "Enabled" } else { "Disabled" })
                                    .on_click(cx.listener(move |this, c, _, cx| {
                                        this.store.update(cx, |st, cx| {
                                            st.registry.set_setting(k.clone(), Value::Bool(*c));
                                            cx.notify();
                                        });
                                        cx.emit(WorkbenchActionEvent::StatusMessage(format!("Updated setting {k}")));
                                    }))
                                    .into_any_element()
                            }
                            SettingFieldType::Select => h_flex()
                                .gap_1p5()
                                .flex_wrap()
                                .children(field.options.into_iter().map(|opt| {
                                    let k = key.clone();
                                    let val = opt.clone();
                                    let active = cur_str == opt;
                                    Button::new(SharedString::from(format!("dyn-sel-{k}-{opt}")))
                                        .label(opt)
                                        .xsmall()
                                        .when(active, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |st, cx| {
                                                st.registry.set_setting(k.clone(), Value::String(val.clone()));
                                                cx.notify();
                                            });
                                            cx.notify();
                                        }))
                                }))
                                .into_any_element(),
                            _ => div()
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(fg)
                                .child(format!("Current value: {cur_str}"))
                                .into_any_element(),
                        })
                }))
                .into_any_element()
        };

        h_flex().size_full().child(nav).child(body).into_any_element()
    }
}

// ============================================================================
// 3. Generic Extension / Driver Workbench Panel
// ============================================================================

pub struct ExtensionWorkbenchPanel {
    focus_handle: FocusHandle,
    manifest: PackageManifest,
}

impl ExtensionWorkbenchPanel {
    pub fn new(manifest: PackageManifest, cx: &mut Context<Self>) -> Self {
        Self { focus_handle: cx.focus_handle(), manifest }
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
        let m = self.manifest.clone();
        let border = cx.theme().border;
        let card = cx.theme().secondary;
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().primary;

        v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(Icon::new(resolve_icon(m.display_icon())).large().text_color(accent))
                    .child(
                        v_flex()
                            .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(fg).child(m.name.clone()))
                            .child(div().text_xs().text_color(muted).child(format!("{} · v{} · adapter: {}", m.id, m.version, m.adapter.as_deref().unwrap_or("external:stdio")))),
                    ),
            )
            .child(
                v_flex()
                    .p_4().gap_2().rounded_lg().border_1().border_color(border).bg(card)
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Extension / Driver Host Status"))
                    .child(div().text_xs().text_color(muted).child(m.description.clone()))
                    .child(
                        h_flex().gap_2().pt_2()
                            .child(Button::new("wb-det").icon(LucideIcon::Info).label("Details & Welcome").small().on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()));
                            })))
                            .when(!self.manifest.settings_schema.is_empty(), |el| {
                                let id = self.manifest.id.clone();
                                el.child(Button::new("wb-cfg").icon(LucideIcon::Settings).label("Configure Settings").small().on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(WorkbenchActionEvent::OpenSettings { section: Some(id.clone()) });
                                })))
                            }),
                    ),
            )
    }
}
