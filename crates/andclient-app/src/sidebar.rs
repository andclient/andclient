//! Adjacent Primary Side Bar rendered inside a rounded floating card with focus ring.
//! Includes full hierarchical Databases tree (play/pause/close sessions, schemas, tables,
//! columns, indexes, foreign keys, views, triggers, users & roles, DB properties),
//! colorful Extensions list, Global Search, and dynamic extension views.

use crate::api_client::ApiSidebarView;
use crate::icons::{engine_badge, package_tint, resolve_icon};
use crate::panels::{WorkbenchActionEvent, tab_title_with_icon};
use crate::state::{InspectorPayload, WorkbenchStore, control_radius, control_size, parse_hex_color, row_height_px};
use crate::terminal::TerminalSidebarView;
use crate::workspace_store::{SqlScript, TAG_COLOR_PRESETS};
use andclient_core::{PackageManifest, SessionState};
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
    ext_filter: String,
    db_filter: String,
    db_tab: &'static str, // "objects" | "scripts" | "tags"
    db_tag_filter: Option<String>,
    tag_name_in: Entity<InputState>,
    tag_color_ix: usize,
    terminal_sidebar: Entity<TerminalSidebarView>,
    api_sidebar: Entity<ApiSidebarView>,
    _subs: Vec<Subscription>,
}

