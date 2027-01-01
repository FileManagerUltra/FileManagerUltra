//! Preferences persistence (`prefs.toml`) — non-secret settings only.
//!
//! The schema is **closed** (capability `security`): passwords, passphrases, private
//! keys and session tokens must never gain a field here; state files are written
//! owner-only (`0600` file / `0700` dir on Unix) via a temp file + atomic rename.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use fm_vfs::FmError;
use serde::{Deserialize, Serialize};

/// Which theme the app should use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// Follow the OS setting.
    #[default]
    System,
    Dark,
    Light,
}

/// What is drawn behind an SVG picture in the Content pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SvgBackground {
    #[default]
    Checkered,
    White,
    Black,
    Grey,
}

impl SvgBackground {
    pub const ALL: [Self; 4] = [Self::Checkered, Self::White, Self::Black, Self::Grey];

    pub fn label(self) -> &'static str {
        match self {
            Self::Checkered => "Checkered",
            Self::White => "White",
            Self::Black => "Black",
            Self::Grey => "50% grey",
        }
    }

    /// The command parameter value.
    pub fn id(self) -> &'static str {
        match self {
            Self::Checkered => "checkered",
            Self::White => "white",
            Self::Black => "black",
            Self::Grey => "grey",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == id)
    }

    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|b| *b == self).unwrap_or(0);
        Self::ALL.get(at + 1).copied().unwrap_or(Self::Checkered)
    }
}

/// Which shell terminal panes start (capability `terminal-pane`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalShell {
    /// PowerShell on Windows, the login shell elsewhere.
    #[default]
    Default,
    PowerShell,
    Cmd,
}

impl TerminalShell {
    pub fn to_term(self) -> fm_term::Shell {
        match self {
            TerminalShell::Default => fm_term::Shell::Default,
            TerminalShell::PowerShell => fm_term::Shell::PowerShell,
            TerminalShell::Cmd => fm_term::Shell::Cmd,
        }
    }
}

/// Row spacing of listings and trees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Comfortable,
}

/// Where activating (double-click, Enter) an audio or video file sends it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaOpenTarget {
    /// The system default application (as for any other document).
    #[default]
    DefaultApp,
    /// Play it in the Media pane, right away.
    MediaPane,
}

/// Most one-time hints remembered as seen, and the longest id kept.
pub const MAX_HINTS_SEEN: usize = 64;
pub const MAX_HINT_ID: usize = 64;

/// A hint id as stored in `hints_seen`: short, lowercase ASCII, digits, `-` and `.`.
pub fn is_hint_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_HINT_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// What draws the window on Windows (change `windows-wgpu`); applies at the next start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowsRenderer {
    /// wgpu on Direct3D 12; OpenGL if it cannot start.
    #[default]
    Direct3d,
    /// OpenGL, as on Linux and macOS.
    Opengl,
}

/// What drew the window when the chosen [`WindowsRenderer`] could not start, remembered so
/// the notice about it appears once, not at every start (change `windows-wgpu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RendererFallback {
    Direct3d,
    Opengl,
    /// Direct3D's software rasterizer: no graphics card could be used.
    Software,
}

/// The order Ctrl+Tab walks workspace tabs in (change `workspace-keys`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceTabOrder {
    /// Most recently used first; holding Ctrl walks further back, releasing commits.
    #[default]
    Recent,
    /// Tab-bar order, wrapping around.
    Cycle,
}

/// What quitting or closing a tab does with workspaces that have unsaved changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnsavedWorkspaces {
    /// Ask with Save / Don't save / Cancel.
    #[default]
    Ask,
    /// Save them without asking ("Don't ask again" with Save).
    Save,
    /// Leave them unsaved without asking ("Don't ask again" with Don't save).
    Discard,
}

/// How file sizes are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeUnits {
    /// KiB, MiB (1024).
    #[default]
    Binary,
    /// kB, MB (1000).
    Decimal,
    /// Exact byte counts.
    Bytes,
}

/// How modification times are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    /// 2026-10-28 13:40
    #[default]
    Iso,
    /// 2026-10-28 13:40:05
    IsoSeconds,
    /// 10/28/2026 1:40 PM
    Us,
    /// 28/10/2026 13:40
    Eu,
}

/// Last normal window geometry; only non-secret numeric values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    /// Native logical pixels, independent of application zoom.
    pub size: [f32; 2],
    /// Outer position in physical desktop pixels (unavailable on native Wayland).
    #[serde(default)]
    pub position: Option<[f32; 2]>,
    #[serde(default = "default_zoom")]
    pub scale_factor: f32,
}

impl WindowGeometry {
    pub fn is_valid(&self) -> bool {
        self.size
            .iter()
            .all(|v| v.is_finite() && (1.0..=32768.0).contains(v))
            && self
                .position
                .is_none_or(|pos| pos.iter().all(|v| v.is_finite() && v.abs() <= 1_000_000.0))
            && self.scale_factor.is_finite()
            && (0.25..=16.0).contains(&self.scale_factor)
    }
}

