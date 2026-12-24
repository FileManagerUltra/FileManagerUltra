//! `prefs.set` — validated single-value settings of the Preferences dialog (appearance,
//! file display, confirmations, caches). One command, one key per call, bounded values.

use fm_vfs::FmError;
use serde_json::Value;

use crate::file_cmds::object;
use crate::prefs::{
    CONTENT_TIME_RANGE, DateFormat, Density, FONT_SIZE_RANGE, Prefs, SizeUnits, THUMB_DISK_RANGE,
    THUMB_MEMORY_RANGE, parse_hex_color,
};
use crate::registry::CommandSpec;
use crate::session::Session;

const KEYS: &str = "accent (\"default\"|\"#rrggbb\"), density (compact|normal|comfortable), \
    font_size 9-24, terminal_font_size 9-24, line_spacing_pct 100-200 (steps of 5), terminal_line_spacing_pct 75-200 (steps of 5), terminal_line_spacing_same (bool), terminal_scroll_speed_pct 50-300, terminal_wheel_acceleration (bool), terminal_announce_output (bool), terminal_scrollback_rows 5000-1000000, size_units (binary|decimal|bytes), \
    date_format (iso|isoseconds|us|eu), show_hidden, single_click_open, minimal_pane_headers, confirm_delete, \
    confirm_run (bool), git_enabled, git_gutter, git_tint, content_audio_autoplay, content_video_autoplay, media_background_audio, media_gapless (bool), media_hardware_decoding (bool), media_autoplay_on_add (bool), diagnostics_log (bool), windows_renderer (direct3d|opengl), scroll_speed_pct 50-300, workspace_tab_order (recent|cycle), unsaved_workspaces (ask|save|discard), media_skip_back_secs 5-300, media_skip_forward_secs 5-300, thumb_memory_mib 32-2048, thumb_disk_mib 32-8192, thumb_cache_dir (\"default\"|absolute path), content_time_secs 2-120, archives_rar_tool (\"\"|absolute path of 7-Zip or unrar), archives_patterns (\"cbz=zip, epub=zip\"), archives_spool_gib 1-1024";

fn bad(key: &str, expect: &str) -> FmError {
    FmError::InvalidParams(format!("{key} must be {expect}"))
}

fn boolean(key: &str, value: &Value) -> Result<bool, FmError> {
    value.as_bool().ok_or_else(|| bad(key, "true or false"))
}

fn font(key: &str, value: &Value) -> Result<f32, FmError> {
    let size = value
        .as_f64()
        .filter(|v| v.is_finite() && FONT_SIZE_RANGE.contains(&(*v as f32)))
        .ok_or_else(|| bad(key, "a number from 9 to 24"))?;
    Ok(((size * 2.0).round() / 2.0) as f32)
}

fn ranged(key: &str, value: &Value, range: &std::ops::RangeInclusive<u64>) -> Result<u64, FmError> {
    value
        .as_u64()
        .filter(|n| range.contains(n))
        .ok_or_else(|| bad(key, &format!("{}-{}", range.start(), range.end())))
}

/// A line spacing in `range`, on a whole step.
fn spacing(
    key: &str,
    value: &Value,
    range: &std::ops::RangeInclusive<u64>,
) -> Result<u64, FmError> {
    let step = crate::prefs::LINE_SPACING_STEP;
    value
        .as_u64()
        .filter(|n| range.contains(n) && n % step == 0)
        .ok_or_else(|| {
            let (lo, hi) = (range.start(), range.end());
            bad(key, &format!("a multiple of {step} from {lo} to {hi}"))
        })
}

fn choice<'a>(key: &str, value: &'a Value, allowed: &[&str]) -> Result<&'a str, FmError> {
    value
        .as_str()
        .filter(|v| allowed.contains(v))
        .ok_or_else(|| bad(key, &format!("one of {}", allowed.join(", "))))
}