impl PrimarySideBarPanel {
    pub fn new(store: Entity<WorkbenchStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search objects, commands, packages..."));
        let ext_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search Extensions in Marketplace"));
        let db_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections, scripts & objects..."));
        let tag_name_in = cx.new(|cx| InputState::new(window, cx).placeholder("New tag name"));
        let terminal_sidebar = cx.new(|cx| TerminalSidebarView::new(store.clone(), window, cx));
        let api_sidebar = cx.new(|cx| ApiSidebarView::new(store.clone(), window, cx));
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
            cx.subscribe(&terminal_sidebar, |_, _, ev: &WorkbenchActionEvent, cx| {
                cx.emit(ev.clone());
            }),
            cx.subscribe(&api_sidebar, |_, _, ev: &WorkbenchActionEvent, cx| {
                cx.emit(ev.clone());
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
            db_tab: "objects",
            db_tag_filter: None,
            tag_name_in,
            tag_color_ix: 0,
            terminal_sidebar,
            api_sidebar,
            _subs,
        }
    }

    pub fn set_container(&mut self, id: String, cx: &mut Context<Self>) {
        self.active_container = id;
        cx.notify();
    }

    fn header_title(&self, cx: &App) -> (LucideIcon, String) {
        match self.active_container.as_str() {
            "explorer" => (LucideIcon::FolderTree, "Explorer".to_string()),
            "search" => (LucideIcon::Search, "Search".to_string()),
            "extensions" => (LucideIcon::Blocks, "Extensions".to_string()),
            other => {
                let st = self.store.read(cx);
                st.registry
                    .contributed_activities(andclient_core::ActivityLocation::Primary)
                    .into_iter()
                    .find(|a| a.item.id == other)
                    .map(|a| (resolve_icon(&a.item.icon), a.item.label))
                    .unwrap_or((LucideIcon::Package, other.to_string()))
            }
        }
    }

    fn render_explorer(&self, cx: &mut Context<Self>) -> AnyElement {
        let (connections, counts, installed, total_sess, wide, density) = {
            let st = self.store.read(cx);
            (st.connections.clone(), st.registry.counts(), st.registry.packages.clone(), st.total_active_sessions(), st.left_panel_width >= 320.0, st.prefs.density)
        };
        let ctrl_sz = control_size(density);
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().list_active;

        let ctrl_r = px(crate::state::control_radius(self.store.read(cx).prefs.radius_px));
        // Clean centered outlined action buttons matching target reference chrome
        let action_btn = |id: &'static str, label: &'static str, handler: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>| {
            div()
                .id(id)
                .w_full()
                .max_w(px(260.))
                .h(px(30.))
                .rounded(ctrl_r)
                .bg(cx.theme().background)
                .border_1()
                .border_color(border)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .hover(|s| s.border_color(cx.theme().ring).bg(hover_bg.opacity(0.35)))
                .on_click(handler)
                .child(label)
        };

        let _ = ctrl_sz;
        v_flex()
            .flex_1()
            .id("sb-explorer-scroll")
            .overflow_y_scroll()
            .p_3()
            .gap_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Workspace"))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_2()
                            .when(wide, |el| el.items_start())
                            .when(!wide, |el| el.items_center())
                            .child(action_btn("sb-exp-conn", "New Connection", Box::new(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenNewConnection { initial_driver_id: None })))))
                            .child(action_btn("sb-exp-sql", "New SQL Console", Box::new(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSqlConsole)))))
                            .child(action_btn("sb-exp-term", "Open Terminal", Box::new(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTerminal)))))
                            .child(action_btn("sb-exp-ext", "Browse Extensions", Box::new(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".into()))))))
                            .child(action_btn("sb-exp-cust", "Customize Layout", Box::new(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenCustomizeLayout))))),
                    )
                    .child(div().text_xs().text_color(muted).child(format!("{} ext · {} drv · {} thm", counts.0, counts.1, counts.2))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex().px_1().justify_between().items_center()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child(format!("Connections ({})", connections.len())))
                            .child(div().text_xs().text_color(muted).child(format!("{total_sess} active"))),
                    )
                    .children(connections.into_iter().map(|c| {
                        let (tag, _tag_fg, _tag_bg) = engine_badge(c.engine);
                        let cid = c.id.clone();
                        h_flex()
                            .id(SharedString::from(format!("sb-exp-c-{cid}")))
                            .px_2().py_1().gap_2().rounded_md().items_center().cursor_pointer()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("dbclient-explorer".into()))))
                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(tag))
                            .child(div().text_xs().text_color(fg).truncate().child(c.name))
                    })),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(div().px_1().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).child("Active Packages"))
                    .children(installed.into_iter().map(|p| {
                        let m = p.manifest.clone();
                        let m_id = m.id.clone();
                        let m_icon = resolve_icon(m.display_icon());
                        let m_name = m.name.clone();
                        h_flex()
                            .id(SharedString::from(format!("sb-exp-p-{m_id}")))
                            .px_2().py_1().gap_2().rounded_md().items_center().cursor_pointer()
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
        let (commands, tables, catalog, density) = {
            let st = self.store.read(cx);
            let mut tbls = Vec::new();
            for c in &st.connections {
                if let Some(list) = st.tables_cache.get(&c.id) {
                    for t in list {
                        tbls.push((c.id.clone(), c.name.clone(), t.schema.clone(), t.name.clone()));
                    }
                }
            }
            (st.registry.contributed_commands(), tbls, st.marketplace_catalog.clone(), st.prefs.density)
        };
        let ctrl_sz = control_size(density);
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
            .filter(|p| !q.is_empty() && (p.name.to_ascii_lowercase().contains(&q) || p.id.to_ascii_lowercase().contains(&q)))
            .take(10)
            .collect();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div().p_2().child(
                    div()
                        .px_1p5()
                        .rounded(px(crate::state::control_radius(self.store.read(cx).prefs.radius_px)))
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().input)
                        .child(Input::new(&self.search_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .id("sb-search-scroll")
                    .overflow_y_scroll()
                    .px_2().pb_3().gap_1p5()
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("TABLES & VIEWS"))
                    .children(matched_tables.into_iter().map(|(cid, cname, schema, tname)| {
                        let tname_click = tname.clone();
                        h_flex()
                            .id(SharedString::from(format!("srch-t-{cid}-{schema}-{tname}")))
                            .px_2().py_1().gap_2().rounded_md().cursor_pointer().items_center()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::OpenTable { conn_id: cid.clone(), schema: schema.clone(), table: tname_click.clone() });
                            }))
                            .child(Icon::new(LucideIcon::Table2).xsmall().text_color(Hsla::from(rgba(0x60a5faff))))
                            .child(div().text_xs().text_color(fg).truncate().flex_1().child(tname))
                            .child(div().text_xs().text_color(muted).truncate().child(cname))
                    }))
                    .child(div().mt_2().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("COMMANDS"))
                    .children(matched_cmds.into_iter().map(|c| {
                        let h = c.command.handler.clone();
                        let t = c.command.target.clone();
                        let o = c.owner_id.clone();
                        h_flex()
                            .id(SharedString::from(format!("srch-c-{}", c.command.id)))
                            .px_2().py_1().gap_2().rounded_md().cursor_pointer().items_center()
                            .hover(|s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(WorkbenchActionEvent::RunCommand { handler: h.clone(), target: t.clone(), owner_id: o.clone() });
                            }))
                            .child(Icon::new(resolve_icon(&c.command.icon)).xsmall().text_color(Hsla::from(rgba(0xc084fcff))))
                            .child(div().text_xs().text_color(fg).truncate().child(c.command.title))
                    }))
                    .when(!matched_pkgs.is_empty(), |el| {
                        el.child(div().mt_2().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("MARKETPLACE"))
                            .children(matched_pkgs.into_iter().map(|m| {
                                let m_id = m.id.clone();
                                let m_name = m.name.clone();
                                let (tfg, _) = package_tint(m.kind, &m.id);
                                let icon = resolve_icon(m.display_icon());
                                h_flex()
                                    .id(SharedString::from(format!("srch-p-{m_id}")))
                                    .px_2().py_1().gap_2().rounded_md().cursor_pointer().items_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone()));
                                    }))
                                    .child(Icon::new(icon).xsmall().text_color(tfg))
                                    .child(div().text_xs().text_color(fg).truncate().child(m_name))
                            }))
                    }),
            )
            .into_any_element()
    }

    fn render_ext_card(&self, m: PackageManifest, is_installed: bool, is_enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let m_detail = m.clone();
        let m_install = m.clone();
        let req_ext = m.requires_extension.clone();
        let req_missing = req_ext.as_deref().is_some_and(|r| !self.store.read(cx).registry.is_enabled(r));
        let (tint_fg, tint_bg) = package_tint(m.kind, &m.id);
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let warn = cx.theme().warning;
        let hover_bg = cx.theme().list_active;
        let ctrl_sz = control_size(self.store.read(cx).prefs.density);

        h_flex()
            .id(SharedString::from(format!("ext-row-{}", m.id)))
            .p_2()
            .gap_2p5()
            .rounded_md()
            .border_1()
            .border_color(Hsla::from(rgba(0x43465588)))
            .bg(cx.theme().background)
            .items_start()
            .cursor_pointer()
            .hover(|s| s.bg(hover_bg).border_color(border))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(WorkbenchActionEvent::OpenPackageDetail(m_detail.clone()));
            }))
            .child(
                div()
                    .size(px(34.))
                    .rounded_md()
                    .bg(tint_bg)
                    .border_1()
                    .border_color(tint_fg.opacity(0.35))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(Icon::new(resolve_icon(m.display_icon())).small().text_color(tint_fg)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(fg).truncate().child(m.name.clone()))
                            .when(m.verified, |el| el.child(Icon::new(LucideIcon::BadgeCheck).xsmall().text_color(Hsla::from(rgba(0x38bdf8ff))))),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(m.description.clone()))
                    .child(
                        h_flex()
                            .pt_1()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                h_flex().gap_1().items_center().min_w_0()
                                    .child(div().text_xs().text_color(tint_fg).child(m.kind.label()))
                                    .when_some(req_ext.clone(), |el, _| {
                                        el.child(div().text_xs().text_color(if req_missing { warn } else { muted }).child(if req_missing { "· req!" } else { "· linked" }))
                                    }),
                            )
                            .child(
                                h_flex()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .when(!is_installed, |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!("ext-inst-{}", m.id)))
                                                .label("Install")
                                                .primary()
                                                .with_size(ctrl_sz)
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    cx.emit(WorkbenchActionEvent::InstallPackage(m_install.clone()));
                                                })),
                                        )
                                    })
                                    .when(is_installed, |el| {
                                        let id_tog = m.id.clone();
                                        el.child(
                                            Button::new(SharedString::from(format!("ext-tog-{}", m.id)))
                                                .icon(if is_enabled { LucideIcon::Settings } else { LucideIcon::Power })
                                                .tooltip(if is_enabled { "Disable / Configure" } else { "Enable" })
                                                .ghost()
                                                .with_size(ctrl_sz)
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    if is_enabled {
                                                        cx.emit(WorkbenchActionEvent::OpenSettings { section: Some(id_tog.clone()) });
                                                    } else {
                                                        cx.emit(WorkbenchActionEvent::TogglePackageEnabled { id: id_tog.clone(), enabled: true });
                                                    }
                                                })),
                                        )
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_extensions(&self, cx: &mut Context<Self>) -> AnyElement {
        let (installed_list, catalog, status) = {
            let st = self.store.read(cx);
            (st.registry.packages.clone(), st.marketplace_catalog.clone(), st.marketplace_status.clone())
        };
        let q = self.ext_query.trim().to_ascii_lowercase();

        let mut installed_cards = Vec::new();
        let mut popular_cards = Vec::new();
        let mut seen = std::collections::BTreeSet::new();

        for inst in installed_list {
            let m = inst.manifest;
            seen.insert(m.id.clone());
            let kind_ok = self.ext_filter == "all" || self.ext_filter == "installed" || m.kind.as_str() == self.ext_filter;
            let q_ok = q.is_empty() || m.name.to_ascii_lowercase().contains(&q) || m.id.to_ascii_lowercase().contains(&q) || m.description.to_ascii_lowercase().contains(&q);
            if kind_ok && q_ok {
                installed_cards.push((m, true, inst.enabled));
            }
        }
        for remote in catalog {
            if seen.contains(&remote.id) { continue; }
            let kind_ok = self.ext_filter != "installed" && (self.ext_filter == "all" || remote.kind.as_str() == self.ext_filter);
            let q_ok = q.is_empty() || remote.name.to_ascii_lowercase().contains(&q) || remote.id.to_ascii_lowercase().contains(&q) || remote.description.to_ascii_lowercase().contains(&q);
            if kind_ok && q_ok {
                popular_cards.push((remote, false, false));
            }
        }

        let _border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let ctrl_sz = control_size(self.store.read(cx).prefs.density);

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .p_2p5()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().flex_1().min_w(px(140.)).px_1p5().rounded(px(crate::state::control_radius(self.store.read(cx).prefs.radius_px))).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.ext_search_input).appearance(false).focus_bordered(false).with_size(ctrl_sz)))
                            .child(
                                Button::new("ext-refresh")
                                    .icon(LucideIcon::RefreshCw)
                                    .tooltip("Sync live Marketplace")
                                    .ghost()
                                    .with_size(ctrl_sz)
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::RefreshMarketplace))),
                            ),
                    )
                    .child(
                        h_flex().gap_1().children(
                            [("all", "All"), ("installed", "On"), ("extension", "Ext"), ("driver", "Drv"), ("theme", "Thm")]
                                .into_iter()
                                .map(|(key, label)| {
                                    let active = self.ext_filter == key;
                                    Button::new(SharedString::from(format!("ext-f-{key}")))
                                        .label(label)
                                        .tooltip(match key {
                                            "installed" => "Installed packages",
                                            "extension" => "Extensions",
                                            "driver" => "Drivers",
                                            "theme" => "Themes",
                                            _ => "All packages",
                                        })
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
                    .p_2()
                    .gap_2()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child(format!("INSTALLED ({})", installed_cards.len())))
                    )
                    .children(installed_cards.into_iter().map(|(m, i, e)| self.render_ext_card(m, i, e, cx)))
                    .when(!popular_cards.is_empty(), |el| {
                        el.child(div().pt_2().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child(format!("MARKETPLACE ({})", popular_cards.len())))
                            .children(popular_cards.into_iter().map(|(m, i, e)| self.render_ext_card(m, i, e, cx)))
                    }),
            )
            .into_any_element()
    }

    fn render_db_tree(&self, empty_msg: String, cx: &mut Context<Self>) -> AnyElement {
        let q = self.db_filter.trim().to_ascii_lowercase();
        let (connections, active_id, selected_key, schema_cache, sessions, density) = {
            let st = self.store.read(cx);
            (
                st.connections.clone(),
                st.active_connection_id.clone(),
                st.selected_tree_key.clone(),
                st.schema_cache.clone(),
                st.sessions.clone(),
                st.prefs.density,
            )
        };
        let ctrl_sz = control_size(density);
        let row_h = px(row_height_px(density));
        let _border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fg = cx.theme().foreground;
        let hover_bg = cx.theme().list_hover;
        let sel_bg = cx.theme().list_active;
        let sel_bar = cx.theme().ring;
        let ok = Hsla::from(rgba(0x4ade80ff));
        let warn = Hsla::from(rgba(0xfbbf24ff));
        let danger = Hsla::from(rgba(0xf87171ff));
        let info = Hsla::from(rgba(0x60a5faff));
        let violet = Hsla::from(rgba(0xc084fcff));

        // Flatten navigable rows for ArrowUp / ArrowDown / ArrowLeft / ArrowRight / Enter
        #[derive(Clone)]
        enum NavRow {
            Conn(String),
            Branch(String),
            Table { conn_id: String, schema: String, name: String },
        }
        let mut nav_rows: Vec<(String, NavRow)> = Vec::new();
        for conn in &connections {
            let cid = &conn.id;
            let conn_matches = q.is_empty() || conn.name.to_ascii_lowercase().contains(&q);
            let inf = schema_cache.get(cid);
            if !conn_matches && !inf.map(|x| x.tables.iter().any(|t| t.name.to_ascii_lowercase().contains(&q)) || x.views.iter().any(|v| v.name.to_ascii_lowercase().contains(&q))).unwrap_or(false) {
                continue;
            }
            let ckey = format!("conn:{cid}");
            nav_rows.push((ckey.clone(), NavRow::Conn(cid.clone())));
            if self.store.read(cx).is_expanded(&ckey) || !q.is_empty() {
                let tkey = format!("tables:{cid}");
                nav_rows.push((tkey.clone(), NavRow::Branch(tkey.clone())));
                if let Some(info_ref) = inf {
                    if self.store.read(cx).is_expanded(&tkey) {
                        for t in &info_ref.tables {
                            if q.is_empty() || conn_matches || t.name.to_ascii_lowercase().contains(&q) {
                                nav_rows.push((format!("tbl:{cid}:{}:{}", t.schema, t.name), NavRow::Table { conn_id: cid.clone(), schema: t.schema.clone(), name: t.name.clone() }));
                            }
                        }
                    }
                    let vkey = format!("views:{cid}");
                    nav_rows.push((vkey.clone(), NavRow::Branch(vkey.clone())));
                    if self.store.read(cx).is_expanded(&vkey) {
                        for v in &info_ref.views {
                            if q.is_empty() || conn_matches || v.name.to_ascii_lowercase().contains(&q) {
                                nav_rows.push((format!("vw:{cid}:{}:{}", v.schema, v.name), NavRow::Table { conn_id: cid.clone(), schema: v.schema.clone(), name: v.name.clone() }));
                            }
                        }
                    }
                }
            }
        }

        v_flex()
            .id("sb-db-nav")
            .track_focus(&self.focus_handle)
            .flex_1()
            .min_h_0()
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                let key = ev.keystroke.key.as_str();
                if nav_rows.is_empty() { return; }
                let cur_key = this.store.read(cx).selected_tree_key.clone();
                let cur_ix = cur_key.as_deref().and_then(|k| nav_rows.iter().position(|(rk, _)| rk == k)).unwrap_or(0);
                match key {
                    "down" => {
                        let next = (cur_ix + 1).min(nav_rows.len() - 1);
                        let (nk, nr) = &nav_rows[next];
                        let nk = nk.clone();
                        let nr = nr.clone();
                        this.store.update(cx, |st, _| {
                            st.selected_tree_key = Some(nk);
                            if let NavRow::Conn(cid) = nr { st.active_connection_id = Some(cid); }
                        });
                        cx.notify();
                    }
                    "up" => {
                        let prev = cur_ix.saturating_sub(1);
                        let (pk, pr) = &nav_rows[prev];
                        let pk = pk.clone();
                        let pr = pr.clone();
                        this.store.update(cx, |st, _| {
                            st.selected_tree_key = Some(pk);
                            if let NavRow::Conn(cid) = pr { st.active_connection_id = Some(cid); }
                        });
                        cx.notify();
                    }
                    "right" => {
                        let (rk, _) = &nav_rows[cur_ix];
                        let rk = rk.clone();
                        this.store.update(cx, |st, _| { st.expanded_nodes.insert(rk); });
                        cx.notify();
                    }
                    "left" => {
                        let (rk, _) = &nav_rows[cur_ix];
                        let rk = rk.clone();
                        this.store.update(cx, |st, _| { st.expanded_nodes.remove(&rk); });
                        cx.notify();
                    }
                    "enter" => {
                        match nav_rows[cur_ix].1.clone() {
                            NavRow::Table { conn_id, schema, name } => {
                                cx.emit(WorkbenchActionEvent::OpenTable { conn_id, schema, table: name });
                            }
                            NavRow::Conn(cid) => {
                                let res = this.store.update(cx, |st, cx| { let r = st.connect_session(&cid); cx.notify(); r });
                                if let Ok(n) = res { cx.emit(WorkbenchActionEvent::StatusMessage(format!("Connected ({n} objects)"))); }
                                cx.emit(WorkbenchActionEvent::LogsUpdated);
                            }
                            NavRow::Branch(bk) => {
                                this.store.update(cx, |st, _| st.toggle_node(bk));
                                cx.notify();
                            }
                        }
                    }
                    _ => {}
                }
            }))
            .child(div().p_2().child(div().px_1p5().rounded(px(crate::state::control_radius(self.store.read(cx).prefs.radius_px))).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.db_filter_input).appearance(false).focus_bordered(false).with_size(ctrl_sz))))
            .child(
                v_flex()
                    .flex_1()
                    .id("sb-db-tree-scroll")
                    .overflow_y_scroll()
                    .px_1p5()
                    .py_1p5()
                    .gap_1()
                    .when(connections.is_empty(), |el| {
                        el.child(div().p_3().text_xs().text_color(muted).child(empty_msg))
                    })
                    .children(connections.into_iter().filter_map(|conn| {
                        let cid = conn.id.clone();
                        let conn_matches = q.is_empty() || conn.name.to_ascii_lowercase().contains(&q);
                        let info_opt = schema_cache.get(&cid).cloned();
                        let conn_sessions: Vec<_> = sessions.iter().filter(|s| s.conn_id == cid).cloned().collect();
                        if !conn_matches {
                            let info_ref = info_opt.as_ref();
                            let hit_obj = info_ref.map(|inf| {
                                inf.tables.iter().any(|t| t.name.to_ascii_lowercase().contains(&q))
                                    || inf.views.iter().any(|v| v.name.to_ascii_lowercase().contains(&q))
                                    || inf.triggers.iter().any(|(tn, tb)| tn.to_ascii_lowercase().contains(&q) || tb.to_ascii_lowercase().contains(&q))
                                    || inf.users.iter().any(|u| u.name.to_ascii_lowercase().contains(&q) || u.role.to_ascii_lowercase().contains(&q))
                            }).unwrap_or(false)
                                || conn_sessions.iter().any(|s| s.label.to_ascii_lowercase().contains(&q));
                            if !hit_obj {
                                return None;
                            }
                        }
                        let is_active = active_id.as_deref() == Some(cid.as_str());
                        let (tag, tag_fg, tag_bg) = engine_badge(conn.engine);
                        let active_n = self.store.read(cx).active_session_count(&cid);
                        let paused_n = self.store.read(cx).paused_session_count(&cid);
                        let dot_color = if active_n > 0 { ok } else if paused_n > 0 { warn } else { muted };
                        let conn_key = format!("conn:{cid}");
                        let conn_selected = selected_key.as_deref() == Some(conn_key.as_str()) || (selected_key.is_none() && is_active);
                        let conn_open = self.store.read(cx).is_expanded(&conn_key) || !q.is_empty();

                        let cid_tog = cid.clone();
                        let cid_play = cid.clone();
                        let cid_pause = cid.clone();
                        let cid_stop = cid.clone();
                        let ckey_sel = conn_key.clone();

                        Some(v_flex()
                            .gap_0p5()
                            // Only the header ROW gets the selected highlight — never the entire expanded tree!
                            .child(
                                h_flex()
                                    .id(SharedString::from(format!("db-conn-row-{cid}")))
                                    .relative()
                                    .h(row_h)
                                    .px_2()
                                    .gap_1p5()
                                    .rounded_md()
                                    .items_center()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if conn_selected { sel_bar } else { Hsla::from(rgba(0x00000000)) })
                                    .when(conn_selected, |el| el.bg(sel_bg))
                                    .hover(|s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let id = cid_tog.clone();
                                        let sk = ckey_sel.clone();
                                        this.store.update(cx, |st, cx| {
                                            st.active_connection_id = Some(id.clone());
                                            st.selected_tree_key = Some(sk);
                                            st.toggle_node(format!("conn:{id}"));
                                            cx.notify();
                                        });
                                        cx.notify();
                                    }))
                                    .child(Icon::new(if conn_open { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted))
                                    .child(div().size(px(7.)).rounded_full().bg(dot_color).flex_shrink_0())
                                    .child(div().px_1().py_0p5().rounded_sm().bg(tag_bg).text_xs().font_weight(FontWeight::BOLD).text_color(tag_fg).child(tag))
                                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(fg).truncate().flex_1().child(conn.name.clone()))
                                    .children({
                                        let st = self.store.read(cx);
                                        let dots: Vec<Hsla> = st.workspaces.tags.conn_tags.get(&cid)
                                            .into_iter()
                                            .flat_map(|v| v.iter())
                                            .filter_map(|tid| st.workspaces.find_tag(tid).and_then(|t| parse_hex_color(&t.color)))
                                            .take(2)
                                            .collect();
                                        dots.into_iter().map(|c| div().size(px(6.)).rounded_full().bg(c))
                                    })
                                    .child(
                                        div().px_1p5().py_0p5().rounded_sm()
                                            .bg(if active_n > 0 { Hsla::from(rgba(0x4ade8022)) } else if paused_n > 0 { Hsla::from(rgba(0xfbbf2422)) } else { Hsla::from(rgba(0x8d90a022)) })
                                            .text_xs().text_color(dot_color)
                                            .child(if active_n == 0 && paused_n > 0 { format!("{paused_n}P") } else { format!("{active_n}") }),
                                    ),
                            )
                            // Connection toolbar: Play / Pause / Stop
                            .child(
                                h_flex().pl_6().pr_1().py_0p5().gap_1().items_center().justify_between()
                                    .child(div().text_xs().text_color(muted).child(if active_n > 0 { format!("{active_n} conn active") } else if paused_n > 0 { format!("{paused_n} paused") } else { "disconnected".into() }))
                                    .child(
                                        h_flex().gap_1()
                                            .child(Button::new(SharedString::from(format!("db-play-{cid}"))).icon(LucideIcon::Play).tooltip("Connect / Resume session").ghost().with_size(ctrl_sz).on_click(cx.listener(move |this, _, _, cx| {
                                                let id = cid_play.clone();
                                                let res = this.store.update(cx, |st, cx| { let r = st.connect_session(&id); cx.notify(); r });
                                                match res {
                                                    Ok(n) => cx.emit(WorkbenchActionEvent::StatusMessage(format!("Connected ({n} objects)"))),
                                                    Err(e) => cx.emit(WorkbenchActionEvent::StatusMessage(format!("Connect failed: {e}"))),
                                                }
                                                cx.emit(WorkbenchActionEvent::LogsUpdated);
                                            })))
                                            .child(Button::new(SharedString::from(format!("db-pause-{cid}"))).icon(LucideIcon::Pause).tooltip("Pause active sessions").ghost().with_size(ctrl_sz).on_click(cx.listener(move |this, _, _, cx| {
                                                let id = cid_pause.clone();
                                                this.store.update(cx, |st, cx| { st.pause_conn(&id); cx.notify(); });
                                                cx.emit(WorkbenchActionEvent::StatusMessage("Session paused".into()));
                                                cx.emit(WorkbenchActionEvent::LogsUpdated);
                                            })))
                                            .child(Button::new(SharedString::from(format!("db-stop-{cid}"))).icon(LucideIcon::Square).tooltip("Close all connections for this DB").ghost().with_size(ctrl_sz).on_click(cx.listener(move |this, _, _, cx| {
                                                let id = cid_stop.clone();
                                                this.store.update(cx, |st, cx| { st.disconnect_conn(&id); cx.notify(); });
                                                cx.emit(WorkbenchActionEvent::StatusMessage("Closed database connections".into()));
                                                cx.emit(WorkbenchActionEvent::LogsUpdated);
                                            }))),
                                    ),
                            )
                            // Expandable full hierarchy tree
                            .when(conn_open, |el| {
                                let tables_key = format!("tables:{cid}");
                                let tables_open = self.store.read(cx).is_expanded(&tables_key);
                                let views_key = format!("views:{cid}");
                                let views_open = self.store.read(cx).is_expanded(&views_key);
                                let triggers_key = format!("triggers:{cid}");
                                let triggers_open = self.store.read(cx).is_expanded(&triggers_key);
                                let users_key = format!("users:{cid}");
                                let users_open = self.store.read(cx).is_expanded(&users_key);
                                let props_key = format!("props:{cid}");
                                let props_open = self.store.read(cx).is_expanded(&props_key);
                                let sess_key = format!("sessions:{cid}");
                                let sess_open = self.store.read(cx).is_expanded(&sess_key);

                                let info_data = info_opt.unwrap_or_default();
                                let filtered_tables: Vec<_> = info_data.tables.into_iter().filter(|t| q.is_empty() || conn_matches || t.name.to_ascii_lowercase().contains(&q)).collect();
                                let views: Vec<_> = info_data.views.into_iter().filter(|v| q.is_empty() || conn_matches || v.name.to_ascii_lowercase().contains(&q)).collect();
                                let triggers: Vec<_> = info_data.triggers.into_iter().filter(|(tn, tb)| q.is_empty() || conn_matches || tn.to_ascii_lowercase().contains(&q) || tb.to_ascii_lowercase().contains(&q)).collect();
                                let users: Vec<_> = info_data.users.into_iter().filter(|u| q.is_empty() || conn_matches || u.name.to_ascii_lowercase().contains(&q) || u.role.to_ascii_lowercase().contains(&q)).collect();
                                let props = info_data.props;
                                let conn_sessions: Vec<_> = conn_sessions.into_iter().filter(|s| q.is_empty() || conn_matches || s.label.to_ascii_lowercase().contains(&q)).collect();

                                el.child(
                                    v_flex().pl_3().gap_0p5()
                                        // Tables branch
                                        .child(tree_branch(SharedString::from(format!("br-tbl-{cid}")), tables_open, LucideIcon::Table2, info, format!("tables ({})", filtered_tables.len()), cx, tables_key))
                                        .when(tables_open, |b| {
                                            b.children(filtered_tables.into_iter().map(|tbl| {
                                                let tname = tbl.name.clone();
                                                let tschema = tbl.schema.clone();
                                                let tkey = format!("tbl:{cid}:{tschema}:{tname}");
                                                let tbl_sel = selected_key.as_deref() == Some(tkey.as_str());
                                                let tkey_sel = tkey.clone();
                                                let topen = self.store.read(cx).is_expanded(&tkey);
                                                let cid_open = cid.clone();
                                                let t_open_name = tname.clone();
                                                let t_open_schema = tschema.clone();
                                                let fk_cnt = tbl.foreign_keys.len();
                                                let row_est = tbl.row_estimate.map(|n| n.to_string()).unwrap_or_default();
                                                let tkey_tog = tkey.clone();

                                                v_flex()
                                                    .pl_3().gap_0p5()
                                                    .child(
                                                        h_flex()
                                                            .id(SharedString::from(format!("tr-t-{cid}-{tname}")))
                                                            .relative()
                                                            .h(row_h)
                                                            .px_1p5().gap_1p5().rounded_sm().items_center().justify_between().cursor_pointer()
                                                            .border_1()
                                                            .border_color(if tbl_sel { sel_bar } else { Hsla::from(rgba(0x00000000)) })
                                                            .when(tbl_sel, |el| el.bg(sel_bg))
                                                            .hover(|s| s.bg(hover_bg))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                let sk = tkey_sel.clone();
                                                                let oc = cid_open.clone();
                                                                this.store.update(cx, |st, _| {
                                                                    st.active_connection_id = Some(oc);
                                                                    st.selected_tree_key = Some(sk);
                                                                });
                                                                cx.emit(WorkbenchActionEvent::OpenTable { conn_id: cid_open.clone(), schema: t_open_schema.clone(), table: t_open_name.clone() });
                                                            }))
                                                            .child(
                                                                h_flex().gap_1().items_center().min_w_0()
                                                                    .child(
                                                                        div().id(SharedString::from(format!("chev-{tkey_tog}"))).cursor_pointer()
                                                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                this.store.update(cx, |st, _| st.toggle_node(tkey_tog.clone()));
                                                                                cx.notify();
                                                                            }))
                                                                            .child(Icon::new(if topen { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted)),
                                                                    )
                                                                    .child(Icon::new(LucideIcon::Table2).xsmall().text_color(info))
                                                                    .child(div().text_xs().text_color(fg).truncate().child(tname.clone())),
                                                            )
                                                            .child(
                                                                h_flex().gap_1().items_center()
                                                                    .when(fk_cnt > 0, |r| {
                                                                        r.child(div().px_1().rounded_sm().bg(Hsla::from(rgba(0x34d39926))).text_xs().text_color(Hsla::from(rgba(0x34d399ff))).child(format!("FK:{fk_cnt}")))
                                                                    })
                                                                    .when(!row_est.is_empty(), |r| {
                                                                        r.child(div().text_xs().text_color(muted).child(row_est))
                                                                    }),
                                                            ),
                                                    )
                                                    .when(topen, |sub| {
                                                        sub.children(tbl.columns.into_iter().map(|col| {
                                                            let c_label = col.name.clone();
                                                            let c_type = col.data_type.clone();
                                                            let is_pk = col.primary_key;
                                                            let detail_json = serde_json::to_string_pretty(&col).unwrap_or_default();
                                                            let col_title = format!("{tname}.{c_label}");
                                                            h_flex()
                                                                .id(SharedString::from(format!("tr-col-{cid}-{tname}-{c_label}")))
                                                                .pl_6().pr_2().py_0p5().gap_1p5().rounded_sm().items_center().justify_between().cursor_pointer()
                                                                .hover(|s| s.bg(hover_bg))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.store.update(cx, |st, cx| {
                                                                        st.inspector = InspectorPayload::Cell { column: col_title.clone(), value: c_type.clone(), row_json: detail_json.clone() };
                                                                        cx.notify();
                                                                    });
                                                                    cx.emit(WorkbenchActionEvent::InspectUpdated);
                                                                }))
                                                                .child(h_flex().gap_1().items_center().min_w_0()
                                                                    .child(Icon::new(if is_pk { LucideIcon::Key } else { LucideIcon::Columns2 }).xsmall().text_color(if is_pk { warn } else { muted }))
                                                                    .child(div().text_xs().text_color(fg).truncate().child(c_label)))
                                                                .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(muted).child(col.data_type))
                                                        }))
                                                        .children(tbl.indexes.into_iter().map(|idx| {
                                                            h_flex().pl_6().pr_2().py_0p5().gap_1p5().items_center().justify_between()
                                                                .child(h_flex().gap_1().items_center().min_w_0()
                                                                    .child(Icon::new(LucideIcon::Hash).xsmall().text_color(violet))
                                                                    .child(div().text_xs().text_color(muted).truncate().child(idx.name)))
                                                                .child(div().text_xs().text_color(muted).child(if idx.unique { "uniq" } else { "idx" }))
                                                        }))
                                                        .children(tbl.foreign_keys.into_iter().map(|fk| {
                                                            h_flex().pl_6().pr_2().py_0p5().gap_1p5().items_center()
                                                                .child(Icon::new(LucideIcon::Link2).xsmall().text_color(ok))
                                                                .child(div().text_xs().text_color(ok).truncate().child(format!("{} → {}.{}", fk.column, fk.ref_table, fk.ref_column)))
                                                        }))
                                                    })
                                            }))
                                        })
                                        // Views branch
                                        .child(tree_branch(SharedString::from(format!("br-vw-{cid}")), views_open, LucideIcon::Eye, violet, format!("views ({})", views.len()), cx, views_key))
                                        .when(views_open, |b| {
                                            b.children(views.into_iter().map(|v| {
                                                let cid_v = cid.clone();
                                                let vs = v.schema.clone();
                                                let vn = v.name.clone();
                                                h_flex().id(SharedString::from(format!("tr-vw-{cid}-{vn}"))).pl_5().pr_2().py_0p5().gap_1p5().cursor_pointer()
                                                    .hover(|s| s.bg(hover_bg))
                                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenTable { conn_id: cid_v.clone(), schema: vs.clone(), table: vn.clone() })))
                                                    .child(Icon::new(LucideIcon::Eye).xsmall().text_color(violet))
                                                    .child(div().text_xs().text_color(fg).truncate().child(v.name))
                                            }))
                                        })
                                        // Triggers branch
                                        .child(tree_branch(SharedString::from(format!("br-trg-{cid}")), triggers_open, LucideIcon::Zap, warn, format!("triggers ({})", triggers.len()), cx, triggers_key))
                                        .when(triggers_open, |b| {
                                            b.children(triggers.into_iter().map(|(tn, tb)| {
                                                h_flex().pl_5().pr_2().py_0p5().gap_1p5().items_center()
                                                    .child(Icon::new(LucideIcon::Zap).xsmall().text_color(warn))
                                                    .child(div().text_xs().text_color(fg).truncate().child(format!("{tn} ({tb})")))
                                            }))
                                        })
                                        // Users & Roles branch
                                        .child(tree_branch(SharedString::from(format!("br-usr-{cid}")), users_open, LucideIcon::Users, ok, format!("users & roles ({})", users.len()), cx, users_key))
                                        .when(users_open, |b| {
                                            b.children(users.into_iter().map(|u| {
                                                h_flex().pl_5().pr_2().py_0p5().gap_1p5().items_center().justify_between()
                                                    .child(h_flex().gap_1().items_center().min_w_0()
                                                        .child(Icon::new(LucideIcon::Users).xsmall().text_color(ok))
                                                        .child(div().text_xs().text_color(fg).truncate().child(u.name)))
                                                    .child(div().text_xs().text_color(muted).child(u.role))
                                            }))
                                        })
                                        // Database Info branch
                                        .child(tree_branch(SharedString::from(format!("br-prop-{cid}")), props_open, LucideIcon::Info, info, format!("database info ({})", props.len()), cx, props_key))
                                        .when(props_open, |b| {
                                            b.children(props.into_iter().map(|(k, v)| {
                                                h_flex().pl_5().pr_2().py_0p5().justify_between().items_center()
                                                    .child(div().text_xs().text_color(muted).child(k))
                                                    .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(fg).child(v))
                                            }))
                                        })
                                        // Active Sessions branch
                                        .child(tree_branch(SharedString::from(format!("br-ses-{cid}")), sess_open, LucideIcon::Activity, if active_n > 0 { ok } else { muted }, format!("sessions ({})", conn_sessions.len()), cx, sess_key))
                                        .when(sess_open, |b| {
                                            b.when(conn_sessions.is_empty(), |e| e.child(div().pl_5().text_xs().text_color(muted).child("No active sessions")))
                                            .children(conn_sessions.into_iter().map(|s| {
                                                let sid = s.id.clone();
                                                let scol = match s.state { SessionState::Active => ok, SessionState::Paused => warn, SessionState::Closed => danger };
                                                h_flex().pl_5().pr_1().py_0p5().gap_1p5().items_center().justify_between()
                                                    .child(h_flex().gap_1().items_center().min_w_0()
                                                        .child(div().size(px(6.)).rounded_full().bg(scol))
                                                        .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(fg).truncate().child(format!("{} · {}q", s.label, s.queries_run))))
                                                    .child(Button::new(SharedString::from(format!("ses-x-{sid}"))).icon(LucideIcon::X).tooltip("Close this session").ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                                        let id = sid.clone();
                                                        this.store.update(cx, |st, cx| { st.close_session(&id); cx.notify(); });
                                                        cx.emit(WorkbenchActionEvent::LogsUpdated);
                                                    })))
                                            }))
                                        }),
                                )
                            }))
                    })),
            )
            .child(
                div().h(px(4.)),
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
        let hover_bg = cx.theme().list_active;

        let Some(first_view) = views.first() else {
            return v_flex().flex_1().p_3().gap_2()
                .child(div().text_xs().text_color(muted).child("No sidebar views registered."))
                .when_some(owner_pkg, |el, pkg| {
                    let m = pkg.manifest;
                    el.child(Button::new("sb-open-owner").label("Details & Welcome").small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(m.clone())))))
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

        let ctrl_sz = control_size(self.store.read(cx).prefs.density);
        let action_bar = h_flex()
            .px_2().py_1().gap_1().items_center().justify_between()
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
                let icon_only = handler == "refresh-schemas" || act.label.eq_ignore_ascii_case("refresh");
                let mut b = Button::new(SharedString::from(format!("sb-act-{}", act.id)))
                    .icon(resolve_icon(&act.icon))
                    .tooltip(if act.tooltip.is_empty() { act.label.clone() } else { act.tooltip })
                    .ghost()
                    .with_size(ctrl_sz);
                if !icon_only {
                    b = b.label(act.label);
                }
                b.on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(WorkbenchActionEvent::RunCommand { handler: handler.clone(), target: target.clone(), owner_id: own.clone() });
                }))
            }));

        let body: AnyElement = match view.kind.as_str() {
            "connections" => self.render_db_container(view.empty_message.clone(), cx),
            "mcp-tools" => {
                let tools = andclient_mcp::tool_definitions();
                let list = tools.as_array().cloned().unwrap_or_default();
                v_flex().id("sb-mcp-scroll").flex_1().overflow_y_scroll().p_2().gap_2()
                    .child(div().text_xs().text_color(muted).child("JSON-RPC 2.0 stdio tools:"))
                    .children(list.into_iter().map(|t| {
                        let name = t["name"].as_str().unwrap_or("tool").to_string();
                        let desc = t["description"].as_str().unwrap_or("").to_string();
                        v_flex().p_2().gap_0p5().rounded_md().border_1().border_color(border).bg(cx.theme().background)
                            .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(Hsla::from(rgba(0xc084fcff))).child(name))
                            .child(div().text_xs().text_color(muted).child(desc))
                    }))
                    .child(Button::new("sb-mcp-open").icon(LucideIcon::Braces).label("Open MCP Inspector").primary().small().on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenMcpTab))))
                    .into_any_element()
            }
            "api-collections" => self.api_sidebar.clone().into_any_element(),
            "terminals" => self.terminal_sidebar.clone().into_any_element(),
            _ => v_flex().flex_1().p_3().gap_2()
                .child(div().text_xs().text_color(muted).child(view.empty_message.clone()))
                .when_some(owner_pkg.clone(), |el, pkg| {
                    let m_det = pkg.manifest.clone();
                    let m_wb = pkg.manifest.clone();
                    el.child(Button::new("sb-gen-open-wb").icon(resolve_icon(m_wb.display_icon())).label("Open Workbench").primary().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenExtensionWorkbench(m_wb.clone())))))
                        .child(Button::new("sb-gen-open-det").icon(LucideIcon::Info).label("Details & Welcome").ghost().small().on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(m_det.clone())))))
                })
                .into_any_element(),
        };

        let drv_open = self.store.read(cx).drivers_expanded;
        let row_h = px(row_height_px(self.store.read(cx).prefs.density));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(action_bar)
            .child(body)
            .child(
                v_flex()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .child(
                        h_flex().justify_between().items_center()
                            .child(
                                h_flex().id("sb-drv-toggle").gap_1().items_center().cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |st, _| st.drivers_expanded = !st.drivers_expanded);
                                        cx.notify();
                                    }))
                                    .child(Icon::new(if drv_open { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted))
                                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child(format!("DRIVERS ({})", attached_drivers.len()))),
                            )
                            .child(Button::new("sb-drv-more").icon(LucideIcon::Plus).tooltip("Browse drivers").ghost().with_size(ctrl_sz).on_click(cx.listener(|_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenSidebar("extensions".into()))))),
                    )
                    .when(drv_open && attached_drivers.is_empty(), |el| el.child(div().text_xs().text_color(muted).child("None attached yet.")))
                    .when(drv_open, |el| {
                        el.child(
                            v_flex().id("sb-drv-scroll").max_h(px(148.)).pb_2().overflow_y_scroll().gap_0p5().children(attached_drivers.into_iter().map(|dm| {
                                let dm_id = dm.id.clone();
                                let dm_icon = resolve_icon(dm.display_icon());
                                let dm_name = dm.name.clone();
                                let (tfg, _) = package_tint(dm.kind, &dm.id);
                                h_flex()
                                    .id(SharedString::from(format!("sb-att-{dm_id}")))
                                    .h(row_h)
                                    .px_2().gap_2().rounded_sm().items_center().cursor_pointer()
                                    .hover(|s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(WorkbenchActionEvent::OpenPackageDetail(dm.clone()))))
                                    .child(Icon::new(dm_icon).small().text_color(tfg))
                                    .child(div().text_xs().text_color(fg).truncate().child(dm_name))
                            })),
                        )
                    }),
            )
            .into_any_element()
    }
    fn render_db_container(&self, empty_msg: String, cx: &mut Context<Self>) -> AnyElement {
        let ctrl_r = px(control_radius(self.store.read(cx).prefs.radius_px));
        let inner: AnyElement = match self.db_tab {
            "scripts" => self.render_sql_scripts(ctrl_r, cx),
            "tags" => self.render_db_tags(ctrl_r, cx),
            _ => self.render_db_tree(empty_msg, cx),
        };
        v_flex().flex_1().min_h_0()
            .child(h_flex().px_2().pt_1().gap_1().children([("objects", "Objects"), ("scripts", "Scripts"), ("tags", "Tags")].into_iter().map(|(k, lbl)| {
                let act = self.db_tab == k;
                Button::new(SharedString::from(format!("db-sbt-{k}"))).label(lbl).xsmall().when(act, |b| b.primary()).when(!act, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, _, cx| { this.db_tab = k; cx.notify(); }))
            })))
            .child(inner)
            .into_any_element()
    }

    fn render_sql_scripts(&self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let (scripts, tags, active_sid) = {
            let st = self.store.read(cx);
            (st.workspaces.sql.scripts.clone(), st.workspaces.tags.tags.clone(), st.workspaces.active_sql_script_id.clone())
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let sel_bg = cx.theme().list_active;
        let ring = cx.theme().ring;
        let tf = self.db_tag_filter.clone();
        let filtered: Vec<_> = scripts.into_iter().filter(|s| tf.as_ref().is_none_or(|tid| s.tags.contains(tid))).collect();

        v_flex().id("db-scripts-scroll").flex_1().overflow_y_scroll().p_2().gap_1p5()
            .child(h_flex().justify_between().items_center()
                .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("SAVED SQL SCRIPTS"))
                .child(Button::new("dbs-new-sql").icon(LucideIcon::Plus).label("New").primary().xsmall().on_click(cx.listener(|this, _, _, cx| {
                    let id = format!("sql-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                    let new_sc = SqlScript {
                        id: id.clone(),
                        name: "New Query".into(),
                        folder: "Saved".into(),
                        conn_id: this.store.read(cx).active_connection_id.clone(),
                        sql: "SELECT 1;\n".into(),
                        tags: this.db_tag_filter.clone().into_iter().collect(),
                        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                    };
                    this.store.update(cx, |st, _| {
                        st.workspaces.sql.scripts.insert(0, new_sc);
                        st.workspaces.active_sql_script_id = Some(id.clone());
                        st.workspaces.save_sql();
                    });
                    cx.emit(WorkbenchActionEvent::OpenSqlScript(id));
                    cx.notify();
                }))))
            .child(h_flex().gap_1().flex_wrap()
                .child(Button::new("dbs-tf-all").label("All").xsmall().when(tf.is_none(), |b| b.primary()).when(tf.is_some(), |b| b.ghost()).on_click(cx.listener(|this, _, _, cx| { this.db_tag_filter = None; cx.notify(); })))
                .children(tags.iter().take(6).map(|t| {
                    let tid = t.id.clone();
                    let active = tf.as_deref() == Some(tid.as_str());
                    let c = parse_hex_color(&t.color).unwrap_or(muted);
                    div().id(SharedString::from(format!("dbs-tf-{tid}"))).px_1p5().py_0p5().rounded(ctrl_r).cursor_pointer()
                        .bg(c.opacity(if active { 0.34 } else { 0.14 })).border_1().border_color(c.opacity(if active { 0.9 } else { 0.35 }))
                        .text_xs().text_color(c)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.db_tag_filter = if active { None } else { Some(tid.clone()) };
                            cx.notify();
                        }))
                        .child(t.name.clone())
                })))
            .children(filtered.into_iter().map(|sc| {
                let sid = sc.id.clone();
                let sid_del = sc.id.clone();
                let is_act = active_sid.as_deref() == Some(sid.as_str());
                let dots: Vec<Hsla> = sc.tags.iter().filter_map(|tid| tags.iter().find(|t| &t.id == tid).and_then(|t| parse_hex_color(&t.color))).collect();
                h_flex().id(SharedString::from(format!("dbs-sc-{sid}"))).px_2().py_1p5().gap_1p5().rounded(ctrl_r).bg(cx.theme().background)
                    .border_1().border_color(if is_act { ring } else { border.opacity(0.45) }).when(is_act, |e| e.bg(sel_bg))
                    .items_center().cursor_pointer().hover(|s| s.border_color(ring))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |st, _| st.workspaces.active_sql_script_id = Some(sid.clone()));
                        cx.emit(WorkbenchActionEvent::OpenSqlScript(sid.clone()));
                        cx.notify();
                    }))
                    .child(Icon::new(LucideIcon::FileCode).small().text_color(Hsla::from(rgba(0x60a5faff))))
                    .child(v_flex().flex_1().min_w_0()
                        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(sc.name))
                        .child(div().text_xs().text_color(muted).truncate().child(if sc.updated_at.is_empty() { sc.folder } else { sc.updated_at })))
                    .children(dots.into_iter().take(2).map(|c| div().size(px(6.)).rounded_full().bg(c)))
                    .child(div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                        Button::new(SharedString::from(format!("dbs-del-{}", sc.id))).icon(LucideIcon::Trash).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |st, _| {
                                st.workspaces.sql.scripts.retain(|x| x.id != sid_del);
                                st.workspaces.save_sql();
                            });
                            cx.notify();
                        })),
                    ))
            }))
            .into_any_element()
    }

    fn render_db_tags(&self, ctrl_r: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let (tags, active_cid, conn_tags): (_, _, Vec<String>) = {
            let st = self.store.read(cx);
            let cid = st.active_connection_id.clone();
            let ctags = cid.as_ref().and_then(|id| st.workspaces.tags.conn_tags.get(id)).cloned().unwrap_or_default();
            (st.workspaces.tags.tags.iter().map(|t| (t.clone(), st.workspaces.tag_usage_count(&t.id))).collect::<Vec<_>>(), cid, ctags)
        };
        let fg = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;

        v_flex().id("db-tags-scroll").flex_1().overflow_y_scroll().p_2().gap_2()
            .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(muted).child("TAGS"))
            .child(v_flex().gap_1p5()
                .child(h_flex().gap_1()
                    .child(div().flex_1().px_1p5().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(cx.theme().input).child(Input::new(&self.tag_name_in).appearance(false).focus_bordered(false).xsmall()))
                    .child(Button::new("dbt-add").icon(LucideIcon::Plus).label("Add").primary().xsmall().on_click(cx.listener(|this, _, window, cx| {
                        let name = this.tag_name_in.read(cx).value().trim().to_string();
                        if !name.is_empty() {
                            let color = TAG_COLOR_PRESETS[this.tag_color_ix % TAG_COLOR_PRESETS.len()].1.to_string();
                            this.store.update(cx, |st, _| { st.workspaces.add_tag(name, color); });
                            this.tag_name_in.update(cx, |i, cx| i.set_value("", window, cx));
                            cx.notify();
                        }
                    }))))
                .child(h_flex().gap_1p5().children(TAG_COLOR_PRESETS.iter().enumerate().map(|(ix, (lbl, hex))| {
                    let c = parse_hex_color(hex).unwrap_or(muted);
                    let sel = self.tag_color_ix == ix;
                    div().id(SharedString::from(format!("dbt-tc-{lbl}"))).size(px(16.)).rounded_full().bg(c).cursor_pointer()
                        .border(px(if sel { 2.0 } else { 1.0 })).border_color(if sel { fg } else { c.opacity(0.4) })
                        .on_click(cx.listener(move |this, _, _, cx| { this.tag_color_ix = ix; cx.notify(); }))
                }))))
            .when_some(active_cid, |el, cid| {
                el.child(div().pt_1().text_xs().text_color(muted).child("Click tag to assign/unassign on active connection:"))
                    .children(tags.into_iter().map(|(t, count)| {
                        let c = parse_hex_color(&t.color).unwrap_or(muted);
                        let assigned = conn_tags.contains(&t.id);
                        let tid_tog = t.id.clone();
                        let tid_rm = t.id.clone();
                        let cid_c = cid.clone();
                        h_flex().px_2().py_1().gap_2().rounded(ctrl_r).bg(cx.theme().background).border_1().border_color(if assigned { c } else { border.opacity(0.45) }).items_center().justify_between()
                            .child(h_flex().id(SharedString::from(format!("dbt-tg-{tid_tog}"))).gap_1p5().items_center().cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |st, _| st.workspaces.toggle_conn_tag(&cid_c, &tid_tog));
                                    cx.notify();
                                }))
                                .child(div().size(px(8.)).rounded_full().bg(c))
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).child(format!("{} {}", if assigned { "✓" } else { "" }, t.name)))
                                .child(div().text_xs().text_color(muted).child(format!("({count})"))))
                            .child(Button::new(SharedString::from(format!("dbt-del-{}", t.id))).icon(LucideIcon::Trash).ghost().xsmall().on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |st, _| st.workspaces.delete_tag(&tid_rm));
                                cx.notify();
                            })))
                    }))
            })
            .into_any_element()
    }
}