/// The complete preferences schema. **Closed**: only non-secret, UI-level settings
/// may ever live here — the closed-schema test asserts the exact key set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default = "default_true")]
    pub check_updates: bool,
    /// Enter on an archive browses inside it (`true`) or opens it with its application.
    #[serde(default = "default_true")]
    pub archives_browse: bool,
    /// The folder tree shows every archive file as an expandable folder (`true`) or only
    /// the archive the pane is inside (`false`, the default).
    #[serde(default)]
    pub archives_in_tree: bool,
    /// The program that reads RAR archives (7-Zip or unrar); empty searches `PATH`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub archives_rar_tool: String,
    /// Name patterns added to the built-in archive names: `cbz=zip, epub=zip`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub archives_patterns: String,
    /// Largest temporary copy of an archive (remote RAR sets), in GiB.
    #[serde(default = "default_spool_gib")]
    pub archives_spool_gib: u64,
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub window_geometry: Option<WindowGeometry>,
    #[serde(default)]
    pub last_dir: Option<String>,
    /// Copying a tree points absolute symlinks that lie inside it at the copy, not the
    /// original.
    #[serde(default = "default_true")]
    pub retarget_links: bool,
    /// A folder in the Content pane counts (and thumbnails) every file below it.
    #[serde(default, alias = "recursive_preview")]
    pub recursive_content: bool,
    /// Thumbnail tiles cut long file names to one line (default: the whole name is shown).
    #[serde(default)]
    pub compact_thumb_names: bool,
    /// Markdown previews may fetch `http`/`https` images (capability `preview-pane`).
    #[serde(default, alias = "preview_remote_images")]
    pub content_remote_images: bool,
    /// Markdown previews draw Mermaid code blocks as diagrams (change `markdown-mermaid`).
    #[serde(default = "default_true", alias = "preview_mermaid")]
    pub content_mermaid: bool,
    /// Text previews wrap long lines unless a pane was toggled by hand.
    #[serde(default, alias = "preview_wrap")]
    pub content_wrap: bool,
    /// Browsing music stays quiet unless explicitly enabled.
    #[serde(default, alias = "preview_audio_autoplay")]
    pub content_audio_autoplay: bool,
    #[serde(default = "default_true", alias = "preview_video_autoplay")]
    pub content_video_autoplay: bool,
    #[serde(default = "default_true")]
    pub media_background_audio: bool,
    #[serde(default = "default_true")]
    pub media_gapless: bool,
    /// Decode video on the GPU when the platform supports it, with a software fallback.
    #[serde(default = "default_true")]
    pub media_hardware_decoding: bool,
    /// Start playing the first added item when nothing is playing (never interrupts playback).
    #[serde(default)]
    pub media_autoplay_on_add: bool,
    /// Write the diagnostic log (capability `diagnostics`); off by default.
    #[serde(default)]
    pub diagnostics_log: bool,
    /// Windows only: what draws the window, from the next start.
    #[serde(default)]
    pub windows_renderer: WindowsRenderer,
    /// The renderer used last start because `windows_renderer` failed; `None` when it worked.
    #[serde(default)]
    pub windows_renderer_fallback: Option<RendererFallback>,
    /// The order Ctrl+Tab / Ctrl+Shift+Tab switch workspace tabs in.
    #[serde(default)]
    pub workspace_tab_order: WorkspaceTabOrder,
    #[serde(default)]
    pub unsaved_workspaces: UnsavedWorkspaces,
    /// The tool dock kept open in every workspace; `None` when it is not pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_dock: Option<fm_layout::Dock>,
    /// Find Files shows the selected file below the results of a search for text.
    #[serde(default = "default_true")]
    pub search_view: bool,
    /// How tall that view is, in points.
    #[serde(default = "default_search_view_height")]
    pub search_view_height: u16,
    /// Seconds the audiobook skip-back and skip-forward buttons jump.
    #[serde(default = "default_skip_back")]
    pub media_skip_back_secs: u64,
    /// Mouse-wheel speed in the Content pane and its editor, in percent (50-300).
    #[serde(default = "default_scroll_speed")]
    pub scroll_speed_pct: u64,
    /// Phones (device keys: 16 hex digits, not secret) whose fast transfers over USB
    /// debugging are switched on. No ADB key is stored: the phone asks each session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phones_fast_path: Vec<String>,
    #[serde(default = "default_skip_forward")]
    pub media_skip_forward_secs: u64,
    /// What activating an audio file does.
    #[serde(default)]
    pub media_open_audio: MediaOpenTarget,
    /// What activating a video file does.
    #[serde(default)]
    pub media_open_video: MediaOpenTarget,
    /// Text editor settings (capabilities `text-editor`, `editor-open-preference`).
    #[serde(default)]
    pub editor: crate::editor_prefs::EditorPrefs,
    /// One-time hints already shown (see [`is_hint_id`]), so they never come back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints_seen: Vec<String>,
    /// Subtitle appearance, shared by every text subtitle type.
    #[serde(default)]
    pub subtitle_style: crate::subtitle_style::SubtitleStyle,
    #[serde(default = "default_log_poll_ms")]
    pub log_poll_ms: u64,
    /// Zero removes the initial-window limit, not the preview safety caps.
    #[serde(default = "default_log_tail_mib")]
    pub log_tail_mib: u64,
    #[serde(default, alias = "preview_filters")]
    pub content_filters: crate::content_types::ContentFilters,
    /// Show git status in listings and trees (capability `git-status`).
    #[serde(default = "default_true")]
    pub git_enabled: bool,
    /// Status letter in a gutter column.
    #[serde(default = "default_true")]
    pub git_gutter: bool,
    /// Tint file names by git status.
    #[serde(default = "default_true")]
    pub git_tint: bool,
    /// Saved SFTP connections. Never holds a password or passphrase.
    #[serde(default)]
    pub profiles: Vec<Profile>,
    /// Seconds between background refreshes of remote panes (also how fast a dead link shows).
    #[serde(default = "default_remote_poll", alias = "sftp_poll_secs")]
    pub remote_poll_secs: u64,
    /// Seconds a remote call may stall before the link counts as lost.
    #[serde(default = "default_remote_timeout", alias = "sftp_timeout_secs")]
    pub remote_timeout_secs: u64,
    /// Seconds between keepalive probes on an idle link (applies to new connections).
    #[serde(default = "default_remote_keepalive", alias = "sftp_keepalive_secs")]
    pub remote_keepalive_secs: u64,
    /// Refuse SMB connections that are not encrypted (applies to new connections).
    #[serde(default)]
    pub smb_require_encryption: bool,
    /// Refuse SFTP servers without a post-quantum key exchange (applies to new connections).
    #[serde(default)]
    pub sftp_require_post_quantum: bool,
    /// UI zoom factor (Ctrl+Shift+Plus / Minus), restored on start.
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    /// User bookmarks shown under Places (capability `places`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Bookmark>,
    /// Recent Find Files searches, newest first (see `search_cmds::MAX_HISTORY`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub search_history: Vec<crate::search_cmds::SavedSearch>,
    /// Shell for new terminal panes.
    #[serde(default)]
    pub terminal_shell: TerminalShell,
    /// Retained visual rows for newly opened terminal sessions.
    #[serde(default = "default_terminal_scrollback")]
    pub terminal_scrollback_rows: u64,
    /// Accent colour as `#rrggbb`; `None` keeps the theme's own.
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub density: Density,
    /// Interface text size in points.
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// Terminal text size in points.
    #[serde(default = "default_font_size")]
    pub terminal_font_size: f32,
    /// Height of a line of text in previews, Markdown, diffs and the Console, as a percentage
    /// of the font's line height (100-200, steps of 5).
    #[serde(default = "default_line_spacing")]
    pub line_spacing_pct: u64,
    /// Terminals use the application's line spacing instead of their own.
    #[serde(default)]
    pub terminal_line_spacing_same: bool,
    /// Terminal row height as a percentage of the font's line height (75-200, steps of 5).
    #[serde(default = "default_terminal_line_spacing")]
    pub terminal_line_spacing_pct: u64,
    /// Mouse-wheel and trackpad speed in terminals, in percent (50-300).
    #[serde(default = "default_terminal_scroll_speed")]
    pub terminal_scroll_speed_pct: u64,
    /// Quick successive wheel notches scroll progressively further in terminals.
    #[serde(default = "default_true")]
    pub terminal_wheel_acceleration: bool,
    /// Announce new terminal output to screen readers.
    #[serde(default = "default_true")]
    pub terminal_announce_output: bool,
    #[serde(default)]
    pub size_units: SizeUnits,
    /// The view mode new Files panes start in (List, Regular or Details); an unknown value
    /// reads as Regular.
    #[serde(default)]
    pub default_view: fm_layout::ListingView,
    #[serde(default)]
    pub date_format: DateFormat,
    /// Start with dot-files visible.
    #[serde(default)]
    pub show_hidden: bool,
    /// A single click opens a file or folder.
    #[serde(default)]
    pub single_click_open: bool,
    /// Pane headers leave out the buttons that have a shortcut or menu entry (zoom, maximize,
    /// close, back and forward).
    #[serde(default)]
    pub minimal_pane_headers: bool,
    /// Ask before a permanent delete.
    #[serde(default = "default_true")]
    pub confirm_delete: bool,
    /// Ask before running a program.
    #[serde(default = "default_true")]
    pub confirm_run: bool,
    #[serde(default = "default_thumb_memory")]
    pub thumb_memory_mib: u64,
    #[serde(default = "default_thumb_disk")]
    pub thumb_disk_mib: u64,
    /// Parent folder of the thumbnail cache; `None` uses the platform cache directory.
    #[serde(default)]
    pub thumb_cache_dir: Option<String>,
    /// Longest a preview may take to render.
    #[serde(default = "default_content_secs", alias = "preview_time_secs")]
    pub content_time_secs: u64,
    /// Behind SVG pictures in the Content pane.
    #[serde(default)]
    pub svg_background: SvgBackground,
    /// How PDF pages are sized in the Content pane.
    #[serde(default)]
    pub pdf_fit: crate::pdf_view::PdfFit,
    /// PDF page colours (original, dark, high contrast).
    #[serde(default)]
    pub pdf_colors: crate::pdf_view::PdfColors,
}

