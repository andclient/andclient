//! Maps manifest icon strings to bundled Lucide assets and provides semantic color badges.

use andclient_core::{EngineKind, PackageKind};
use gpui_kit::assets::IconName;
use gpui_kit::{Hsla, rgba};

pub fn resolve_icon(name: &str) -> IconName {
    match name.trim().to_ascii_lowercase().as_str() {
        "activity" => IconName::Activity,
        "arrow-right" => IconName::ArrowRight,
        "badge-check" => IconName::BadgeCheck,
        "blocks" => IconName::Blocks,
        "book-open" => IconName::BookOpen,
        "bot" => IconName::Bot,
        "box" => IconName::Box,
        "braces" => IconName::Braces,
        "check" => IconName::Check,
        "chevron-down" => IconName::ChevronDown,
        "chevron-left" => IconName::ChevronLeft,
        "chevron-right" => IconName::ChevronRight,
        "circle-check" => IconName::CircleCheck,
        "circle-pause" => IconName::CirclePause,
        "circle-play" => IconName::CirclePlay,
        "circle-stop" => IconName::CircleStop,
        "circle-x" => IconName::CircleX,
        "code-xml" | "code" => IconName::CodeXml,
        "cog" => IconName::Cog,
        "columns-2" => IconName::Columns2,
        "command" => IconName::Command,
        "compass" => IconName::Compass,
        "container" | "docker" | "kubernetes" => IconName::Container,
        "copy" => IconName::Copy,
        "corner-down-left" => IconName::CornerDownLeft,
        "cpu" => IconName::Cpu,
        "database" | "db" => IconName::Database,
        "download" => IconName::Download,
        "ellipsis" => IconName::Ellipsis,
        "ellipsis-vertical" => IconName::EllipsisVertical,
        "eraser" => IconName::Eraser,
        "external-link" => IconName::ExternalLink,
        "eye" => IconName::Eye,
        "file-code" => IconName::FileCode,
        "file-plus" => IconName::FilePlus,
        "file-text" => IconName::FileText,
        "flame" => IconName::Flame,
        "folder" => IconName::Folder,
        "folder-kanban" => IconName::FolderKanban,
        "folder-open" => IconName::FolderOpen,
        "folder-tree" => IconName::FolderTree,
        "funnel" | "filter" => IconName::Funnel,
        "git-branch" => IconName::GitBranch,
        "globe" | "http" | "api" => IconName::Globe,
        "grip-vertical" => IconName::GripVertical,
        "hammer" | "build" => IconName::Hammer,
        "hard-drive" | "storage" | "s3" => IconName::HardDrive,
        "hash" => IconName::Hash,
        "info" => IconName::Info,
        "key" => IconName::Key,
        "key-round" => IconName::KeyRound,
        "keyboard" => IconName::Keyboard,
        "layers" => IconName::Layers,
        "layout-dashboard" => IconName::LayoutDashboard,
        "layout-grid" | "grid" => IconName::LayoutGrid,
        "layout-panel-left" => IconName::LayoutPanelLeft,
        "link-2" => IconName::Link2,
        "list" => IconName::List,
        "list-tree" => IconName::ListTree,
        "lock" => IconName::Lock,
        "maximize-2" => IconName::Maximize2,
        "menu" => IconName::Menu,
        "message-square" | "queue" => IconName::MessageSquare,
        "minimize-2" => IconName::Minimize2,
        "minus" => IconName::Minus,
        "moon" => IconName::Moon,
        "network" => IconName::Network,
        "package" => IconName::Package,
        "palette" | "theme" => IconName::Palette,
        "panel-bottom" => IconName::PanelBottom,
        "panel-left" => IconName::PanelLeft,
        "panel-right" => IconName::PanelRight,
        "pause" => IconName::Pause,
        "play" => IconName::Play,
        "plug" | "driver" => IconName::Plug,
        "plug-zap" => IconName::PlugZap,
        "plus" => IconName::Plus,
        "power" => IconName::Power,
        "puzzle" => IconName::Puzzle,
        "radar" | "proxy" => IconName::Radar,
        "radio" => IconName::Radio,
        "refresh-cw" | "refresh" => IconName::RefreshCw,
        "rocket" => IconName::Rocket,
        "rotate-cw" => IconName::RotateCw,
        "search" => IconName::Search,
        "server" => IconName::Server,
        "settings" => IconName::Settings,
        "shield" => IconName::Shield,
        "shield-check" => IconName::ShieldCheck,
        "sliders-horizontal" | "sliders" => IconName::SlidersHorizontal,
        "sparkles" => IconName::Sparkles,
        "square" => IconName::Square,
        "square-terminal" => IconName::SquareTerminal,
        "star" => IconName::Star,
        "store" | "marketplace" => IconName::Store,
        "sun" => IconName::Sun,
        "table-2" | "table" => IconName::Table2,
        "tag" => IconName::Tag,
        "terminal" => IconName::Terminal,
        "trash" => IconName::Trash,
        "triangle-alert" | "warning" => IconName::TriangleAlert,
        "unplug" => IconName::Unplug,
        "users" => IconName::Users,
        "workflow" => IconName::Workflow,
        "wrench" => IconName::Wrench,
        "x" => IconName::X,
        "zap" => IconName::Zap,
        _ => IconName::Package,
    }
}