fn tree_branch(
    id: SharedString,
    open: bool,
    icon: LucideIcon,
    color: Hsla,
    label: String,
    cx: &mut Context<PrimarySideBarPanel>,
    toggle_key: String,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let fg = cx.theme().foreground;
    let hover_bg = cx.theme().list_active;
    h_flex()
        .id(id)
        .px_1()
        .py_0p5()
        .gap_1()
        .rounded_sm()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.bg(hover_bg))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.store.update(cx, |st, _| st.toggle_node(toggle_key.clone()));
            cx.notify();
        }))
        .child(Icon::new(if open { LucideIcon::ChevronDown } else { LucideIcon::ChevronRight }).xsmall().text_color(muted))
        .child(Icon::new(icon).xsmall().text_color(color))
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(fg).truncate().child(label))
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
    fn inner_padding(&self, _: &App) -> bool { false }
    fn title_bar(&self, _: &App) -> bool { false }
}

impl Render for PrimarySideBarPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_hdr_icon, hdr_label) = self.header_title(cx);
        let content = match self.active_container.as_str() {
            "explorer" => self.render_explorer(cx),
            "search" => self.render_search(cx),
            "extensions" => self.render_extensions(cx),
            other => self.render_contributed_container(other, cx),
        };
        // Outer rounded frame & focus ring are drawn by WorkbenchTabGroupSkin::frame()
        // so the panel header and body share ONE unified outer border.
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .overflow_hidden()
            .child(
                h_flex()
                    .h(px(28.))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .bg(cx.theme().tab_bar)
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().foreground).child(hdr_label)),
            )
            .child(content)
    }
}