pub const FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 9.0..=24.0;
pub const THUMB_MEMORY_RANGE: std::ops::RangeInclusive<u64> = 32..=2048;
/// Default size of the in-memory thumbnail cache, in MiB.
pub const THUMB_MEMORY_DEFAULT_MIB: u64 = 128;
pub const THUMB_DISK_RANGE: std::ops::RangeInclusive<u64> = 32..=8192;
pub const CONTENT_TIME_RANGE: std::ops::RangeInclusive<u64> = 2..=120;

fn default_font_size() -> f32 {
    14.0
}
fn default_thumb_memory() -> u64 {
    THUMB_MEMORY_DEFAULT_MIB
}
fn default_thumb_disk() -> u64 {
    256
}
fn default_content_secs() -> u64 {
    15
}

/// An absolute, sane folder path for the thumbnail cache.
pub fn valid_cache_parent(dir: &Path) -> bool {
    let text = dir.to_string_lossy();
    dir.is_absolute() && text.len() <= 4096 && !text.chars().any(char::is_control)
}

/// Parse `#rrggbb` into its channels.
pub fn parse_hex_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Most bookmarks kept; longest bookmark name / uri.
pub const MAX_BOOKMARKS: usize = 200;
pub const MAX_BOOKMARK_NAME: usize = 100;
const MAX_BOOKMARK_URI: usize = 4096;

/// A folder pinned under Places.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub uri: String,
}

impl Bookmark {
    /// A non-empty, single-line name and a parseable uri, both within their caps.
    pub fn is_valid(&self) -> bool {
        let name = self.name.trim();
        !name.is_empty()
            && self.name.chars().count() <= MAX_BOOKMARK_NAME
            && !self.name.chars().any(char::is_control)
            && self.uri.len() <= MAX_BOOKMARK_URI
            && fm_vfs::VfsUri::parse(&self.uri).is_ok()
    }
}

/// Allowed UI zoom range and the step of one zoom command.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.5..=3.0;
pub const ZOOM_STEP: f32 = 0.1;

fn default_zoom() -> f32 {
    1.0
}
/// Allowed ranges (seconds) for the SFTP timing preferences.
pub const REMOTE_POLL_RANGE: std::ops::RangeInclusive<u64> = 1..=60;
pub const REMOTE_TIMEOUT_RANGE: std::ops::RangeInclusive<u64> = 2..=120;
pub const REMOTE_KEEPALIVE_RANGE: std::ops::RangeInclusive<u64> = 1..=60;
pub const LOG_POLL_RANGE: std::ops::RangeInclusive<u64> = 100..=60_000;
pub const LOG_TAIL_RANGE: std::ops::RangeInclusive<u64> = 1..=64;

fn default_log_poll_ms() -> u64 {
    500
}

pub const SKIP_RANGE: std::ops::RangeInclusive<u64> = 5..=300;
/// Allowed mouse-wheel speeds for the Content pane and editor, in percent.
pub const SCROLL_SPEED_RANGE: std::ops::RangeInclusive<u64> = 50..=300;

fn default_scroll_speed() -> u64 {
    100
}

/// Allowed line spacings of the application's text views, in percent of the font's line height.
pub const LINE_SPACING_RANGE: std::ops::RangeInclusive<u64> = 100..=200;
/// Granularity of the line spacings, in percent.
pub const LINE_SPACING_STEP: u64 = 5;

fn default_line_spacing() -> u64 {
    130
}

/// A stored line spacing as a factor, bounded to `range` and rounded to the step so
/// hand-edited values stay sane.
fn spacing_factor(pct: u64, range: &std::ops::RangeInclusive<u64>) -> f32 {
    let step = LINE_SPACING_STEP;
    let pct = (pct.min(1_000) + step / 2) / step * step;
    pct.clamp(*range.start(), *range.end()) as f32 / 100.0
}

/// Allowed terminal line spacings, in percent of the font's line height.
/// Below 100 % rows are shorter than the font's line height, for people who want them tight.
pub const TERMINAL_LINE_SPACING_RANGE: std::ops::RangeInclusive<u64> = 75..=200;

fn default_terminal_line_spacing() -> u64 {
    130
}

fn default_terminal_scroll_speed() -> u64 {
    100
}

fn default_search_view_height() -> u16 {
    220
}

fn default_skip_back() -> u64 {
    15
}

fn default_skip_forward() -> u64 {
    30
}

fn default_log_tail_mib() -> u64 {
    8
}

fn default_remote_poll() -> u64 {
    5
}
fn default_remote_timeout() -> u64 {
    fm_fs_sftp::DEFAULT_OP_TIMEOUT_SECS
}
fn default_remote_keepalive() -> u64 {
    fm_fs_sftp::DEFAULT_KEEPALIVE_SECS
}

fn default_terminal_scrollback() -> u64 {
    10_000
}

impl Prefs {
    pub fn log_poll(&self) -> std::time::Duration {
        std::time::Duration::from_millis(
            self.log_poll_ms
                .clamp(*LOG_POLL_RANGE.start(), *LOG_POLL_RANGE.end()),
        )
    }

    /// Wheel speed factor for the Content pane and editor (1.0 = 100 %), clamped.
    pub fn scroll_speed(&self) -> f32 {
        let pct = self
            .scroll_speed_pct
            .clamp(*SCROLL_SPEED_RANGE.start(), *SCROLL_SPEED_RANGE.end());
        pct as f32 / 100.0
    }

    pub fn log_limits(&self) -> fm_content::log::LogLimits {
        let limits = fm_content::log::LogLimits::default();
        let initial_tail = if self.log_tail_mib == 0 {
            limits.max_bytes
        } else {
            self.log_tail_mib
                .clamp(*LOG_TAIL_RANGE.start(), *LOG_TAIL_RANGE.end())
                << 20
        };
        fm_content::log::LogLimits {
            initial_tail,
            ..limits
        }
    }

    /// Push the SFTP timeouts to the backend (call after load and after every change).
    pub fn apply_sftp(&self) {
        fm_fs_sftp::set_timeouts(
            self.remote_timeout_secs
                .clamp(*REMOTE_TIMEOUT_RANGE.start(), *REMOTE_TIMEOUT_RANGE.end()),
            self.remote_keepalive_secs.clamp(
                *REMOTE_KEEPALIVE_RANGE.start(),
                *REMOTE_KEEPALIVE_RANGE.end(),
            ),
        );
    }

    /// The remote-pane refresh interval, clamped to the allowed range.
    pub fn remote_poll(&self) -> std::time::Duration {
        std::time::Duration::from_secs(
            self.remote_poll_secs
                .clamp(*REMOTE_POLL_RANGE.start(), *REMOTE_POLL_RANGE.end()),
        )
    }
}

/// Most saved connection profiles.
pub const MAX_PROFILES: usize = 50;
const MAX_PROFILE_FIELD: usize = 1024;

