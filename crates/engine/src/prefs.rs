//! Settings kept between runs: a small JSON file in the platform's configuration folder. Reading never fails (a
//! missing or broken file gives the defaults); unknown keys are kept, so an older planck doesn't drop a newer one's.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The viewer's saved settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Prefs {
    /// `system`, `light` or `dark`; `None` until chosen.
    pub theme: Option<String>,
    /// Everything else in the file, written back as read.
    other: Map<String, Value>,
}

/// Largest settings file read; anything bigger is ignored as broken.
const MAX_BYTES: u64 = 64 * 1024;

impl Prefs {
    /// The settings in `path`; the defaults if it is missing, too large or not a JSON object.
    pub fn load(path: &Path) -> Self {
        let Ok(meta) = std::fs::metadata(path) else { return Self::default() };
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Self::default();
        }
        let Ok(Value::Object(mut other)) = std::fs::read(path).map(|b| serde_json::from_slice(&b).unwrap_or(Value::Null)) else {
            return Self::default();
        };
        let theme = match other.remove("theme") {
            Some(Value::String(s)) if matches!(s.as_str(), "system" | "light" | "dark") => Some(s),
            _ => None,
        };
        Self { theme, other }
    }

    /// Writes the settings to `path` (through a temporary file, so a crash leaves the old one), creating its folder.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut map = self.other.clone();
        if let Some(t) = &self.theme {
            map.insert("theme".to_owned(), Value::String(t.clone()));
        }
        let text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text + "\n").map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Where the viewer keeps its settings: `planck/prefs.json` in the configuration folder (`$XDG_CONFIG_HOME` or
    /// `~/.config` on Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows). `None` if the
    /// platform names none.
    pub fn default_path() -> Option<PathBuf> {
        let abs = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
        let home = || std::env::var_os("HOME").and_then(abs);
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").and_then(abs)
        } else if cfg!(target_os = "macos") {
            home().map(|h| h.join("Library").join("Application Support"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").and_then(abs).or_else(|| home().map(|h| h.join(".config")))
        };
        base.map(|b| b.join("planck").join("prefs.json"))
    }
}
