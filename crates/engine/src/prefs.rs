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
    /// The file was too large to read: saving would lose what it holds, so it is refused.
    oversized: bool,
}

/// Largest settings file read; anything bigger is ignored as broken.
const MAX_BYTES: u64 = 64 * 1024;

impl Prefs {
    /// The settings in `path`; the defaults if it is missing, too large or not a JSON object.
    pub fn load(path: &Path) -> Self {
        use std::io::Read;
        let Ok(meta) = std::fs::metadata(path) else { return Self::default() };
        if !meta.is_file() {
            return Self::default();
        }
        // Read at most one byte past the limit, whatever the size said a moment ago.
        let mut bytes = Vec::new();
        let read = std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes));
        if read.is_err() {
            return Self::default();
        }
        if bytes.len() as u64 > MAX_BYTES {
            return Self { oversized: true, ..Self::default() };
        }
        // A broken file is replaced on the next save: nothing in it can be kept.
        let Ok(Value::Object(mut other)) = serde_json::from_slice(&bytes) else {
            return Self::default();
        };
        let theme = match other.remove("theme") {
            Some(Value::String(s)) if matches!(s.as_str(), "system" | "light" | "dark") => Some(s),
            _ => None,
        };
        Self { theme, other, oversized: false }
    }

    /// Writes the settings to `path` (through a temporary file of its own, so a crash or another planck saving at
    /// the same time never leaves a half-written file), creating its folder. A link is followed: the file it points
    /// to is replaced, not the link.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if self.oversized {
            return Err(format!("{} is larger than {} KiB; not overwritten", path.display(), MAX_BYTES / 1024));
        }
        let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut map = self.other.clone();
        if let Some(t) = &self.theme {
            map.insert("theme".to_owned(), Value::String(t.clone()));
        }
        let text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}-{n}.tmp", std::process::id()));
        let tmp = path.with_file_name(name);
        let written = std::fs::write(&tmp, text + "\n")
            .map_err(|e| format!("{}: {e}", tmp.display()))
            .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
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