/// A saved SFTP connection: where to connect, never how to authenticate secretly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Absent in old files, which are all SFTP.
    #[serde(default, skip_serializing_if = "Protocol::is_default")]
    pub protocol: Protocol,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    /// Path of a private key file (the key itself is never stored).
    #[serde(default)]
    pub key_path: Option<String>,
    #[serde(default)]
    pub start_dir: Option<String>,
    /// SMB only: authentication domain / workgroup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// SMB only: share to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
}

/// Which backend a saved profile connects with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Sftp,
    Smb,
}

impl Protocol {
    fn is_default(&self) -> bool {
        *self == Self::Sftp
    }
}

fn default_port() -> u16 {
    22
}

impl Profile {
    /// Reject empty, oversized or control-character fields.
    pub fn validate(&self) -> Result<(), FmError> {
        let bad = |what: &str| FmError::InvalidParams(format!("profile {what} is invalid"));
        let ok = |s: &str| {
            !s.is_empty() && s.len() <= MAX_PROFILE_FIELD && !s.chars().any(|c| c.is_control())
        };
        let ok_opt = |s: &Option<String>| s.as_deref().is_none_or(ok);
        if !ok(&self.name) {
            return Err(bad("name"));
        }
        if !ok(&self.host) || self.host.contains(char::is_whitespace) {
            return Err(bad("host"));
        }
        if !ok(&self.user) {
            return Err(bad("user"));
        }
        if self.port == 0 {
            return Err(bad("port"));
        }
        if !ok_opt(&self.key_path) {
            return Err(bad("key path"));
        }
        if !ok_opt(&self.start_dir) {
            return Err(bad("start directory"));
        }
        if !ok_opt(&self.domain) {
            return Err(bad("domain"));
        }
        if !ok_opt(&self.share)
            || self
                .share
                .as_deref()
                .is_some_and(|s| s.contains(['/', '\\']))
        {
            return Err(bad("share"));
        }
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

fn default_spool_gib() -> u64 {
    fm_archive::limits::DEFAULT_SPOOL_CAP >> 30
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            check_updates: true,
            archives_browse: true,
            archives_in_tree: false,
            archives_rar_tool: String::new(),
            archives_patterns: String::new(),
            archives_spool_gib: default_spool_gib(),
            theme: ThemePreference::default(),
            window_maximized: false,
            window_geometry: None,
            last_dir: None,
            retarget_links: true,
            recursive_content: false,
            compact_thumb_names: false,
            content_remote_images: false,
            content_mermaid: true,
            content_wrap: false,
            content_audio_autoplay: false,
            content_video_autoplay: true,
            media_background_audio: true,
            media_gapless: true,
            media_hardware_decoding: true,
            media_autoplay_on_add: false,
            diagnostics_log: false,
            windows_renderer: WindowsRenderer::default(),
            windows_renderer_fallback: None,
            workspace_tab_order: WorkspaceTabOrder::default(),
            unsaved_workspaces: UnsavedWorkspaces::default(),
            pinned_dock: None,
            search_view: true,
            search_view_height: default_search_view_height(),
            media_skip_back_secs: default_skip_back(),
            scroll_speed_pct: default_scroll_speed(),
            phones_fast_path: Vec::new(),
            media_skip_forward_secs: default_skip_forward(),
            media_open_audio: MediaOpenTarget::default(),
            media_open_video: MediaOpenTarget::default(),
            editor: Default::default(),
            hints_seen: Vec::new(),
            subtitle_style: Default::default(),
            log_poll_ms: default_log_poll_ms(),
            log_tail_mib: default_log_tail_mib(),
            content_filters: crate::content_types::ContentFilters::default(),
            git_enabled: true,
            git_gutter: true,
            git_tint: true,
            profiles: Vec::new(),
            remote_poll_secs: default_remote_poll(),
            remote_timeout_secs: default_remote_timeout(),
            remote_keepalive_secs: default_remote_keepalive(),
            smb_require_encryption: false,
            sftp_require_post_quantum: false,
            zoom: default_zoom(),
            bookmarks: Vec::new(),
            search_history: Vec::new(),
            terminal_shell: TerminalShell::default(),
            terminal_scrollback_rows: default_terminal_scrollback(),
            accent: None,
            density: Density::default(),
            font_size: default_font_size(),
            terminal_font_size: default_font_size(),
            line_spacing_pct: default_line_spacing(),
            terminal_line_spacing_same: false,
            terminal_line_spacing_pct: default_terminal_line_spacing(),
            terminal_scroll_speed_pct: default_terminal_scroll_speed(),
            terminal_wheel_acceleration: true,
            terminal_announce_output: true,
            size_units: SizeUnits::default(),
            default_view: fm_layout::ListingView::default(),
            date_format: DateFormat::default(),
            show_hidden: false,
            single_click_open: false,
            minimal_pane_headers: false,
            confirm_delete: true,
            confirm_run: true,
            thumb_memory_mib: default_thumb_memory(),
            thumb_disk_mib: default_thumb_disk(),
            thumb_cache_dir: None,
            content_time_secs: default_content_secs(),
            svg_background: SvgBackground::default(),
            pdf_fit: Default::default(),
            pdf_colors: Default::default(),
        }
    }
}

impl Prefs {
    pub fn terminal_scrollback_rows(&self) -> usize {
        self.terminal_scrollback_rows.clamp(5_000, 1_000_000) as usize
    }
    fn clamp_f32(value: f32, default: f32) -> f32 {
        if value.is_finite() {
            value.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end())
        } else {
            default
        }
    }

    /// Interface font size, safe against hand-edited values.
    pub fn ui_font_size(&self) -> f32 {
        Self::clamp_f32(self.font_size, default_font_size())
    }

    pub fn term_font_size(&self) -> f32 {
        Self::clamp_f32(self.terminal_font_size, default_font_size())
    }

    /// Line height factor of the application's text views (1.0-2.0).
    pub fn line_spacing(&self) -> f32 {
        spacing_factor(self.line_spacing_pct, &LINE_SPACING_RANGE)
    }

    /// Terminal row height factor (0.75-2.0): the application's while terminals follow it.
    pub fn term_line_spacing(&self) -> f32 {
        if self.terminal_line_spacing_same {
            return self.line_spacing();
        }
        spacing_factor(self.terminal_line_spacing_pct, &TERMINAL_LINE_SPACING_RANGE)
    }

    /// Editor line height factor (1.0-2.0): the application's while the editor follows it.
    pub fn editor_line_spacing(&self) -> f32 {
        if self.editor.follows_line_spacing() {
            return self.line_spacing();
        }
        self.editor.own_line_spacing()
    }

    /// Terminal wheel speed factor (1.0 = 100 %), clamped.
    pub fn term_scroll_speed(&self) -> f32 {
        let pct = self
            .terminal_scroll_speed_pct
            .clamp(*SCROLL_SPEED_RANGE.start(), *SCROLL_SPEED_RANGE.end());
        pct as f32 / 100.0
    }

    /// The accent override, if it is a valid colour.
    pub fn accent_rgb(&self) -> Option<[u8; 3]> {
        self.accent.as_deref().and_then(parse_hex_color)
    }

    /// Where thumbnails live: a `thumbs` folder inside the chosen directory (so clearing
    /// or pruning never touches the user's own files), else the platform cache.
    pub fn thumb_cache_path(&self) -> Option<PathBuf> {
        match self.thumb_cache_dir.as_deref().map(Path::new) {
            Some(dir) if valid_cache_parent(dir) => Some(dir.join("thumbs")),
            _ => default_cache_dir().map(|d| d.join("thumbs")),
        }
    }

    pub fn content_budget(&self) -> std::time::Duration {
        std::time::Duration::from_secs(
            self.content_time_secs
                .clamp(*CONTENT_TIME_RANGE.start(), *CONTENT_TIME_RANGE.end()),
        )
    }

    /// The zoom to apply, safe against hand-edited values (NaN, out of range).
    pub fn zoom_factor(&self) -> f32 {
        if self.zoom.is_finite() {
            self.zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end())
        } else {
            1.0
        }
    }
}