/// Returns short tag, foreground color, and tinted background for colorful DB engine badges.
pub fn engine_badge(engine: EngineKind) -> (&'static str, Hsla, Hsla) {
    match engine {
        EngineKind::Sqlite => ("SQLITE", Hsla::from(rgba(0x60a5faff)), Hsla::from(rgba(0x2563eb33))),
        EngineKind::Postgres => ("PG", Hsla::from(rgba(0xa78bfaff)), Hsla::from(rgba(0x7c3aed33))),
        EngineKind::Mysql => ("MYSQL", Hsla::from(rgba(0xfbbf24ff)), Hsla::from(rgba(0xd9770633))),
        EngineKind::Redis => ("REDIS", Hsla::from(rgba(0xf87171ff)), Hsla::from(rgba(0xdc262633))),
        EngineKind::Valkey => ("VALKEY", Hsla::from(rgba(0xf472b6ff)), Hsla::from(rgba(0xdb277733))),
        EngineKind::Clickhouse => ("CH", Hsla::from(rgba(0xfde047ff)), Hsla::from(rgba(0xca8a0433))),
        EngineKind::HttpApi => ("HTTP", Hsla::from(rgba(0x34d399ff)), Hsla::from(rgba(0x05966933))),
    }
}

/// Returns vibrant accent + soft background tint for package icons in Extensions & Details.
pub fn package_tint(kind: PackageKind, id: &str) -> (Hsla, Hsla) {
    if id.contains("postgres") { return (Hsla::from(rgba(0xa78bfaff)), Hsla::from(rgba(0x7c3aed2a))); }
    if id.contains("mysql") { return (Hsla::from(rgba(0xfbbf24ff)), Hsla::from(rgba(0xd977062a))); }
    if id.contains("mongo") { return (Hsla::from(rgba(0x4ade80ff)), Hsla::from(rgba(0x16a34a2a))); }
    if id.contains("redis") || id.contains("valkey") { return (Hsla::from(rgba(0xf87171ff)), Hsla::from(rgba(0xdc26262a))); }
    if id.contains("clickhouse") { return (Hsla::from(rgba(0xfde047ff)), Hsla::from(rgba(0xca8a042a))); }
    if id.contains("duckdb") { return (Hsla::from(rgba(0xfb923cff)), Hsla::from(rgba(0xea580c2a))); }
    if id.contains("sqlite") || id.contains("libsql") || id.contains("dbclient") { return (Hsla::from(rgba(0x60a5faff)), Hsla::from(rgba(0x2563eb2a))); }
    if id.contains("api") || id.contains("http") { return (Hsla::from(rgba(0x34d399ff)), Hsla::from(rgba(0x0596692a))); }
    if id.contains("terminal") || id.contains("pty") { return (Hsla::from(rgba(0xfbbf24ff)), Hsla::from(rgba(0xd977062a))); }
    if id.contains("proxy") || id.contains("mitm") { return (Hsla::from(rgba(0xf472b6ff)), Hsla::from(rgba(0xdb27772a))); }
    if id.contains("mcp") { return (Hsla::from(rgba(0xc084fcff)), Hsla::from(rgba(0x9333ea2a))); }
    if id.contains("kuber") || id.contains("rabbit") || id.contains("s3") || id.contains("jenkins") {
        return (Hsla::from(rgba(0x38bdf8ff)), Hsla::from(rgba(0x0284c72a)));
    }
    match kind {
        PackageKind::Theme => (Hsla::from(rgba(0xf472b6ff)), Hsla::from(rgba(0xdb27772a))),
        PackageKind::Driver => (Hsla::from(rgba(0x38bdf8ff)), Hsla::from(rgba(0x0284c72a))),
        _ => (Hsla::from(rgba(0x818cf8ff)), Hsla::from(rgba(0x4f46e52a))),
    }
}