/// Validate and apply one `key`/`value` pair.
pub fn set(s: &mut Session, key: &str, value: &Value) -> Result<(), FmError> {
    match key {
        "accent" => {
            let text = value.as_str().ok_or_else(|| bad(key, "a string"))?;
            s.prefs.accent = if text == "default" {
                None
            } else if parse_hex_color(text).is_some() {
                Some(text.to_ascii_lowercase())
            } else {
                return Err(bad(key, "\"default\" or #rrggbb"));
            };
        }
        "density" => {
            s.prefs.density = match choice(key, value, &["compact", "normal", "comfortable"])? {
                "compact" => Density::Compact,
                "comfortable" => Density::Comfortable,
                _ => Density::Normal,
            };
        }
        "font_size" => s.prefs.font_size = font(key, value)?,
        "terminal_font_size" => s.prefs.terminal_font_size = font(key, value)?,
        "terminal_scrollback_rows" => {
            s.prefs.terminal_scrollback_rows = ranged(key, value, &(5_000..=1_000_000))?;
        }
        "terminal_line_spacing_pct" => {
            s.prefs.terminal_line_spacing_pct =
                spacing(key, value, &crate::prefs::TERMINAL_LINE_SPACING_RANGE)?;
            // An own value is what the user wants for terminals.
            s.prefs.terminal_line_spacing_same = false;
        }
        "terminal_line_spacing_same" => {
            s.prefs.terminal_line_spacing_same = boolean(key, value)?;
        }
        "line_spacing_pct" => {
            s.prefs.line_spacing_pct = spacing(key, value, &crate::prefs::LINE_SPACING_RANGE)?;
        }
        "terminal_scroll_speed_pct" => {
            s.prefs.terminal_scroll_speed_pct =
                ranged(key, value, &crate::prefs::SCROLL_SPEED_RANGE)?;
        }
        "terminal_wheel_acceleration" => {
            s.prefs.terminal_wheel_acceleration = boolean(key, value)?;
        }
        "terminal_announce_output" => s.prefs.terminal_announce_output = boolean(key, value)?,
        "size_units" => {
            s.prefs.size_units = match choice(key, value, &["binary", "decimal", "bytes"])? {
                "decimal" => SizeUnits::Decimal,
                "bytes" => SizeUnits::Bytes,
                _ => SizeUnits::Binary,
            };
        }
        "date_format" => {
            s.prefs.date_format = match choice(key, value, &["iso", "isoseconds", "us", "eu"])? {
                "isoseconds" => DateFormat::IsoSeconds,
                "us" => DateFormat::Us,
                "eu" => DateFormat::Eu,
                _ => DateFormat::Iso,
            };
        }
        "show_hidden" => {
            let on = boolean(key, value)?;
            s.prefs.show_hidden = on;
            if s.show_hidden != on {
                s.dispatch("view.hidden.toggle", &Value::Null)?;
            }
        }
        "git_enabled" => s.prefs.git_enabled = boolean(key, value)?,
        "git_gutter" => s.prefs.git_gutter = boolean(key, value)?,
        "git_tint" => s.prefs.git_tint = boolean(key, value)?,
        "single_click_open" => s.prefs.single_click_open = boolean(key, value)?,
        "minimal_pane_headers" => s.prefs.minimal_pane_headers = boolean(key, value)?,
        "confirm_delete" => s.prefs.confirm_delete = boolean(key, value)?,
        "confirm_run" => s.prefs.confirm_run = boolean(key, value)?,
        "content_audio_autoplay" => s.prefs.content_audio_autoplay = boolean(key, value)?,
        "content_video_autoplay" => s.prefs.content_video_autoplay = boolean(key, value)?,
        "media_gapless" => s.prefs.media_gapless = boolean(key, value)?,
        "media_hardware_decoding" => {
            let on = boolean(key, value)?;
            if on && !s.prefs.media_hardware_decoding {
                // The device may work now (driver installed, GPU attached): try it again.
                fm_content::player::reset_hardware();
            }
            s.prefs.media_hardware_decoding = on;
        }
        "media_autoplay_on_add" => s.prefs.media_autoplay_on_add = boolean(key, value)?,
        "diagnostics_log" => {
            let on = boolean(key, value)?;
            let mut prefs = s.prefs.clone();
            prefs.diagnostics_log = on;
            crate::diag::apply(on, || crate::diag::header(&prefs))?;
            s.prefs.diagnostics_log = on;
        }
        "windows_renderer" => {
            s.prefs.windows_renderer = match choice(key, value, &["direct3d", "opengl"])? {
                "opengl" => crate::prefs::WindowsRenderer::Opengl,
                _ => crate::prefs::WindowsRenderer::Direct3d,
            };
        }
        "workspace_tab_order" => {
            s.prefs.workspace_tab_order = match choice(key, value, &["recent", "cycle"])? {
                "cycle" => crate::prefs::WorkspaceTabOrder::Cycle,
                _ => crate::prefs::WorkspaceTabOrder::Recent,
            };
        }
        "unsaved_workspaces" => {
            use crate::prefs::UnsavedWorkspaces;
            s.prefs.unsaved_workspaces = match choice(key, value, &["ask", "save", "discard"])? {
                "save" => UnsavedWorkspaces::Save,
                "discard" => UnsavedWorkspaces::Discard,
                _ => UnsavedWorkspaces::Ask,
            };
        }
        "scroll_speed_pct" => {
            s.prefs.scroll_speed_pct = ranged(key, value, &crate::prefs::SCROLL_SPEED_RANGE)?;
        }
        "media_skip_back_secs" => {
            s.prefs.media_skip_back_secs = ranged(key, value, &crate::prefs::SKIP_RANGE)?;
        }
        "media_skip_forward_secs" => {
            s.prefs.media_skip_forward_secs = ranged(key, value, &crate::prefs::SKIP_RANGE)?;
        }
        "media_background_audio" => {
            s.prefs.media_background_audio = boolean(key, value)?;
            s.media_visibility_changed();
        }
        "thumb_memory_mib" => {
            s.prefs.thumb_memory_mib = ranged(key, value, &THUMB_MEMORY_RANGE)?;
        }
        "thumb_disk_mib" => s.prefs.thumb_disk_mib = ranged(key, value, &THUMB_DISK_RANGE)?,
        "thumb_cache_dir" => {
            let text = value.as_str().ok_or_else(|| bad(key, "a string"))?.trim();
            let dir = if text == "default" || text.is_empty() {
                None
            } else if crate::prefs::valid_cache_parent(std::path::Path::new(text)) {
                Some(text.to_string())
            } else {
                return Err(bad(key, "\"default\" or an absolute folder path"));
            };
            let previous = std::mem::replace(&mut s.prefs.thumb_cache_dir, dir);
            if !s.thumbs.set_cache_dir(s.prefs.thumb_cache_path()) {
                s.prefs.thumb_cache_dir = previous;
                return Err(FmError::InvalidParams(
                    "cannot create or use that folder for thumbnails".into(),
                ));
            }
            s.thumbs.clear_memory();
        }
        "archives_rar_tool" => {
            let text = value.as_str().ok_or_else(|| bad(key, "a string"))?.trim();
            let path = std::path::Path::new(text);
            let ok = text.is_empty()
                || (text.len() <= 4096
                    && !text.chars().any(char::is_control)
                    && path.is_absolute()
                    && path.is_file());
            if !ok {
                return Err(bad(key, "empty or the full path of 7-Zip or unrar"));
            }
            s.prefs.archives_rar_tool = text.to_string();
        }
        "archives_patterns" => {
            let text = value.as_str().ok_or_else(|| bad(key, "a string"))?;
            if text.len() > 4096 {
                return Err(bad(key, "at most 4096 characters"));
            }
            let parsed =
                fm_archive::format::parse_patterns(text).map_err(FmError::InvalidParams)?;
            // Stored in a tidy form: `cbz=zip, epub=zip`.
            s.prefs.archives_patterns = parsed
                .iter()
                .map(|(suffix, f)| format!("{}={}", suffix.trim_start_matches('.'), f.id()))
                .collect::<Vec<_>>()
                .join(", ");
        }
        "archives_spool_gib" => {
            s.prefs.archives_spool_gib = ranged(key, value, &fm_archive::limits::SPOOL_CAP_GIB)?;
        }
        "content_time_secs" => {
            s.prefs.content_time_secs = ranged(key, value, &CONTENT_TIME_RANGE)?;
        }
        _ => {
            return Err(FmError::InvalidParams(format!(
                "unknown setting; use {KEYS}"
            )));
        }
    }
    apply_runtime(&s.prefs, s);
    Ok(())
}