/// File name inside the config directory.
pub const PREFS_FILE: &str = "prefs.toml";

/// Hard cap on the prefs file; larger files are ignored (defaults win).
pub const MAX_PREFS_BYTES: u64 = 10 * 1024 * 1024;

/// The app's own folders, named [`fm_brand::APP_DIR_NAME`]. Every config, cache and data
/// path comes from here so the folders always carry the same name.
pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", fm_brand::APP_DIR_NAME)
}

/// Platform config directory: `~/.config/<slug>/` (Linux),
/// `~/Library/Application Support/<slug>/` (macOS),
/// `%APPDATA%\<product name>\config\` (Windows).
pub fn default_config_dir() -> Option<PathBuf> {
    project_dirs().map(|dirs| dirs.config_dir().to_path_buf())
}

/// Platform cache directory for regenerable data (thumbnails).
pub fn default_cache_dir() -> Option<PathBuf> {
    project_dirs().map(|dirs| dirs.cache_dir().to_path_buf())
}

/// Give the app's folders their exact name where they exist with other capitals: Windows
/// keeps the capitals a folder was created with (earlier versions used the lowercase slug,
/// the installer uses the product name). Best effort, at startup, before anything is read;
/// returns the folders renamed. A no-op outside Windows, where names are case-sensitive.
pub fn fix_app_dir_case() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let Some(dirs) = project_dirs() else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = [dirs.config_dir(), dirs.cache_dir(), dirs.data_local_dir()]
        .iter()
        .filter_map(|dir| dir.parent().map(Path::to_path_buf))
        .collect();
    roots.dedup();
    roots
        .into_iter()
        .filter(|root| fix_dir_case(root).unwrap_or(false))
        .collect()
}

/// Rename the folder in `root`'s parent whose name equals `root`'s name ignoring ASCII case
/// to exactly `root`. Nothing happens when the exact name exists or no such folder exists.
fn fix_dir_case(root: &Path) -> std::io::Result<bool> {
    let (Some(parent), Some(want)) = (root.parent(), root.file_name()) else {
        return Ok(false);
    };
    let Some(want) = want.to_str() else {
        return Ok(false);
    };
    let mut other = None;
    for entry in std::fs::read_dir(parent)?.take(100_000) {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == want {
            return Ok(false);
        }
        if name.eq_ignore_ascii_case(want) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            other = Some(entry.path());
        }
    }
    match other {
        Some(from) => std::fs::rename(from, root).map(|()| true),
        None => Ok(false),
    }
}

/// Load preferences from `path`. Missing, unreadable, corrupt or oversized files
/// yield `Prefs::default()` — load never fails and never panics.
pub fn load(path: &Path) -> Prefs {
    let size = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(_) => return Prefs::default(),
    };
    if size > MAX_PREFS_BYTES {
        return Prefs::default();
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return Prefs::default(),
    };
    let mut prefs: Prefs = toml::from_str(&text).unwrap_or_else(|_| salvage(&text));
    if let Err(error) = prefs.content_filters.compile() {
        eprintln!("Invalid content filename filters; restoring defaults: {error}");
        prefs.content_filters = crate::content_types::ContentFilters::default();
    }
    // A hand-edited file may hold junk bookmarks: drop them rather than the whole file.
    prefs.bookmarks.retain(Bookmark::is_valid);
    prefs.bookmarks.truncate(MAX_BOOKMARKS);
    prefs.hints_seen.retain(|id| is_hint_id(id));
    let mut seen = std::collections::HashSet::new();
    prefs.hints_seen.retain(|id| seen.insert(id.clone()));
    prefs.hints_seen.truncate(MAX_HINTS_SEEN);
    let mut seen = std::collections::HashSet::new();
    prefs
        .phones_fast_path
        .retain(|k| is_phone_key(k) && seen.insert(k.clone()));
    prefs.phones_fast_path.truncate(MAX_FAST_PHONES);
    prefs
}

/// Most phones remembered with fast transfers on.
pub const MAX_FAST_PHONES: usize = 64;

/// A phone's device key: 16 lowercase hex digits.
pub fn is_phone_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A file that does not load as a whole (a hand edit left out or mistyped one value):
/// keep every top-level setting that is valid on its own and use the default only for
/// the others, instead of resetting everything. Only key names are reported.
fn salvage(text: &str) -> Prefs {
    let Ok(table) = toml::from_str::<toml::Table>(text) else {
        eprintln!("Preferences file is not valid TOML; using defaults");
        return Prefs::default();
    };
    let mut kept = toml::Table::new();
    let mut dropped = Vec::new();
    for (key, value) in table {
        let mut single = toml::Table::new();
        single.insert(key.clone(), value.clone());
        if toml::Value::Table(single).try_into::<Prefs>().is_ok() {
            kept.insert(key, value);
        } else {
            dropped.push(key);
        }
    }
    if !dropped.is_empty() {
        eprintln!(
            "Ignoring invalid preferences (defaults used): {}",
            dropped.join(", ")
        );
    }
    toml::Value::Table(kept).try_into().unwrap_or_default()
}

impl Prefs {
    /// Whether the one-time hint `id` was already shown.
    pub fn hint_seen(&self, id: &str) -> bool {
        self.hints_seen.iter().any(|seen| seen == id)
    }

    /// Remember that hint `id` was shown (bounded; the oldest makes room).
    pub fn mark_hint_seen(&mut self, id: &str) {
        if !is_hint_id(id) || self.hint_seen(id) {
            return;
        }
        if self.hints_seen.len() >= MAX_HINTS_SEEN {
            self.hints_seen.remove(0);
        }
        self.hints_seen.push(id.to_string());
    }
}

/// Save preferences into `dir`/`prefs.toml` (creating the directory, owner-only).
pub fn save(dir: &Path, prefs: &Prefs) -> Result<(), FmError> {
    let text = toml::to_string(prefs).map_err(|err| FmError::Io(std::io::Error::other(err)))?;
    write_atomic(dir, PREFS_FILE, text.as_bytes())
}

/// Write `dir`/`file` owner-only through a temp file and an atomic rename.
pub(crate) fn write_atomic(dir: &Path, file: &str, bytes: &[u8]) -> Result<(), FmError> {
    create_config_dir(dir)?;
    let final_path = dir.join(file);
    let tmp_path = dir.join(format!("{file}.tmp"));
    write_owner_only(&tmp_path, bytes)?;
    std::fs::rename(&tmp_path, &final_path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp_path);
        FmError::Io(err)
    })
}

fn create_config_dir(dir: &Path) -> Result<(), FmError> {
    std::fs::create_dir_all(dir).map_err(FmError::Io)?;
    set_owner_only_dir(dir)
}

#[cfg(unix)]
fn set_owner_only_dir(dir: &Path) -> Result<(), FmError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(FmError::Io)
}

