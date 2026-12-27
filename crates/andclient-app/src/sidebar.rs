//! Adjacent Primary Side Bar panel rendered strictly from the active Activity Bar container.
//! Hosts Workspace Explorer, Global Search, Extensions & Marketplace, and dynamic extension/driver views.

use crate::icons::resolve_icon;
use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::WorkbenchStore;
use andclient_core::{EngineKind, PackageKind, PackageManifest};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::dock::{Panel as BasePanel, PanelEvent};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{Panel, PanelControl};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub struct PrimarySideBarPanel {
    focus_handle: FocusHandle,
    store: Entity<WorkbenchStore>,
    pub active_container: String,
    search_input: Entity<InputState>,
    ext_search_input: Entity<InputState>,
    db_filter_input: Entity<InputState>,
    search_query: String,
    ext_query: String,
    ext_filter: String, // "installed" | "all" | "extension" | "driver" | "theme"
    db_filter: String,
    _subs: Vec<Subscription>,
}

impl PrimarySideBarPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search objects, commands, packages..."));
        let ext_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search Extensions, Drivers, Themes..."));
        let db_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections & tables..."));
        let _subs = vec![
            cx.subscribe_in(&search_input, window, |this, s, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.search_query = s.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&ext_search_input, window, |this, s, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.ext_query = s.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&db_filter_input, window, |this, s, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.db_filter = s.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        Self {
            focus_handle: cx.focus_handle(),
            store,
            active_container: "dbclient-explorer".to_string(),
            search_input,
            ext_search_input,
            db_filter_input,
            search_query: String::new(),
            ext_query: String::new(),
            ext_filter: "all".to_string(),
            db_filter: String::new(),
            _subs,
        }
    }

    pub fn set_container(&mut self, id: String, cx: &mut Context<Self>) {
        self.active_container = id;
        cx.notify();
    }

    fn header_title(&self, cx: &App) -> (LucideIcon, String) {
        match self.active_container.as_str() {
            "explorer" => (LucideIcon::FolderTree, "EXPLORER".to_string()),
            "search" => (LucideIcon::Search, "SEARCH".to_string()),
            "extensions" => (LucideIcon::Blocks, "EXTENSIONS".to_string()),
            other => {
                let st = self.store.read(cx);
                st.registry
                    .contributed_activities(andclient_core::ActivityLocation::Primary)
                    .into_iter()
                    .find(|a| a.item.id == other)
                    .map(|a| (resolve_icon(&a.item.icon), a.item.label.to_ascii_uppercase()))
                    .unwrap_or((LucideIcon::Package, other.to_ascii_uppercase()))
            }
        }
    }

    fn render_explorer(&self, cx: &mut Context<Self>) -> AnyElement {
        let (connections, counts, installed) = {
            let st = self.store.read(cx);
            (st.connections.clone(), st.registry.counts(), st.registry.packages.clone())
        };
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().list_active;

        v_flex()
            .flex_1()
            .id("sb-explorer-scroll")
            .overflow_y_scroll()
            .p_2()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().px_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("WORKSPACE"))
                    .child(
                        h_flex()
                            .id("sb-open-welcome")
                            .px_2().py_1().gap_2().rounded_sm().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSettings { section: None })))
                            .child(Icon::new(LucideIcon::Settings).xsmall().text_color(muted))
                            .child(div().text_xs().text_color(fg).child("Dynamic Settings")),
                    )
                    .child(
                        h_flex()
                            .id("sb-open-ext")
                            .px_2().py_1().gap_2().rounded_sm().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".into()))))
                            .child(Icon::new(LucideIcon::Blocks).xsmall().text_color(muted))
                            .child(div().text_xs().text_color(fg).child(format!("Extensions ({} ext · {} drv · {} theme)", counts.0, counts.1, counts.2))),
                    ),
            )
            .child(div().h(px(1.)).bg(border))
            .child(
                v_flex()
                    .gap_1()
                    .child(div().px_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(format!("SAVED CONNECTIONS ({})", connections.len())))
                    .children(connections.into_iter().map(|c| {
                        let cid = c.id.clone();
                        h_flex()
                            .id(SharedString::from(format!("sb-exp-c-{cid}")))
                            .px_2().py_1().gap_2().rounded_sm().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("dbclient-explorer".into()))))
                            .child(Icon::new(LucideIcon::Database).xsmall().text_color(cx.theme().primary))
                            .child(div().text_xs().text_color(fg).truncate().child(c.name))
                    })),
            )
            .child(div().h(px(1.)).bg(border))
            .child(
                v_flex()
                    .gap_1()
                    .child(div().px_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("ACTIVE PACKAGES"))
                    .children(installed.into_iter().map(|p| {
                        let m = p.manifest.clone();
                        let m_id = m.id.clone();
                        let m_icon = resolve_icon(m.display_icon());
                        let m_name = m.name.clone();
                        h_flex()
                            .id(SharedString::from(format!("sb-exp-p-{m_id}")))
                            .px_2().py_1().gap_2().rounded_sm().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()))))
                            .child(Icon::new(m_icon).xsmall().text_color(muted))
                            .child(div().text_xs().text_color(fg).truncate().flex_1().child(m_name))
                            .child(div().text_xs().text_color(muted).child(if p.enabled { "on" } else { "off" }))
                    })),
            )
            .into_any_element()
    }

    fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let q = self.search_query.trim().to_ascii_lowercase();
        let (commands, tables, catalog) = {
            let st = self.store.read(cx);
            let mut tbls = Vec::new();
            for c in &st.connections {
                if let Some(list) = st.tables_cache.get(&c.id) {
                    for t in list {
                        tbls.push((c.id.clone(), c.name.clone(), t.schema.clone(), t.name.clone()));
                    }
                }
            }
            (st.registry.contributed_commands(), tbls, st.marketplace_catalog.clone())
        };
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().list_active;

        let matched_tables: Vec<_> = tables
            .into_iter()
            .filter(|(_, cn, _, tn)| q.is_empty() || tn.to_ascii_lowercase().contains(&q) || cn.to_ascii_lowercase().contains(&q))
            .take(18)
            .collect();
        let matched_cmds: Vec<_> = commands
            .into_iter()
            .filter(|c| q.is_empty() || c.command.title.to_ascii_lowercase().contains(&q))
            .take(12)
            .collect();
        let matched_pkgs: Vec<_> = catalog
            .into_iter()
            .filter(|p| !q.is_empty() && (p.name.to_ascii_lowercase().contains(&q) || p.id.to_ascii_lowercase().contains(&q) || p.description.to_ascii_lowercase().contains(&q)))
            .take(10)
            .collect();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(div().p_2().child(Input::new(&self.search_input).xsmall()))
            .child(
                v_flex()
                    .flex_1()
                    .id("sb-search-scroll")
                    .overflow_y_scroll()
                    .px_2().pb_3().gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("TABLES & OBJECTS"))
                    .children(matched_tables.into_iter().map(|(cid, cname, schema, tname)| {
                        let label = format!("{tname}");
                        h_flex()
                            .id(SharedString::from(format!("srch-t-{cid}-{schema}-{tname}")))
                            .px_2().py_1().gap_2().rounded_sm().cursor_pointer().items_center()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenTable { conn_id: cid.clone(), schema: schema.clone(), table: tname.clone() });
                            }))
                            .child(Icon::new(LucideIcon::Table2).xsmall().text_color(muted))
                            .child(div().text_xs().text_color(fg).truncate().flex_1().child(label))
                            .child(div().text_xs().text_color(muted).truncate().child(cname))
                    }))
                    .child(div().mt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("CONTRIBUTED COMMANDS"))
                    .children(matched_cmds.into_iter().map(|c| {
                        let h = c.command.handler.clone();
                        let t = c.command.target.clone();
                        let o = c.owner_id.clone();
                        h_flex()
                            .id(SharedString::from(format!("srch-c-{}", c.command.id)))
                            .px_2().py_1().gap_2().rounded_sm().cursor_pointer().items_center()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::RunCommand { handler: h.clone(), target: t.clone(), owner_id: o.clone() });
                            }))
                            .child(Icon::new(resolve_icon(&c.command.icon)).xsmall().text_color(muted))
                            .child(div().text_xs().text_color(fg).truncate().child(c.command.title))
                    }))
                    .when(!matched_pkgs.is_empty(), |el| {
                        el.child(div().mt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child("MARKETPLACE MATCHES"))
                            .children(matched_pkgs.into_iter().map(|m| {
                                let m_id = m.id.clone();
                                let m_icon = resolve_icon(m.display_icon());
                                let m_name = m.name.clone();
                                h_flex()
                                    .id(SharedString::from(format!("srch-p-{m_id}")))
                                    .px_2().py_1().gap_2().rounded_sm().cursor_pointer().items_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()));
                                    }))
                                    .child(Icon::new(m_icon).xsmall().text_color(cx.theme().primary))
                                    .child(div().text_xs().text_color(fg).truncate().child(m_name))
                            }))
                    }),
            )
            .into_any_element()
    }

    fn render_extensions(&self, cx: &mut Context<Self>) -> AnyElement {
        let (installed_list, catalog, status) = {
            let st = self.store.read(cx);
            (st.registry.packages.clone(), st.marketplace_catalog.clone(), st.marketplace_status.clone())
        };
        let q = self.ext_query.trim().to_ascii_lowercase();

        // Merge installed + remote catalog (deduplicated by id, preferring remote manifest for latest metadata while tracking installed state).
        let mut combined: Vec<(PackageManifest, bool, bool)> = Vec::new();
        for inst in &installed_list {
            combined.push((inst.manifest.clone(), true, inst.enabled));
        }
        for remote in catalog {
            if let Some(existing) = combined.iter_mut().find(|(m, _, _)| m.id == remote.id) {
                if existing.0.download_url.is_none() && remote.download_url.is_some() {
                    existing.0.download_url = remote.download_url;
                }
                if existing.0.themes.is_empty() && !remote.themes.is_empty() {
                    existing.0.themes = remote.themes;
                }
            } else {
                combined.push((remote, false, false));
            }
        }
        combined.sort_by_key(|(m, inst, _)| (!*inst, m.kind.as_str().to_string(), m.name.clone()));

        let filtered: Vec<_> = combined
            .into_iter()
            .filter(|(m, inst, _)| {
                let kind_ok = match self.ext_filter.as_str() {
                    "installed" => *inst,
                    "extension" => m.kind == PackageKind::Extension,
                    "driver" => m.kind == PackageKind::Driver,
                    "theme" => m.kind == PackageKind::Theme,
                    _ => true,
                };
                let q_ok = q.is_empty()
                    || m.name.to_ascii_lowercase().contains(&q)
                    || m.id.to_ascii_lowercase().contains(&q)
                    || m.description.to_ascii_lowercase().contains(&q)
                    || m.categories.iter().any(|c| c.to_ascii_lowercase().contains(&q));
                kind_ok && q_ok
            })
            .collect();

        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let accent = cx.theme().primary;
        let warn = cx.theme().warning;
        let hover_bg = cx.theme().list_active;

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .p_2()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().child(Input::new(&self.ext_search_input).xsmall()))
                            .child(
                                Button::new("ext-refresh")
                                    .icon(LucideIcon::RefreshCw)
                                    .tooltip("Sync live marketplace catalog from https://aaclient.cc.cd")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::RefreshMarketplace))),
                            ),
                    )
                    .child(
                        h_flex().gap_1().flex_wrap().children(
                            [("all", "All"), ("installed", "Installed"), ("extension", "Ext"), ("driver", "Drivers"), ("theme", "Themes")]
                                .into_iter()
                                .map(|(key, label)| {
                                    let active = self.ext_filter == key;
                                    Button::new(SharedString::from(format!("ext-f-{key}")))
                                        .label(label)
                                        .xsmall()
                                        .when(active, |b| b.primary())
                                        .when(!active, |b| b.ghost())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.ext_filter = key.to_string();
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(status)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .id("sb-ext-list")
                    .overflow_y_scroll()
                    .p_1p5()
                    .gap_1()
                    .children(filtered.into_iter().map(|(m, is_installed, is_enabled)| {
                        let m_detail = m.clone();
                        let m_install = m.clone();
                        let req_ext = m.requires_extension.clone();
                        let req_missing = req_ext
                            .as_deref()
                            .is_some_and(|r| !self.store.read(cx).registry.is_enabled(r));
                        let icon = resolve_icon(m.display_icon());

                        h_flex()
                            .id(SharedString::from(format!("ext-row-{}", m.id)))
                            .p_2()
                            .gap_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(border)
                            .items_start()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m_detail.clone()));
                            }))
                            .child(Icon::new(icon).small().text_color(accent))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().child(m.name.clone()))
                                            .when(m.verified, |el| el.child(Icon::new(LucideIcon::BadgeCheck).xsmall().text_color(accent))),
                                    )
                                    .child(div().text_xs().text_color(muted).truncate().child(m.description.clone()))
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .flex_wrap()
                                            .items_center()
                                            .child(div().text_xs().text_color(muted).child(format!("{} · v{}", m.kind.label(), m.version)))
                                            .when_some(req_ext.clone(), |el, req| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(if req_missing { warn } else { muted })
                                                        .child(format!("req: {req}")),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .pt_1()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .when(!is_installed, |el| {
                                                el.child(
                                                    Button::new(SharedString::from(format!("ext-inst-{}", m.id)))
                                                        .icon(LucideIcon::Download)
                                                        .label("Install")
                                                        .primary()
                                                        .xsmall()
                                                        .on_click(cx.listener(move |_, _, _, cx| {
                                                            cx.emit(WorkbenchActionEvent::InstallPackage(m_install.clone()));
                                                        })),
                                                )
                                            })
                                            .when(is_installed, |el| {
                                                let id_tog = m.id.clone();
                                                el.child(
                                                    Button::new(SharedString::from(format!("ext-tog-{}", m.id)))
                                                        .label(if is_enabled { "Installed" } else { "Enable" })
                                                        .ghost()
                                                        .xsmall()
                                                        .on_click(cx.listener(move |_, _, _, cx| {
                                                            cx.emit(WorkbenchActionEvent::TogglePackageEnabled { id: id_tog.clone(), enabled: !is_enabled });
                                                        })),
                                                )
                                            }),
                                    ),
                            )
                    })),
            )
            .into_any_element()
    }

    fn render_contributed_container(&self, container_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let views = self.store.read(cx).registry.sidebar_views_for_container(container_id);
        let owner_pkg = self
            .store
            .read(cx)
            .registry
            .contributed_activities(andclient_core::ActivityLocation::Primary)
            .into_iter()
            .find(|a| a.item.id == container_id)
            .and_then(|a| self.store.read(cx).registry.find(&a.owner_id).cloned());

        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let accent = cx.theme().primary;
        let hover_bg = cx.theme().list_active;

        let Some(first_view) = views.first() else {
            return v_flex()
                .flex_1()
                .p_3()
                .gap_2()
                .child(div().text_xs().text_color(muted).child("No sidebar views registered for this container."))
                .when_some(owner_pkg, |el, pkg| {
                    let m = pkg.manifest;
                    el.child(
                        Button::new("sb-open-owner")
                            .label("Open Details & Welcome")
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()));
                            })),
                    )
                })
                .into_any_element();
        };

        let (owner_id, view) = first_view.clone();
        let attached_drivers: Vec<_> = self
            .store
            .read(cx)
            .registry
            .installed_drivers_for_extension(&owner_id)
            .into_iter()
            .map(|p| p.manifest.clone())
            .collect();

        let action_bar = h_flex()
            .px_2()
            .py_1p5()
            .gap_1()
            .flex_wrap()
            .border_b_1()
            .border_color(border)
            .children(view.actions.into_iter().map(|act| {
                let cmd_id = act.command_id.clone();
                let (handler, target) = self
                    .store
                    .read(cx)
                    .registry
                    .contributed_commands()
                    .into_iter()
                    .find(|c| c.command.id == cmd_id)
                    .map(|c| (c.command.handler, c.command.target))
                    .unwrap_or_else(|| ("open-details".to_string(), owner_id.clone()));
                let own = owner_id.clone();
                Button::new(SharedString::from(format!("sb-act-{}", act.id)))
                    .icon(resolve_icon(&act.icon))
                    .label(act.label)
                    .tooltip(act.tooltip)
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(WorkbenchActionEvent::RunCommand { handler: handler.clone(), target: target.clone(), owner_id: own.clone() });
                    }))
            }));

        let body: AnyElement = match view.kind.as_str() {
            "connections" => {
                let q = self.db_filter.trim().to_ascii_lowercase();
                let (connections, active_id, tables_cache) = {
                    let st = self.store.read(cx);
                    (st.connections.clone(), st.active_connection_id.clone(), st.tables_cache.clone())
                };
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().p_2().child(Input::new(&self.db_filter_input).xsmall()))
                    .child(
                        v_flex()
                            .flex_1()
                            .id("sb-db-scroll")
                            .overflow_y_scroll()
                            .px_1p5()
                            .pb_3()
                            .gap_1()
                            .when(connections.is_empty(), |el| {
                                el.child(div().p_2().text_xs().text_color(muted).child(view.empty_message.clone()))
                            })
                            .children(connections.into_iter().map(|conn| {
                                let is_active = active_id.as_deref() == Some(conn.id.as_str());
                                let tables = tables_cache.get(&conn.id).cloned().unwrap_or_default();
                                let cid = conn.id.clone();
                                let cid_sel = conn.id.clone();
                                let engine_icon = match conn.engine {
                                    EngineKind::Sqlite => LucideIcon::FileCode,
                                    EngineKind::Redis | EngineKind::Valkey => LucideIcon::Zap,
                                    EngineKind::HttpApi => LucideIcon::Globe,
                                    _ => LucideIcon::Server,
                                };
                                let filtered_tables: Vec<_> = tables
                                    .into_iter()
                                    .filter(|t| {
                                        q.is_empty()
                                            || t.name.to_ascii_lowercase().contains(&q)
                                            || conn.name.to_ascii_lowercase().contains(&q)
                                    })
                                    .collect();
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .id(SharedString::from(format!("db-c-{}", conn.id)))
                                            .px_2().py_1p5().gap_2().rounded_sm().items_center().cursor_pointer()
                                            .when(is_active, |el| el.bg(hover_bg))
                                            .hover(|s| s.bg(hover_bg))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let id = cid_sel.clone();
                                                this.store.update(cx, |st, cx| {
                                                    st.active_connection_id = Some(id.clone());
                                                    if !st.tables_cache.contains_key(&id) {
                                                        let _ = st.refresh_tables(&id);
                                                    }
                                                    cx.notify();
                                                });
                                                cx.emit(WorkbenchActionEvent::LogsUpdated);
                                            }))
                                            .child(Icon::new(engine_icon).small().text_color(accent))
                                            .child(
                                                v_flex()
                                                    .flex_1().min_w_0()
                                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(conn.name))
                                                    .child(div().text_xs().text_color(muted).child(conn.engine.label())),
                                            ),
                                    )
                                    .children(filtered_tables.into_iter().map(|tbl| {
                                        let icon = match tbl.kind.as_str() {
                                            "view" => LucideIcon::Eye,
                                            "key" => LucideIcon::KeyRound,
                                            _ => LucideIcon::Table2,
                                        };
                                        let cid2 = cid.clone();
                                        let schema = tbl.schema.clone();
                                        let tname = tbl.name.clone();
                                        let cnt = tbl.row_estimate.map(|n| n.to_string()).unwrap_or_default();
                                        h_flex()
                                            .id(SharedString::from(format!("db-t-{cid2}-{schema}-{tname}")))
                                            .pl_6().pr_2().py_1().gap_2().rounded_sm().items_center().justify_between().cursor_pointer()
                                            .hover(|s| s.bg(hover_bg))
                                            .on_click(cx.listener(move |_, _, _, cx| {
                                                cx.emit(WorkbenchActionEvent::OpenTable { conn_id: cid2.clone(), schema: schema.clone(), table: tname.clone() });
                                            }))
                                            .child(
                                                h_flex().gap_1p5().min_w_0().items_center()
                                                    .child(Icon::new(icon).xsmall().text_color(muted))
                                                    .child(div().text_xs().text_color(fg).truncate().child(tbl.name)),
                                            )
                                            .when(!cnt.is_empty(), |el| el.child(div().text_xs().text_color(muted).child(cnt)))
                                    }))
                            })),
                    )
                    .into_any_element()
            }
            "mcp-tools" => {
                let tools = andclient_mcp::tool_definitions();
                let list = tools.as_array().cloned().unwrap_or_default();
                v_flex()
                    .flex_1()
                    .p_2()
                    .gap_2()
                    .child(div().text_xs().text_color(muted).child("Registered JSON-RPC 2.0 stdio tools:"))
                    .children(list.into_iter().map(|t| {
                        let name = t["name"].as_str().unwrap_or("tool").to_string();
                        let desc = t["description"].as_str().unwrap_or("").to_string();
                        v_flex()
                            .p_2().gap_0p5().rounded_sm().border_1().border_color(border)
                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(accent).child(name))
                            .child(div().text_xs().text_color(muted).child(desc))
                    }))
                    .child(
                        Button::new("sb-mcp-open")
                            .icon(LucideIcon::Braces)
                            .label("Open MCP Inspector")
                            .small()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenMcpTab))),
                    )
                    .into_any_element()
            }
            "api-collections" => v_flex()
                .flex_1()
                .p_3()
                .gap_2()
                .child(div().text_xs().text_color(muted).child(view.empty_message.clone()))
                .child(
                    Button::new("sb-api-open")
                        .icon(LucideIcon::Globe)
                        .label("New HTTP Request Tab")
                        .primary()
                        .small()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenApiClient))),
                )
                .into_any_element(),
            _ => v_flex()
                .flex_1()
                .p_3()
                .gap_2()
                .child(div().text_xs().text_color(muted).child(view.empty_message.clone()))
                .when_some(owner_pkg.clone(), |el, pkg| {
                    let m_det = pkg.manifest.clone();
                    let m_wb = pkg.manifest.clone();
                    el.child(
                        Button::new("sb-gen-open-wb")
                            .icon(resolve_icon(m_wb.display_icon()))
                            .label("Open Workbench Tab")
                            .primary()
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenExtensionWorkbench(m_wb.clone()));
                            })),
                    )
                    .child(
                        Button::new("sb-gen-open-det")
                            .icon(LucideIcon::Info)
                            .label("Details & Welcome")
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m_det.clone()));
                            })),
                    )
                })
                .into_any_element(),
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .child(action_bar)
            .child(body)
            .child(
                v_flex()
                    .p_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(border)
                    .bg(cx.theme().background)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(format!("DRIVERS ({})", attached_drivers.len())))
                            .child(
                                Button::new("sb-drv-more")
                                    .icon(LucideIcon::Plus)
                                    .tooltip("Browse marketplace drivers")
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".into())))),
                            ),
                    )
                    .when(attached_drivers.is_empty(), |el| {
                        el.child(div().text_xs().text_color(muted).child("No drivers attached yet."))
                    })
                    .children(attached_drivers.into_iter().map(|dm| {
                        let dm_id = dm.id.clone();
                        let dm_icon = resolve_icon(dm.display_icon());
                        let dm_name = dm.name.clone();
                        h_flex()
                            .id(SharedString::from(format!("sb-att-{dm_id}")))
                            .px_1p5().py_0p5().gap_1p5().rounded_sm().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenPackageDetail(dm.clone()));
                            }))
                            .child(Icon::new(dm_icon).xsmall().text_color(accent))
                            .child(div().text_xs().text_color(fg).truncate().child(dm_name))
                    })),
            )
            .into_any_element()
    }
}

impl EventEmitter<PanelEvent> for PrimarySideBarPanel {}
impl EventEmitter<WorkbenchActionEvent> for PrimarySideBarPanel {}
impl Focusable for PrimarySideBarPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus_handle.clone() }
}
impl BasePanel for PrimarySideBarPanel {
    fn panel_name(&self) -> &'static str { "primary_sidebar" }
    fn closable(&self, _: &App) -> bool { false }
    fn dump(&self, _: &App) -> gpui_kit::base::dock::PanelState { gpui_kit::base::dock::PanelState::new(self.panel_name()) }
}
impl Panel for PrimarySideBarPanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> { Some(self.header_title(cx).1.into()) }
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, label) = self.header_title(cx);
        tab_title_with_icon(icon, label)
    }
    fn zoom_control(&self, _: &App) -> Option<PanelControl> { Some(PanelControl::Toolbar) }
}

impl Render for PrimarySideBarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.active_container.as_str() {
            "explorer" => self.render_explorer(cx),
            "search" => self.render_search(cx),
            "extensions" => self.render_extensions(cx),
            other => self.render_contributed_container(other, cx),
        };
        v_flex().size_full().bg(cx.theme().sidebar).child(content)
    }
}