/// Push cache limits to the services that own them.
pub fn apply_runtime(prefs: &Prefs, s: &Session) {
    s.thumbs
        .set_memory_cap((prefs.thumb_memory_mib.clamp(32, 2048) as usize) << 20);
    s.thumbs
        .set_disk_cap(prefs.thumb_disk_mib.clamp(32, 8192) << 20);
    let tool = Some(prefs.archives_rar_tool.trim())
        .filter(|t| !t.is_empty())
        .map(std::path::PathBuf::from);
    fm_archive::format::rar::set_tool_override(tool);
    // Stored patterns were checked when set; a hand-edited file that no longer parses
    // falls back to the built-in names only.
    fm_archive::format::set_extra_patterns(
        fm_archive::format::parse_patterns(&prefs.archives_patterns).unwrap_or_default(),
    );
    fm_archive::limits::set_spool_cap_gib(prefs.archives_spool_gib);
}

/// The RAR tool that would be used now (Preferences choice or the search), for display.
pub fn rar_tool_found() -> Option<String> {
    fm_archive::format::rar::find_tool().map(|t| format!("{} ({})", t.label(), t.path.display()))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "prefs.set",
        label: "Change Setting",
        menu: &["File", "Preferences", "Change setting"],
        shortcut: None,
        params: "{key: string, value: any} — see Preferences for the keys",
        enabled: |_| true,
        run: |s, params| {
            let map = object(params)?
                .ok_or_else(|| FmError::InvalidParams("key and value required".into()))?;
            let key = map
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| FmError::InvalidParams("key required".into()))?;
            let value = map
                .get("value")
                .ok_or_else(|| FmError::InvalidParams("value required".into()))?;
            set(s, key, value)
        },
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set_via(s: &mut Session, key: &str, value: Value) -> Result<(), FmError> {
        s.dispatch("prefs.set", &json!({"key": key, "value": value}))
    }

    #[test]
    fn scrollback_range_persists_and_hand_edited_values_are_bounded() {
        let mut s = Session::new().expect("session");
        assert_eq!(s.prefs.terminal_scrollback_rows(), 10_000);
        for rows in [5_000, 10_000, 100_000, 1_000_000] {
            set_via(&mut s, "terminal_scrollback_rows", json!(rows)).expect("set");
            let encoded = toml::to_string(&s.prefs).expect("serialize");
            let decoded: Prefs = toml::from_str(&encoded).expect("deserialize");
            assert_eq!(decoded.terminal_scrollback_rows(), rows as usize);
        }
        for bad in [
            json!(4999),
            json!(1_000_001),
            json!(-1),
            json!(5000.5),
            json!("10000"),
            json!(null),
        ] {
            let before = s.prefs.clone();
            assert!(set_via(&mut s, "terminal_scrollback_rows", bad).is_err());
            assert_eq!(s.prefs, before);
        }
        s.prefs.terminal_scrollback_rows = u64::MAX;
        assert_eq!(s.prefs.terminal_scrollback_rows(), 1_000_000);
        s.prefs.terminal_scrollback_rows = 0;
        assert_eq!(s.prefs.terminal_scrollback_rows(), 5_000);
        assert_eq!(
            toml::from_str::<Prefs>("")
                .expect("old preferences")
                .terminal_scrollback_rows(),
            10_000
        );
    }

    #[test]
    fn valid_values_apply() {
        let mut s = Session::new().expect("session");
        set_via(&mut s, "accent", json!("#FF8800")).expect("accent");
        assert_eq!(s.prefs.accent_rgb(), Some([255, 136, 0]));
        set_via(&mut s, "accent", json!("default")).expect("reset");
        assert!(s.prefs.accent.is_none());
        set_via(&mut s, "density", json!("compact")).expect("density");
        assert_eq!(s.prefs.density, Density::Compact);
        set_via(&mut s, "font_size", json!(15.3)).expect("font");
        assert_eq!(s.prefs.font_size, 15.5);
        set_via(&mut s, "size_units", json!("decimal")).expect("units");
        set_via(&mut s, "date_format", json!("eu")).expect("date");
        set_via(&mut s, "single_click_open", json!(true)).expect("click");
        set_via(&mut s, "minimal_pane_headers", json!(true)).expect("minimal");
        assert!(s.prefs.minimal_pane_headers);
        assert!(set_via(&mut s, "minimal_pane_headers", json!("yes")).is_err());
        set_via(&mut s, "confirm_delete", json!(false)).expect("confirm");
        set_via(&mut s, "thumb_memory_mib", json!(64)).expect("memory");
        set_via(&mut s, "content_time_secs", json!(30)).expect("time");
        assert_eq!(s.prefs.content_budget().as_secs(), 30);
        assert!(
            s.prefs.media_hardware_decoding,
            "hardware decoding is on by default"
        );
        use crate::prefs::WindowsRenderer;
        assert_eq!(s.prefs.windows_renderer, WindowsRenderer::Direct3d);
        set_via(&mut s, "windows_renderer", json!("opengl")).expect("opengl");
        assert_eq!(s.prefs.windows_renderer, WindowsRenderer::Opengl);
        set_via(&mut s, "windows_renderer", json!("direct3d")).expect("direct3d");
        assert_eq!(s.prefs.windows_renderer, WindowsRenderer::Direct3d);
        use crate::prefs::WorkspaceTabOrder;
        assert_eq!(s.prefs.workspace_tab_order, WorkspaceTabOrder::Recent);
        set_via(&mut s, "workspace_tab_order", json!("cycle")).expect("cycle");
        assert_eq!(s.prefs.workspace_tab_order, WorkspaceTabOrder::Cycle);
        set_via(&mut s, "workspace_tab_order", json!("recent")).expect("recent");
        assert_eq!(s.prefs.workspace_tab_order, WorkspaceTabOrder::Recent);
        use crate::prefs::UnsavedWorkspaces;
        assert_eq!(s.prefs.unsaved_workspaces, UnsavedWorkspaces::Ask);
        set_via(&mut s, "unsaved_workspaces", json!("discard")).expect("discard");
        assert_eq!(s.prefs.unsaved_workspaces, UnsavedWorkspaces::Discard);
        set_via(&mut s, "unsaved_workspaces", json!("ask")).expect("ask");
        assert_eq!(s.prefs.unsaved_workspaces, UnsavedWorkspaces::Ask);
        set_via(&mut s, "media_hardware_decoding", json!(false)).expect("hardware off");
        assert!(!s.prefs.media_hardware_decoding);
        set_via(&mut s, "media_hardware_decoding", json!(true)).expect("hardware on");
        assert!(s.prefs.media_hardware_decoding);
    }

    #[test]
    fn rar_tool_path_is_checked() {
        let tmp = tempfile::tempdir().expect("tmp");
        let tool = tmp.path().join("unrar");
        std::fs::write(&tool, b"").expect("tool");
        let mut s = Session::new().expect("session");
        set_via(&mut s, "archives_rar_tool", json!(tool.to_string_lossy())).expect("set");
        assert_eq!(s.prefs.archives_rar_tool, tool.to_string_lossy());
        // `rar_tool_found()` reads the process-wide override, which tests running in
        // parallel reset whenever they apply preferences: not checked here.
        for bad in [
            json!("relative/7z"),
            json!("/no/such/7z"),
            json!(3),
            json!("/a\nb"),
        ] {
            assert!(set_via(&mut s, "archives_rar_tool", bad).is_err());
        }
        set_via(&mut s, "archives_rar_tool", json!("")).expect("clear");
        assert!(s.prefs.archives_rar_tool.is_empty());
    }

    #[test]
    fn archive_patterns_and_spool_cap_are_checked() {
        let mut s = Session::new().expect("session");
        set_via(&mut s, "archives_patterns", json!("*.CBZ = zip; .cb7=7z")).expect("set");
        assert_eq!(
            s.prefs.archives_patterns, "cbz=zip, cb7=7z",
            "stored tidied"
        );
        for bad in [
            json!("cbz"),
            json!("cbz=nope"),
            json!(3),
            json!("a".repeat(5000)),
        ] {
            assert!(set_via(&mut s, "archives_patterns", bad).is_err());
        }
        assert_eq!(
            s.prefs.archives_patterns, "cbz=zip, cb7=7z",
            "kept after a refusal"
        );
        set_via(&mut s, "archives_patterns", json!("")).expect("clear");
        assert!(s.prefs.archives_patterns.is_empty());

        assert_eq!(s.prefs.archives_spool_gib, 4);
        set_via(&mut s, "archives_spool_gib", json!(16)).expect("16 GiB");
        assert_eq!(s.prefs.archives_spool_gib, 16);
        for bad in [json!(0), json!(1025), json!("8"), json!(-1)] {
            assert!(set_via(&mut s, "archives_spool_gib", bad).is_err());
        }
        set_via(&mut s, "archives_spool_gib", json!(4)).expect("back");
        set_via(&mut s, "scroll_speed_pct", json!(200)).expect("scroll speed");
        assert!((s.prefs.scroll_speed() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn cache_dir_can_move_and_bad_paths_are_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = Session::new().expect("session");
        let dir = tmp.path().to_string_lossy().to_string();
        set_via(&mut s, "thumb_cache_dir", json!(dir)).expect("set");
        assert_eq!(s.prefs.thumb_cache_path(), Some(tmp.path().join("thumbs")));
        assert!(tmp.path().join("thumbs").is_dir());
        let before = s.prefs.clone();
        for bad in [json!("relative/path"), json!("/a\nb"), json!(3)] {
            assert!(set_via(&mut s, "thumb_cache_dir", bad).is_err());
        }
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").expect("file");
        let under_file = file.join("sub").to_string_lossy().to_string();
        assert!(set_via(&mut s, "thumb_cache_dir", json!(under_file)).is_err());
        assert_eq!(s.prefs, before, "failed changes leave the old folder");
        set_via(&mut s, "thumb_cache_dir", json!("default")).expect("reset");
        assert!(s.prefs.thumb_cache_dir.is_none());
    }

    #[test]
    fn show_hidden_follows_the_pref() {
        let mut s = Session::new().expect("session");
        set_via(&mut s, "show_hidden", json!(true)).expect("on");
        assert!(s.show_hidden && s.prefs.show_hidden);
        set_via(&mut s, "show_hidden", json!(false)).expect("off");
        assert!(!s.show_hidden);
    }

    #[test]
    fn malformed_values_are_rejected_without_change() {
        let mut s = Session::new().expect("session");
        let before = s.prefs.clone();
        for (key, value) in [
            ("accent", json!("red")),
            ("accent", json!("#12345")),
            ("accent", json!("#ééé")),
            ("accent", json!(5)),
            ("density", json!("huge")),
            ("font_size", json!(4)),
            ("font_size", json!(99)),
            ("font_size", json!("x")),
            ("terminal_font_size", json!(null)),
            ("size_units", json!("furlongs")),
            ("date_format", json!(1)),
            ("show_hidden", json!("yes")),
            ("confirm_run", json!(2)),
            ("media_hardware_decoding", json!("on")),
            ("windows_renderer", json!("vulkan")),
            ("windows_renderer", json!(true)),
            ("workspace_tab_order", json!("random")),
            ("unsaved_workspaces", json!("never")),
            ("unsaved_workspaces", json!(true)),
            ("workspace_tab_order", json!(1)),
            ("media_hardware_decoding", json!(null)),
            ("thumb_memory_mib", json!(1)),
            ("thumb_disk_mib", json!(-1)),
            ("content_time_secs", json!(1000)),
            ("scroll_speed_pct", json!(10)),
            ("scroll_speed_pct", json!(1000)),
            ("scroll_speed_pct", json!("fast")),
            ("line_spacing_pct", json!(95)),
            ("line_spacing_pct", json!(205)),
            ("line_spacing_pct", json!(112)),
            ("line_spacing_pct", json!(1.5)),
            ("line_spacing_pct", json!("wide")),
            ("terminal_line_spacing_same", json!("yes")),
            ("terminal_line_spacing_pct", json!(70)),
            ("terminal_line_spacing_pct", json!(205)),
            ("terminal_line_spacing_pct", json!(112)),
            ("terminal_line_spacing_pct", json!(1.1)),
            ("terminal_line_spacing_pct", json!("wide")),
            ("terminal_scroll_speed_pct", json!(10)),
            ("terminal_scroll_speed_pct", json!(301)),
            ("terminal_scroll_speed_pct", json!(1.5)),
            ("terminal_scroll_speed_pct", json!("fast")),
            ("terminal_wheel_acceleration", json!("yes")),
            ("terminal_announce_output", json!(1)),
            ("nope", json!(true)),
        ] {
            assert!(
                set_via(&mut s, key, value.clone()).is_err(),
                "{key} {value}"
            );
        }
        assert!(s.dispatch("prefs.set", &Value::Null).is_err());
        assert!(s.dispatch("prefs.set", &json!({"key": "density"})).is_err());
        assert_eq!(s.prefs, before);
    }

    #[test]
    fn terminal_view_prefs_persist_and_bound_hand_edits() {
        let mut s = Session::new().expect("session");
        assert_eq!(s.prefs.term_line_spacing(), 1.3);
        for pct in [75, 95, 100, 110, 130, 200] {
            set_via(&mut s, "terminal_line_spacing_pct", json!(pct)).expect("spacing");
            assert_eq!(s.prefs.term_line_spacing(), pct as f32 / 100.0);
        }
        set_via(&mut s, "terminal_scroll_speed_pct", json!(200)).expect("speed");
        assert_eq!(s.prefs.term_scroll_speed(), 2.0);
        set_via(&mut s, "terminal_wheel_acceleration", json!(false)).expect("accel");
        set_via(&mut s, "terminal_announce_output", json!(false)).expect("announce");
        assert!(!s.prefs.terminal_wheel_acceleration && !s.prefs.terminal_announce_output);
        let defaults = Prefs::default();
        assert!(defaults.terminal_wheel_acceleration && defaults.terminal_announce_output);
        for (stored, want) in [
            (300, 2.0),
            (7, 0.75),
            (0, 0.75),
            (112, 1.1),
            (u64::MAX, 2.0),
        ] {
            let prefs = Prefs {
                terminal_line_spacing_pct: stored,
                terminal_scroll_speed_pct: stored,
                ..Prefs::default()
            };
            assert_eq!(prefs.term_line_spacing(), want, "{stored}");
            assert!((0.5..=3.0).contains(&prefs.term_scroll_speed()));
        }
    }

    #[test]
    fn line_spacing_applies_to_views_that_follow_it() {
        let mut s = Session::new().expect("session");
        assert_eq!(s.prefs.line_spacing(), 1.3);
        assert_eq!(s.prefs.editor_line_spacing(), 1.3, "the editor follows");
        set_via(&mut s, "terminal_line_spacing_pct", json!(110)).expect("own");
        set_via(&mut s, "line_spacing_pct", json!(160)).expect("spacing");
        assert_eq!(s.prefs.line_spacing(), 1.6);
        assert_eq!(s.prefs.editor_line_spacing(), 1.6);
        assert_eq!(s.prefs.term_line_spacing(), 1.1, "terminals keep their own");
        set_via(&mut s, "terminal_line_spacing_same", json!(true)).expect("follow");
        assert_eq!(s.prefs.term_line_spacing(), 1.6);
        set_via(&mut s, "terminal_line_spacing_same", json!(false)).expect("apart");
        assert_eq!(s.prefs.term_line_spacing(), 1.1, "the own value comes back");
        set_via(&mut s, "terminal_line_spacing_same", json!(true)).expect("follow");
        set_via(&mut s, "terminal_line_spacing_pct", json!(75)).expect("own");
        assert_eq!(
            s.prefs.term_line_spacing(),
            0.75,
            "an own value sets it apart"
        );
        for (stored, want) in [(0, 1.0), (7, 1.0), (112, 1.1), (u64::MAX, 2.0)] {
            let prefs = Prefs {
                line_spacing_pct: stored,
                ..Prefs::default()
            };
            assert_eq!(prefs.line_spacing(), want, "{stored}");
        }
        let old: Prefs = toml::from_str("terminal_line_spacing_pct = 110").expect("old file");
        assert_eq!((old.line_spacing(), old.term_line_spacing()), (1.3, 1.1));
    }

    #[test]
    fn a_refused_spacing_names_the_accepted_range() {
        let mut s = Session::new().expect("session");
        for (key, range) in [
            ("terminal_line_spacing_pct", "from 75 to 200"),
            ("line_spacing_pct", "from 100 to 200"),
        ] {
            for value in [json!(112), json!(300)] {
                let err = set_via(&mut s, key, value)
                    .expect_err("refused")
                    .to_string();
                assert!(err.contains(range), "{err}");
            }
        }
    }

    #[test]
    fn the_help_lists_exactly_the_accepted_keys() {
        // The accepted keys are the arms of `set`'s match, read from this file.
        let source = include_str!("display_prefs_cmds.rs");
        let body = source.split_once("match key {").expect("match").1;
        let body = body.split_once("\n        _ =>").expect("fallback arm").0;
        let accepted: std::collections::BTreeSet<&str> = body
            .lines()
            .filter_map(|l| l.strip_prefix("        \"")?.split_once("\" =>"))
            .map(|(key, _)| key)
            .collect();
        assert!(accepted.len() > 30, "{accepted:?}");
        // The help without its parentheses: `key`, or `key range`, between commas.
        let mut depth = 0;
        let plain: String = KEYS
            .chars()
            .filter(|c| {
                depth += i32::from(*c == '(');
                let keep = depth == 0;
                depth -= i32::from(*c == ')');
                keep
            })
            .collect();
        let listed: std::collections::BTreeSet<&str> = plain
            .split(',')
            .filter_map(|part| part.split_whitespace().next())
            .collect();
        assert_eq!(listed, accepted);
    }

    #[test]
    fn hand_edited_prefs_are_clamped() {
        let prefs = Prefs {
            font_size: f32::NAN,
            terminal_font_size: 500.0,
            content_time_secs: 0,
            accent: Some("garbage".into()),
            ..Prefs::default()
        };
        assert_eq!(prefs.ui_font_size(), 14.0);
        assert_eq!(prefs.term_font_size(), 24.0);
        assert_eq!(prefs.content_budget().as_secs(), 2);
        assert!(prefs.accent_rgb().is_none());
    }
}