#[cfg(not(unix))]
fn set_owner_only_dir(_dir: &Path) -> Result<(), FmError> {
    // Windows: ACLs are inherited from the per-user profile; the scaffold relies on that.
    Ok(())
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<(), FmError> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(FmError::Io)?;
    file.write_all(bytes).map_err(FmError::Io)?;
    file.sync_all().map_err(FmError::Io)?;
    // Re-assert in case the file already existed with wider permissions.
    set_owner_only_file(path)?;
    Ok(())
}

#[cfg(unix)]
fn set_owner_only_file(path: &Path) -> Result<(), FmError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(FmError::Io)
}

#[cfg(not(unix))]
fn set_owner_only_file(_path: &Path) -> Result<(), FmError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        tempfile::tempdir().map(|d| d.keep()).unwrap_or_else(|_| {
            // Extremely unlikely; fall back to a unique path under the OS temp dir.
            std::env::temp_dir().join(format!("fm-prefs-test-{}", std::process::id()))
        })
    }

    #[test]
    fn media_open_targets_and_seen_hints_round_trip_and_junk_is_dropped() {
        let dir = temp_dir();
        let mut prefs = Prefs {
            media_open_audio: MediaOpenTarget::MediaPane,
            ..Prefs::default()
        };
        prefs.mark_hint_seen("media-open");
        prefs.mark_hint_seen("media-open");
        prefs.mark_hint_seen("Bad Id!");
        assert_eq!(prefs.hints_seen, ["media-open"]);
        save(&dir, &prefs).expect("save");
        assert_eq!(load(&dir.join(PREFS_FILE)), prefs);

        // Old files have neither field; hand-edited junk ids are dropped, not the file.
        std::fs::write(dir.join(PREFS_FILE), "check_updates = true\n").expect("write");
        let old = load(&dir.join(PREFS_FILE));
        assert_eq!(old.media_open_audio, MediaOpenTarget::DefaultApp);
        assert_eq!(old.media_open_video, MediaOpenTarget::DefaultApp);
        assert!(old.hints_seen.is_empty());
        let long = "x".repeat(MAX_HINT_ID + 1);
        let many: Vec<String> = (0..MAX_HINTS_SEEN + 10)
            .map(|n| format!("\"h{n}\""))
            .collect();
        std::fs::write(
            dir.join(PREFS_FILE),
            format!(
                "hints_seen = [\"a\", \"a\", \"{long}\", \"UP\", {}]\n",
                many.join(", ")
            ),
        )
        .expect("write");
        let junk = load(&dir.join(PREFS_FILE));
        assert_eq!(junk.hints_seen.len(), MAX_HINTS_SEEN);
        assert_eq!(junk.hints_seen[0], "a");
        assert!(junk.hints_seen.iter().all(|id| is_hint_id(id)));
        for n in 0..MAX_HINTS_SEEN + 5 {
            prefs.mark_hint_seen(&format!("k{n}"));
        }
        assert_eq!(prefs.hints_seen.len(), MAX_HINTS_SEEN);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = temp_dir();
        let prefs = load(&dir.join(PREFS_FILE));
        assert_eq!(prefs, Prefs::default());
    }

    #[test]
    fn round_trip_theme() {
        let dir = temp_dir();
        let prefs = Prefs {
            theme: ThemePreference::Dark,
            window_maximized: true,
            window_geometry: Some(WindowGeometry {
                size: [1200.0, 800.0],
                position: Some([-900.0, 75.0]),
                scale_factor: 2.0,
            }),
            last_dir: Some("/home/alice".to_string()),
            retarget_links: false,
            recursive_content: true,
            profiles: vec![
                Profile {
                    name: "nas".to_string(),
                    host: "nas.local".to_string(),
                    port: 2222,
                    user: "alice".to_string(),
                    key_path: Some("/home/alice/.ssh/id_ed25519".to_string()),
                    start_dir: None,
                    protocol: Protocol::Sftp,
                    domain: None,
                    share: None,
                },
                Profile {
                    protocol: Protocol::Smb,
                    name: "pc".to_string(),
                    host: "pc.local".to_string(),
                    port: 445,
                    user: "bob".to_string(),
                    key_path: None,
                    start_dir: None,
                    domain: Some("WORKGROUP".to_string()),
                    share: Some("Public".to_string()),
                },
            ],
            ..Prefs::default()
        };
        save(&dir, &prefs).expect("save");
        assert_eq!(load(&dir.join(PREFS_FILE)), prefs);
    }

    #[test]
    fn invalid_toml_yields_defaults_and_keeps_file() {
        let dir = temp_dir();
        let path = dir.join(PREFS_FILE);
        std::fs::write(&path, "not = = valid toml [[[").expect("write");
        assert_eq!(load(&path), Prefs::default());
        let after = std::fs::read_to_string(&path).expect("read");
        assert_eq!(
            after, "not = = valid toml [[[",
            "load must not rewrite the file"
        );
    }

    #[test]
    fn oversized_file_yields_defaults() {
        let dir = temp_dir();
        let path = dir.join(PREFS_FILE);
        let big = "x".repeat((MAX_PREFS_BYTES + 1) as usize);
        std::fs::write(&path, big).expect("write");
        assert_eq!(load(&path), Prefs::default());
    }

    #[test]
    fn many_unknown_fields_yield_defaults() {
        let dir = temp_dir();
        let path = dir.join(PREFS_FILE);
        let mut doc = String::new();
        for i in 0..10_000 {
            doc.push_str(&format!("junk{i} = {i}\n"));
        }
        std::fs::write(&path, doc).expect("write");
        // Unknown fields are ignored; known fields fall back to defaults.
        assert_eq!(load(&path), Prefs::default());
    }

    #[test]
    fn the_thumbnail_memory_cache_defaults_to_128_mib() {
        assert_eq!(Prefs::default().thumb_memory_mib, 128);
        assert_eq!(crate::thumbs::MEMORY_BYTES, 128 << 20);
        assert!(THUMB_MEMORY_RANGE.contains(&THUMB_MEMORY_DEFAULT_MIB));
        // A file without the key gets the default too.
        let parsed: Prefs = toml::from_str("").expect("empty prefs");
        assert_eq!(parsed.thumb_memory_mib, 128);
    }

    #[test]
    fn closed_schema_has_exactly_the_allowed_keys() {
        let prefs = Prefs {
            theme: ThemePreference::Dark,
            window_maximized: false,
            window_geometry: Some(WindowGeometry {
                size: [1200.0, 800.0],
                position: Some([100.0, 75.0]),
                scale_factor: 1.0,
            }),
            last_dir: Some("/tmp".to_string()),
            retarget_links: true,
            recursive_content: false,
            profiles: Vec::new(),
            bookmarks: vec![Bookmark {
                name: "Photos".into(),
                uri: "/home/u/Photos".into(),
            }],
            windows_renderer_fallback: Some(RendererFallback::Opengl),
            phones_fast_path: vec!["0123456789abcdef".into()],
            ..Prefs::default()
        };
        let text = toml::to_string(&prefs).expect("serialize");
        let parsed: toml::Table = toml::from_str(&text).expect("parse");
        let back: Prefs = toml::from_str(&text).expect("round trip");
        assert_eq!(
            back.windows_renderer_fallback,
            Some(RendererFallback::Opengl)
        );
        let mut keys: Vec<String> = parsed.keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "archives_browse",
                "archives_in_tree",
                "archives_spool_gib",
                "bookmarks",
                "check_updates",
                "compact_thumb_names",
                "confirm_delete",
                "confirm_run",
                "content_audio_autoplay",
                "content_filters",
                "content_mermaid",
                "content_remote_images",
                "content_time_secs",
                "content_video_autoplay",
                "content_wrap",
                "date_format",
                "default_view",
                "density",
                "diagnostics_log",
                "editor",
                "font_size",
                "git_enabled",
                "git_gutter",
                "git_tint",
                "last_dir",
                "line_spacing_pct",
                "log_poll_ms",
                "log_tail_mib",
                "media_autoplay_on_add",
                "media_background_audio",
                "media_gapless",
                "media_hardware_decoding",
                "media_open_audio",
                "media_open_video",
                "media_skip_back_secs",
                "media_skip_forward_secs",
                "minimal_pane_headers",
                "pdf_colors",
                "pdf_fit",
                "phones_fast_path",
                "profiles",
                "recursive_content",
                "remote_keepalive_secs",
                "remote_poll_secs",
                "remote_timeout_secs",
                "retarget_links",
                "scroll_speed_pct",
                "search_view",
                "search_view_height",
                "sftp_require_post_quantum",
                "show_hidden",
                "single_click_open",
                "size_units",
                "smb_require_encryption",
                "subtitle_style",
                "svg_background",
                "terminal_announce_output",
                "terminal_font_size",
                "terminal_line_spacing_pct",
                "terminal_line_spacing_same",
                "terminal_scroll_speed_pct",
                "terminal_scrollback_rows",
                "terminal_shell",
                "terminal_wheel_acceleration",
                "theme",
                "thumb_disk_mib",
                "thumb_memory_mib",
                "unsaved_workspaces",
                "window_geometry",
                "window_maximized",
                "windows_renderer",
                "windows_renderer_fallback",
                "workspace_tab_order",
                "zoom"
            ]
        );
        let geometry = parsed
            .get("window_geometry")
            .and_then(toml::Value::as_table)
            .expect("geometry table");
        let mut geometry_keys: Vec<_> = geometry.keys().map(String::as_str).collect();
        geometry_keys.sort();
        assert_eq!(geometry_keys, ["position", "scale_factor", "size"]);
        // No secret-ish key can appear.
        for key in &keys {
            let lower = key.to_ascii_lowercase();
            for banned in ["pass", "secret", "token", "key", "credential"] {
                assert!(
                    !lower.contains(banned),
                    "schema grew a suspicious key: {key}"
                );
            }
        }
    }

    #[test]
    fn junk_phone_keys_are_dropped_on_load() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join(PREFS_FILE);
        let mut keys: Vec<String> = [
            "0123456789abcdef",
            "0123456789abcdef",
            "0123456789ABCDEF",
            "short",
            "0123456789abcdeg",
            "../../etc/passwd",
        ]
        .iter()
        .map(|k| format!("\"{k}\""))
        .collect();
        keys.extend((0..MAX_FAST_PHONES + 5).map(|i| format!("\"{i:016x}\"")));
        let text = format!("phones_fast_path = [{}]\n", keys.join(", "));
        std::fs::write(&path, text).expect("write");
        let prefs = load(&path);
        assert_eq!(prefs.phones_fast_path.len(), MAX_FAST_PHONES);
        assert_eq!(prefs.phones_fast_path[0], "0123456789abcdef");
        assert_eq!(
            prefs
                .phones_fast_path
                .iter()
                .filter(|k| *k == "0123456789abcdef")
                .count(),
            1
        );
        assert!(prefs.phones_fast_path.iter().all(|k| is_phone_key(k)));
    }

    #[test]
    fn junk_bookmarks_are_dropped_on_load_and_the_rest_kept() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join(PREFS_FILE);
        let long = "n".repeat(MAX_BOOKMARK_NAME + 1);
        let mut text = String::from("theme = \"dark\"\n");
        for (name, uri) in [
            ("Photos", "/home/u/Photos"),
            ("", "/x"),
            ("bad\\u0007", "/x"),
            (long.as_str(), "/x"),
            ("NoUri", "not a uri at all"),
        ] {
            text.push_str(&format!(
                "[[bookmarks]]\nname = \"{name}\"\nuri = \"{uri}\"\n"
            ));
        }
        for i in 0..MAX_BOOKMARKS + 5 {
            text.push_str(&format!(
                "[[bookmarks]]\nname = \"b{i}\"\nuri = \"/b/{i}\"\n"
            ));
        }
        std::fs::write(&path, text).expect("write");
        let prefs = load(&path);
        assert_eq!(prefs.theme, ThemePreference::Dark);
        assert_eq!(prefs.bookmarks.len(), MAX_BOOKMARKS);
        assert_eq!(prefs.bookmarks[0].name, "Photos");
        assert!(prefs.bookmarks.iter().all(Bookmark::is_valid));
    }

    #[test]
    fn a_partial_window_geometry_keeps_every_other_setting() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join(PREFS_FILE);
        std::fs::write(
            &path,
            "check_updates = false\ntheme = \"dark\"\n[window_geometry]\nsize = [1440.0, 900.0]\n",
        )
        .expect("write");
        let prefs = load(&path);
        assert!(!prefs.check_updates);
        assert_eq!(prefs.theme, ThemePreference::Dark);
        let geometry = prefs.window_geometry.expect("geometry kept");
        assert_eq!(geometry.size, [1440.0, 900.0]);
        assert_eq!((geometry.position, geometry.scale_factor), (None, 1.0));
    }

    #[test]
    fn one_invalid_setting_falls_back_alone() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join(PREFS_FILE);
        std::fs::write(
            &path,
            "check_updates = false\ntheme = \"no-such-theme\"\nzoom = \"big\"\n\
             [window_geometry]\nposition = [1.0, 2.0]\n",
        )
        .expect("write");
        let prefs = load(&path);
        assert!(!prefs.check_updates, "valid setting kept");
        let defaults = Prefs::default();
        assert_eq!(prefs.theme, defaults.theme);
        assert_eq!(prefs.zoom, defaults.zoom);
        assert_eq!(
            prefs.window_geometry, None,
            "geometry without a size is dropped"
        );
        std::fs::write(&path, "theme = [unclosed").expect("write");
        assert_eq!(load(&path), defaults, "unparsable file uses defaults");
    }

    #[test]
    fn window_geometry_rejects_nonfinite_and_absurd_values() {
        let valid = WindowGeometry {
            size: [1200.0, 800.0],
            position: Some([-900.0, 75.0]),
            scale_factor: 2.0,
        };
        assert!(valid.is_valid());
        for value in [f32::NAN, f32::INFINITY, -1.0, 0.0, 32769.0] {
            assert!(
                !WindowGeometry {
                    size: [value, 800.0],
                    ..valid
                }
                .is_valid()
            );
        }
        assert!(
            !WindowGeometry {
                position: Some([f32::INFINITY, 0.0]),
                ..valid
            }
            .is_valid()
        );
        assert!(
            !WindowGeometry {
                scale_factor: 0.0,
                ..valid
            }
            .is_valid()
        );
        assert!(
            WindowGeometry {
                position: None,
                ..valid
            }
            .is_valid()
        );
    }

    #[test]
    fn preferences_from_0_4_5_load_into_content_settings_and_save_under_new_names() {
        let old = "recursive_preview = true\npreview_remote_images = true\n\
                   preview_mermaid = false\npreview_wrap = true\n\
                   preview_audio_autoplay = true\npreview_video_autoplay = false\n\
                   preview_time_secs = 42\n";
        let prefs: Prefs = toml::from_str(old).expect("0.4.5 preferences");
        assert!(prefs.recursive_content);
        assert!(prefs.content_remote_images);
        assert!(!prefs.content_mermaid);
        assert!(prefs.content_wrap);
        assert!(prefs.content_audio_autoplay);
        assert!(!prefs.content_video_autoplay);
        assert_eq!(prefs.content_time_secs, 42);
        let encoded = toml::to_string(&prefs).expect("encode");
        assert!(encoded.contains("content_wrap = true"));
        assert!(!encoded.contains("preview_"));
    }

    #[test]
    fn update_checks_default_on_and_opt_out_round_trips() {
        let old: Prefs = toml::from_str("").expect("old preferences");
        assert!(old.check_updates);
        let prefs = Prefs {
            check_updates: false,
            ..Prefs::default()
        };
        let encoded = toml::to_string(&prefs).expect("encode");
        let decoded: Prefs = toml::from_str(&encoded).expect("decode");
        assert!(!decoded.check_updates);
    }

    #[test]
    fn profile_fields_are_closed_and_validated() {
        let profile = Profile {
            name: "nas".to_string(),
            host: "nas.local".to_string(),
            port: 22,
            user: "alice".to_string(),
            key_path: None,
            start_dir: Some("/srv".to_string()),
            protocol: Protocol::Sftp,
            domain: None,
            share: None,
        };
        assert!(profile.validate().is_ok());
        let text = toml::to_string(&Prefs {
            profiles: vec![profile.clone()],
            ..Prefs::default()
        })
        .expect("serialize");
        let parsed: toml::Table = toml::from_str(&text).expect("parse");
        let row = parsed["profiles"][0].as_table().expect("table");
        let mut keys: Vec<&str> = row.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["host", "name", "port", "start_dir", "user"]);
        for bad in [
            Profile {
                host: "a b".into(),
                ..profile.clone()
            },
            Profile {
                name: String::new(),
                ..profile.clone()
            },
            Profile {
                user: "x".repeat(2000),
                ..profile.clone()
            },
            Profile { port: 0, ..profile },
        ] {
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn old_files_load_with_legacy_timing_keys_and_sftp_profiles() {
        let dir = temp_dir();
        let path = dir.join(PREFS_FILE);
        std::fs::write(
            &path,
            "sftp_poll_secs = 7\nsftp_timeout_secs = 9\nsftp_keepalive_secs = 11\n\
             [[profiles]]\nname = \"nas\"\nhost = \"nas.local\"\nuser = \"alice\"\n",
        )
        .expect("write");
        let prefs = load(&path);
        assert_eq!(prefs.remote_poll_secs, 7);
        assert_eq!(prefs.remote_timeout_secs, 9);
        assert_eq!(prefs.remote_keepalive_secs, 11);
        assert_eq!(prefs.profiles.len(), 1);
        assert_eq!(prefs.profiles[0].protocol, Protocol::Sftp);
        assert_eq!(prefs.profiles[0].port, 22);
        assert!(prefs.profiles[0].share.is_none());
    }

    #[test]
    fn smb_profiles_round_trip_without_secrets() {
        let profile = Profile {
            protocol: Protocol::Smb,
            name: "pc".into(),
            host: "pc.local".into(),
            port: 445,
            user: "bob".into(),
            key_path: None,
            start_dir: None,
            domain: Some("WORKGROUP".into()),
            share: Some("Public".into()),
        };
        assert!(profile.validate().is_ok());
        let text = toml::to_string(&Prefs {
            profiles: vec![profile.clone()],
            ..Prefs::default()
        })
        .expect("serialize");
        assert!(!text.to_ascii_lowercase().contains("pass"));
        let back: Prefs = toml::from_str(&text).expect("parse");
        assert_eq!(back.profiles, vec![profile.clone()]);
        let bad = Profile {
            share: Some("a/b".into()),
            ..profile
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn failed_temp_write_preserves_existing_prefs() {
        let dir = temp_dir();
        let prefs = Prefs {
            theme: ThemePreference::Light,
            ..Prefs::default()
        };
        save(&dir, &prefs).expect("save");
        let path = dir.join(PREFS_FILE);
        let before = std::fs::read_to_string(&path).expect("read");
        // Make the temp path unusable: a directory in the way.
        std::fs::create_dir(dir.join(format!("{PREFS_FILE}.tmp"))).expect("mkdir trap");
        let other = Prefs {
            theme: ThemePreference::Dark,
            ..Prefs::default()
        };
        assert!(save(&dir, &other).is_err());
        let after = std::fs::read_to_string(&path).expect("read");
        assert_eq!(before, after, "existing prefs must survive a failed save");
    }

    #[cfg(unix)]
    #[test]
    fn unix_permissions_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir();
        save(&dir, &Prefs::default()).expect("save");
        let dir_mode = std::fs::metadata(&dir).expect("meta").permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(dir.join(PREFS_FILE))
            .expect("meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "config dir must be owner-only");
        assert_eq!(file_mode, 0o600, "prefs file must be owner-only");
    }

    #[test]
    fn default_config_dir_is_absolute_and_slug_scoped() {
        let dir = default_config_dir().expect("config dir on this platform");
        assert!(dir.is_absolute(), "{dir:?} should be absolute");
        assert!(
            dir.to_string_lossy().contains(fm_brand::APP_DIR_NAME),
            "{dir:?} should be scoped to the app folder name"
        );
    }

    #[test]
    fn every_app_folder_carries_the_same_name() {
        let dirs = project_dirs().expect("dirs");
        for dir in [dirs.config_dir(), dirs.cache_dir(), dirs.data_local_dir()] {
            assert!(
                dir.components()
                    .any(|c| c.as_os_str() == std::ffi::OsStr::new(fm_brand::APP_DIR_NAME)),
                "{dir:?}"
            );
        }
        assert_eq!(
            fm_brand::APP_DIR_NAME,
            if cfg!(windows) {
                fm_brand::APP_NAME
            } else {
                fm_brand::APP_SLUG
            }
        );
        if !cfg!(windows) {
            assert!(fix_app_dir_case().is_empty(), "a no-op outside Windows");
        }
    }

    #[test]
    fn a_folder_with_other_capitals_gets_the_exact_name_and_keeps_its_files() {
        let tmp = tempfile::tempdir().expect("tempdir");
        // Earlier versions' lowercase folder, and the product-name folder it should become.
        let old = tmp.path().join(fm_brand::APP_SLUG);
        std::fs::create_dir_all(old.join("config")).expect("mkdir");
        std::fs::write(old.join("config").join("prefs.toml"), "theme = \"dark\"\n").expect("write");
        let want = tmp.path().join(fm_brand::APP_NAME);
        assert!(fix_dir_case(&want).expect("rename"));
        let names: Vec<String> = std::fs::read_dir(tmp.path())
            .expect("read")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [fm_brand::APP_NAME]);
        assert!(want.join("config").join("prefs.toml").is_file());
        // Already exact, or nothing there: untouched.
        assert!(!fix_dir_case(&want).expect("again"));
        assert!(!fix_dir_case(&tmp.path().join("Other")).expect("absent"));
        // A file with that name is not a folder to rename.
        std::fs::write(tmp.path().join("other"), "x").expect("file");
        assert!(!fix_dir_case(&tmp.path().join("OTHER")).expect("file"));
    }
}
